//! Free space on the storage volume, and the space promised to what is still
//! being written to it.
//!
//! A full disk does not fail cleanly: the database, the temp file and every
//! other writer on the volume run out together, mid-write. So everything that
//! writes a payload into the staging directory — a push, an attached file, a
//! resumable upload, a mirror download, an inbox import — is admitted by one
//! [`SpaceGuard`] first, which says no up front when the volume would be left
//! with less than `min_free_disk_bytes`, and then watches the bytes going in
//! through [`DiskReserve`].
//!
//! One guard is built per staging directory and shared by every feed, the
//! mirror clients and the inbox, so all of them see what the others promised.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use tokio::io::AsyncWrite;

use crate::config::Config;
use crate::database::PackageDatabase;
use crate::error::{Error, Result};

/// How free space is measured: `fs4::available_space` (one `statvfs`) unless
/// a test put something else in.
pub type Measure = Arc<dyn Fn(&Path) -> io::Result<u64> + Send + Sync>;

/// How many bytes [`DiskReserve`] lets through between two measurements.
pub const RESERVE_CHECK_INTERVAL: u64 = 64 * 1024 * 1024;

/// How long an unfinished resumable upload holds the space it has still to
/// receive after its last request that brought bytes ended (or after it was
/// created). An upload may stay open for `upload_expiry_hours`, but one a
/// client abandoned without a `DELETE` must not keep every other upload out
/// for that long: past this, it holds nothing, and its next request is
/// admitted again like a new upload of what is left. A request that brings
/// nothing does not renew the hold.
pub const RESUMABLE_HOLD: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// What one group of feeds — those a push key opens together — promises,
/// for [`SpaceGuard::check_with`] to hold to its share of the free space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    /// The bytes the group has promised, the incoming ones included.
    pub held: u64,
    /// The most of the free space above the reserve it may promise, in
    /// percent (`files.max_upload_space_percent`).
    pub percent: u8,
}

/// The admission of writes into one staging directory: its volume's free
/// space, the reserve to keep, and the bytes promised to writes in progress.
pub struct SpaceGuard {
    dir: PathBuf,
    reserve: u64,
    pool: Arc<Reservations>,
    /// Where unfinished resumable uploads are recorded, whose rest counts as
    /// promised too.
    resumable: Option<Arc<dyn PackageDatabase>>,
    /// What each group of feeds that share a push key has promised to
    /// writes in progress (see [`Self::share_pool`]).
    shares: Mutex<HashMap<String, Arc<Reservations>>>,
    measure: Measure,
}

impl std::fmt::Debug for SpaceGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpaceGuard")
            .field("dir", &self.dir)
            .field("reserve", &self.reserve)
            .field("promised", &self.pool.promised())
            .finish_non_exhaustive()
    }
}

impl SpaceGuard {
    /// A guard for writes into `dir`, keeping `reserve` bytes free on its
    /// volume; a reserve of 0 checks nothing.
    pub fn new(dir: impl Into<PathBuf>, reserve: u64) -> Self {
        Self {
            dir: dir.into(),
            reserve,
            pool: Arc::default(),
            resumable: None,
            shares: Mutex::default(),
            measure: Arc::new(|dir: &Path| fs4::available_space(dir)),
        }
    }

    /// The server's guard: the package store's staging directory
    /// (`<storage>/.uploads`), held to `min_free_disk_bytes`, counting the
    /// resumable uploads `db` records.
    pub fn for_store(config: &Config, db: Arc<dyn PackageDatabase>) -> Self {
        Self::new(
            config.storage_path().join(".uploads"),
            config.min_free_disk_bytes,
        )
        .with_resumable(db)
    }

    /// Count the rest of the unfinished resumable uploads in `db` as promised.
    pub fn with_resumable(mut self, db: Arc<dyn PackageDatabase>) -> Self {
        self.resumable = Some(db);
        self
    }

    /// Measure free space with `measure` instead of `statvfs`: for tests,
    /// which cannot rely on the free space of a volume others write to.
    pub fn with_measure(
        mut self,
        measure: impl Fn(&Path) -> io::Result<u64> + Send + Sync + 'static,
    ) -> Self {
        self.measure = Arc::new(measure);
        self
    }

    /// The staging directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The bytes promised now to writes in progress through this guard (not
    /// counting resumable uploads between two requests).
    pub fn promised(&self) -> u64 {
        self.pool.promised()
    }

    /// Whether anything is held to the reserve at all: with a reserve of 0
    /// nothing is checked, a feed's share included.
    pub fn enforced(&self) -> bool {
        self.reserve > 0
    }

    /// The pool in which the writes of the group of feeds named `group` are
    /// counted ([`Reservation::counted_in`]), the same one for every feed of
    /// the group: what the feeds a push key opens promise together is what
    /// their share caps.
    pub fn share_pool(&self, group: &str) -> Arc<Reservations> {
        let mut shares = self.shares.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(shares.entry(group.to_string()).or_default())
    }

    /// Admit a write of `incoming` bytes (when its size is known), or refuse
    /// it with [`Error::InsufficientStorage`] when it would leave the volume
    /// with less than the reserve. The returned reservation holds the bytes
    /// until they are written through [`Self::guard`] or it is dropped.
    ///
    /// What is promised counts as used: the bytes other writes in progress
    /// declared and have not written, and what the resumable uploads still
    /// open have yet to receive. With no known size only the rest is checked;
    /// the size limit and [`Self::guard`] bound the body. When free space
    /// cannot be measured the write is let through, since a guard that fails
    /// closed would take the server down with it.
    pub async fn admit(&self, incoming: Option<u64>) -> Result<Reservation> {
        let reservation = self.reserve(incoming.unwrap_or(0));
        self.check(incoming.unwrap_or(0)).await?;
        Ok(reservation)
    }

    /// The first half of [`Self::admit`]: promise `bytes` without checking.
    /// For a caller that gives up another promise of the same bytes (a
    /// resumable upload's row) before it [checks](Self::check), so that they
    /// are counted twice for a moment rather than not at all.
    pub fn reserve(&self, bytes: u64) -> Reservation {
        self.pool.reserve(bytes)
    }

    /// The free space of the volume, measured off the async worker (a
    /// `statvfs` on a network filesystem can hang). `None` when it cannot be
    /// measured.
    pub async fn available(&self) -> Option<u64> {
        let (measure, dir) = (Arc::clone(&self.measure), self.dir.clone());
        match tokio::task::spawn_blocking(move || measure(&dir)).await {
            Ok(Ok(n)) => Some(n),
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "could not measure free disk space");
                None
            }
            Err(e) => {
                tracing::warn!(error = %e, "could not measure free disk space");
                None
            }
        }
    }

    /// Whether the volume has room for everything promised, `incoming` (part
    /// of it, already [reserved](Self::reserve)) included, and the reserve.
    ///
    /// A refusal says (in the log, for a `507`) how much of the space is
    /// promised and to what: an operator looking at one on a half-empty disk
    /// needs to see that it is held by uploads that have not arrived.
    pub async fn check(&self, incoming: u64) -> Result<()> {
        self.check_with(incoming, None).await
    }

    /// [`Self::check`], and first, when given, whether a group of feeds may
    /// hold what `share` says it would: at most `share.percent` of what the
    /// volume has free above the reserve. One measurement serves both.
    ///
    /// [`Self::check`] alone lets the feeds of one push key promise all of
    /// the space, and a promise costs nothing: whoever holds the key could
    /// keep every other feed, the mirrors and the inbox out with uploads that
    /// never arrive. Capped, the rest stays for the others. Like the reserve
    /// itself, the share is not applied when the reserve is off or the volume
    /// cannot be measured; a `percent` of 0 or 100 (and more) is no cap.
    pub async fn check_with(&self, incoming: u64, share: Option<Share>) -> Result<()> {
        if self.reserve == 0 {
            return Ok(());
        }
        let Some(available) = self.available().await else {
            return Ok(());
        };
        if let Some(share) = share {
            self.within_share(available, share)?;
        }
        let resumable = match &self.resumable {
            Some(db) => {
                let now = jiff::Timestamp::now();
                let hold = jiff::SignedDuration::try_from(RESUMABLE_HOLD).unwrap_or_default();
                db.outstanding_upload_bytes(now, now - hold).await?
            }
            None => 0,
        };
        let pool = self.pool.promised();
        let in_flight = pool.saturating_sub(incoming);
        let needed = pool
            .max(incoming)
            .saturating_add(resumable)
            .saturating_add(self.reserve);
        if available < needed {
            return Err(Error::InsufficientStorage(format!(
                "{available} bytes free on the storage volume, {needed} needed: \
                 {incoming} incoming, {in_flight} promised to other uploads in progress, \
                 {resumable} held by unfinished resumable uploads (each for up to {} min \
                 after the last request that brought bytes), and the configured reserve of {}",
                RESUMABLE_HOLD.as_secs() / 60,
                self.reserve
            )));
        }
        Ok(())
    }

    /// Whether `share.held` is within `share.percent` of what `available`
    /// leaves above the reserve.
    fn within_share(&self, available: u64, share: Share) -> Result<()> {
        let Share { held, percent } = share;
        if percent == 0 || percent >= 100 {
            return Ok(());
        }
        let headroom = available.saturating_sub(self.reserve);
        let cap = (u128::from(headroom) * u128::from(percent) / 100) as u64;
        if held > cap {
            return Err(Error::InsufficientStorage(format!(
                "the feeds this push key opens would hold {held} bytes for uploads that have \
                 not arrived, and may hold {cap}: {percent} % (files.max_upload_space_percent) \
                 of the {headroom} bytes free above the configured reserve"
            )));
        }
        Ok(())
    }

    /// `writer`, made to fail part-way once the volume drops below the
    /// reserve (see [`DiskReserve`]): the check [`Self::admit`] makes up
    /// front cannot see a body of unknown size, or one longer than it said.
    /// What goes through is taken off `reservation`.
    pub fn guard<'a, W>(
        &'a self,
        writer: &'a mut W,
        reservation: &'a Reservation,
    ) -> DiskReserve<'a, W> {
        DiskReserve {
            inner: writer,
            space: self,
            unchecked: 0,
            measuring: None,
            reservation: Some(reservation),
        }
    }

    /// `writer` held to the reserve, with nothing promised for it.
    pub fn unreserved<'a, W>(&'a self, writer: &'a mut W) -> DiskReserve<'a, W> {
        DiskReserve {
            inner: writer,
            space: self,
            unchecked: 0,
            measuring: None,
            reservation: None,
        }
    }
}

/// Bytes promised to writes still coming in to one volume: what each has
/// declared and not yet written.
///
/// A free-space check alone does not reserve anything. N uploads that arrive
/// together each see the same free space, each pass, and together write N
/// times what was checked. Admitting an upload adds its size here first, and
/// the check counts what is promised to the others too.
#[derive(Debug, Default)]
pub struct Reservations {
    promised: AtomicU64,
}

impl Reservations {
    /// The bytes promised now, over every [`Reservation`] still held.
    pub fn promised(&self) -> u64 {
        self.promised.load(Ordering::SeqCst)
    }

    /// Promise `bytes` to an upload. Each byte written through the
    /// reservation (see [`SpaceGuard::guard`]) is taken off again, since the
    /// volume's free space shows it from then on; what is left goes when the
    /// reservation is dropped, finished or not.
    pub fn reserve(self: &Arc<Self>, bytes: u64) -> Reservation {
        // No volume holds 2^63 bytes; capped, the sum of any sane number of
        // promises cannot wrap.
        let bytes = bytes.min(i64::MAX as u64);
        self.promised.fetch_add(bytes, Ordering::SeqCst);
        Reservation {
            pool: Arc::clone(self),
            held: AtomicU64::new(bytes),
            also: None,
        }
    }
}

/// One upload's share of [`Reservations`], released when dropped.
#[derive(Debug)]
pub struct Reservation {
    pool: Arc<Reservations>,
    held: AtomicU64,
    /// A second pool the same bytes are counted in (see [`Self::counted_in`]).
    also: Option<Arc<Reservations>>,
}

impl Reservation {
    /// Count what this reservation holds in `pool` as well, in step with its
    /// own: a feed's resumable uploads are promised space on the volume and
    /// counted against that feed's share of it, and both must shrink as the
    /// bytes arrive.
    pub fn counted_in(mut self, pool: &Arc<Reservations>) -> Self {
        pool.promised
            .fetch_add(self.held.load(Ordering::SeqCst), Ordering::SeqCst);
        self.also = Some(Arc::clone(pool));
        self
    }

    /// `n` bytes went to disk through this upload: off the promise, never
    /// more than it holds, so a write longer than declared takes nothing off
    /// another upload's share.
    fn consumed(&self, n: u64) {
        // One writer at a time per reservation, so no other update races this.
        let held = self.held.load(Ordering::SeqCst);
        let take = n.min(held);
        self.held.store(held - take, Ordering::SeqCst);
        self.pool.promised.fetch_sub(take, Ordering::SeqCst);
        if let Some(also) = &self.also {
            also.promised.fetch_sub(take, Ordering::SeqCst);
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let held = self.held.load(Ordering::SeqCst);
        self.pool.promised.fetch_sub(held, Ordering::SeqCst);
        if let Some(also) = &self.also {
            also.promised.fetch_sub(held, Ordering::SeqCst);
        }
    }
}

/// A writer that keeps measuring the free space of a [`SpaceGuard`]'s volume
/// while bytes go through it, and fails with [`io::ErrorKind::StorageFull`]
/// once less than the reserve is left.
///
/// Free space is measured every [`RESERVE_CHECK_INTERVAL`] bytes, on the
/// blocking pool: the write waits for the measurement without holding up the
/// async worker. A reserve of zero turns it off, and a volume that cannot be
/// measured is let through, as by the check up front.
pub struct DiskReserve<'a, W> {
    inner: &'a mut W,
    space: &'a SpaceGuard,
    unchecked: u64,
    measuring: Option<tokio::task::JoinHandle<io::Result<u64>>>,
    reservation: Option<&'a Reservation>,
}

impl<W> DiskReserve<'_, W> {
    /// Ready once the free space allows another write: starts a measurement
    /// when one is due and waits for it.
    fn poll_check(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let reserve = self.space.reserve;
        if reserve == 0 {
            return Poll::Ready(Ok(()));
        }
        if self.measuring.is_none() {
            if self.unchecked < RESERVE_CHECK_INTERVAL {
                return Poll::Ready(Ok(()));
            }
            self.unchecked = 0;
            let (measure, dir) = (Arc::clone(&self.space.measure), self.space.dir.clone());
            self.measuring = Some(tokio::task::spawn_blocking(move || measure(&dir)));
        }
        let handle = self.measuring.as_mut().expect("set above");
        let measured = std::task::ready!(Pin::new(handle).poll(cx));
        self.measuring = None;
        match measured {
            Ok(Ok(available)) if available < reserve => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::StorageFull,
                format!(
                    "{available} bytes free on the storage volume, {reserve} needed (the \
                     configured reserve)"
                ),
            ))),
            Ok(Ok(_)) => Poll::Ready(Ok(())),
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "could not measure free disk space");
                Poll::Ready(Ok(()))
            }
            Err(e) => {
                tracing::warn!(error = %e, "could not measure free disk space");
                Poll::Ready(Ok(()))
            }
        }
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for DiskReserve<'_, W> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        std::task::ready!(this.poll_check(cx))?;
        let poll = Pin::new(&mut *this.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &poll {
            this.unchecked += *n as u64;
            if let Some(reservation) = this.reservation {
                reservation.consumed(*n as u64);
            }
        }
        poll
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.get_mut().inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use tokio::io::AsyncWriteExt;

    /// A guard whose volume always has `free` bytes.
    fn fixed(reserve: u64, free: u64) -> SpaceGuard {
        SpaceGuard::new("/nowhere", reserve).with_measure(move |_| Ok(free))
    }

    #[tokio::test]
    async fn an_unmeetable_reserve_stops_a_stream_part_way() {
        let space = fixed(10, 5);
        let chunks = (0..3).map(|_| Ok(Bytes::from(vec![0u8; RESERVE_CHECK_INTERVAL as usize])));
        let mut sink = tokio::io::sink();
        let mut guarded = space.unreserved(&mut sink);
        let err = crate::streaming::stream_to_writer(futures::stream::iter(chunks), &mut guarded)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        // The first interval goes through unmeasured; the up-front check
        // covers it.
        assert_eq!(guarded.unchecked, 0);

        // A reserve of zero never measures.
        let space = fixed(0, 0);
        let chunks = (0..3).map(|_| Ok(Bytes::from(vec![0u8; RESERVE_CHECK_INTERVAL as usize])));
        let mut off = space.unreserved(&mut sink);
        let summary = crate::streaming::stream_to_writer(futures::stream::iter(chunks), &mut off)
            .await
            .unwrap();
        assert_eq!(summary.size, 3 * RESERVE_CHECK_INTERVAL);
    }

    #[tokio::test]
    async fn a_reservation_holds_what_is_still_to_come_until_dropped() {
        let space = fixed(0, 0);
        let pool = &space.pool;
        let first = pool.reserve(1000);
        let second = pool.reserve(500);
        assert_eq!(pool.promised(), 1500);

        // Written bytes leave the promise; more than was promised never takes
        // off another upload's share.
        let mut sink = tokio::io::sink();
        let mut guarded = space.guard(&mut sink, &first);
        guarded.write_all(&[0u8; 400]).await.unwrap();
        assert_eq!(pool.promised(), 1100);
        guarded.write_all(&[0u8; 1000]).await.unwrap();
        assert_eq!(pool.promised(), 500);
        drop(first);
        assert_eq!(pool.promised(), 500);
        // An upload that stops part-way gives back the rest.
        drop(second);
        assert_eq!(pool.promised(), 0);
    }

    #[tokio::test]
    async fn a_reservation_counted_in_a_second_pool_keeps_both_in_step() {
        let space = fixed(0, 0);
        let feed = Arc::new(Reservations::default());
        let upload = space.reserve(1000).counted_in(&feed);
        let other = space.reserve(300);
        assert_eq!((space.promised(), feed.promised()), (1300, 1000));

        let mut sink = tokio::io::sink();
        let mut guarded = space.guard(&mut sink, &upload);
        guarded.write_all(&[0u8; 400]).await.unwrap();
        assert_eq!((space.promised(), feed.promised()), (900, 600));
        drop(upload);
        assert_eq!((space.promised(), feed.promised()), (300, 0));
        drop(other);
        assert_eq!(space.promised(), 0);
    }

    #[tokio::test]
    async fn one_feed_may_hold_only_its_share_of_the_free_space() {
        let share = |held, percent| Some(Share { held, percent });
        // 1000 free, 100 kept: 900 to promise, half of it to one feed.
        let space = fixed(100, 1000);
        assert!(space.check_with(0, share(450, 50)).await.is_ok());
        let err = space.check_with(0, share(451, 50)).await.unwrap_err();
        assert!(matches!(err, Error::InsufficientStorage(_)), "{err}");
        let why = err.to_string();
        assert!(why.contains("may hold 450"), "{why}");
        assert!(why.contains("max_upload_space_percent"), "{why}");
        // No cap, by either spelling; the volume is still checked.
        assert!(space.check_with(0, share(u64::MAX, 0)).await.is_ok());
        assert!(space.check_with(0, share(u64::MAX, 100)).await.is_ok());
        assert!(space.check_with(901, share(901, 100)).await.is_err());
        // Nothing is held to a share where nothing is held to the reserve,
        // or where free space cannot be measured.
        assert!(fixed(0, 10).check_with(0, share(1000, 50)).await.is_ok());
        let blind = SpaceGuard::new("/nowhere", 100)
            .with_measure(|_| Err(io::Error::other("no statvfs here")));
        assert!(blind.check_with(0, share(u64::MAX, 50)).await.is_ok());
        // A volume already under its reserve has nothing to share out.
        assert!(fixed(100, 50).check_with(0, share(1, 50)).await.is_err());
    }

    #[tokio::test]
    async fn both_checks_share_one_measurement() {
        let measured = Arc::new(AtomicU64::new(0));
        let count = Arc::clone(&measured);
        let space = SpaceGuard::new("/nowhere", 100).with_measure(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(1000)
        });
        let share = Share {
            held: 10,
            percent: 50,
        };
        space.check_with(10, Some(share)).await.unwrap();
        assert_eq!(measured.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_feeds_of_one_group_share_one_pool() {
        let space = fixed(0, 0);
        let (a, b) = (space.share_pool("team"), space.share_pool("team"));
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &space.share_pool("prod")));
    }

    #[tokio::test]
    async fn admission_counts_what_is_promised_to_others() {
        let space = fixed(100, 1000);
        let first = space.admit(Some(600)).await.unwrap();
        // 600 promised, 600 more and the reserve do not fit in 1000.
        let err = space.admit(Some(600)).await.unwrap_err();
        assert!(matches!(err, Error::InsufficientStorage(_)), "{err}");
        assert!(err.to_string().contains("600 promised to other"), "{err}");
        // A refusal promises nothing.
        assert_eq!(space.promised(), 600);
        drop(first);
        let _second = space.admit(Some(600)).await.unwrap();
        // Unknown size: only the reserve and what is promised.
        let _chunked = space.admit(None).await.unwrap();
        assert!(fixed(100, 50).admit(None).await.is_err());
        // Off, nothing is checked.
        assert!(fixed(0, 0).admit(Some(u64::MAX)).await.is_ok());
    }

    #[tokio::test]
    async fn resumable_uploads_hold_their_rest_until_they_go_idle() {
        use crate::database::{SqliteDatabase, UploadSession};
        let db = Arc::new(SqliteDatabase::in_memory().await.unwrap());
        let space = fixed(1, 1000).with_resumable(db.clone());
        let now = jiff::Timestamp::now();
        let mut upload = UploadSession {
            id: "up".into(),
            feed: "default".into(),
            lower_id: "res.pkg".into(),
            normalized_version: "1.0.0".into(),
            name: "a.wim".into(),
            length: 900,
            received: 0,
            expected_sha256: None,
            expires: now + jiff::SignedDuration::from_hours(72),
            held_since: Some(now),
        };
        db.create_upload(&upload).await.unwrap();
        let err = space.admit(Some(500)).await.unwrap_err();
        let why = err.to_string();
        assert!(
            why.contains("900 held by unfinished resumable uploads"),
            "{why}"
        );

        // Idle for longer than the hold, it holds nothing.
        db.delete_upload("up").await.unwrap();
        upload.held_since = Some(now - jiff::SignedDuration::try_from(RESUMABLE_HOLD).unwrap() * 2);
        db.create_upload(&upload).await.unwrap();
        assert!(space.admit(Some(500)).await.is_ok());
    }

    #[tokio::test]
    async fn an_unmeasurable_volume_lets_writes_through() {
        let space = SpaceGuard::new("/nowhere", 100)
            .with_measure(|_| Err(io::Error::other("no statvfs here")));
        assert!(space.admit(Some(u64::MAX / 2)).await.is_ok());
    }
}
