//! Serving the application over plain HTTP or TLS, with one set of limits.
//!
//! Both paths run on `axum-server`, so they share what the plain path used to
//! lack: a deadline on graceful shutdown (set by whoever holds the
//! [`Handle`]), a time limit on a connection's first bytes and on reading a
//! request's headers, and a cap on concurrent connections. Without the time
//! limits, a client that opens sockets and sends nothing, or trickles a byte at
//! a time, holds each one — its file descriptor and its connection slot — for
//! as long as it likes.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum_server::accept::{Accept, DefaultAcceptor};
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use axum_server::Handle;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::config::Config;
use crate::error::{Error, Result};

/// How long in-flight requests get to finish once shutdown starts, on either
/// path. After it, remaining connections are closed.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// Request work that must not stop part-way: an indexing, an attach, a move
/// (see `web::helpers::detached`). It outlives its request when the client
/// disconnects, so the shutdown waits for it as it does for the background
/// tasks; dropped with the runtime, it would stop between two of its steps
/// after all.
pub fn detached_tasks() -> &'static tokio_util::task::TaskTracker {
    static TASKS: std::sync::OnceLock<tokio_util::task::TaskTracker> = std::sync::OnceLock::new();
    TASKS.get_or_init(tokio_util::task::TaskTracker::new)
}

/// How long a client may take to send a request's headers. Generous for any
/// real client, short enough that a trickle of bytes cannot hold a socket.
/// It does not bound the body: a slow upload is governed by
/// `upload_idle_timeout_secs` instead.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// How often an idle HTTP/2 connection is pinged, and how long the answer may
/// take before the connection is closed. HTTP/2 has no header timeout between
/// requests, so this is what frees the slot of a peer that went away.
const HTTP2_KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(60);
const HTTP2_KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(20);

/// How many requests one HTTP/2 connection may have open at once. hyper's
/// default of 200 lets a single connection hold 200 open files and their send
/// buffers with downloads it never reads; a restore or a browser loading the
/// gallery needs far fewer at a time, and the client queues the rest.
pub const HTTP2_MAX_CONCURRENT_STREAMS: u32 = 32;

/// The connection-level limits a server runs with.
#[derive(Debug, Clone, Copy)]
pub struct ServeLimits {
    /// Concurrent connections; `0` is unlimited. A connection over the cap is
    /// closed as soon as it is accepted.
    pub max_connections: usize,
    /// See [`HEADER_READ_TIMEOUT`]. The same limit applies to a new
    /// connection's first bytes (after the TLS handshake, with TLS on): until
    /// they arrive, hyper cannot tell HTTP/1 from HTTP/2, and neither
    /// protocol's own timeout has started.
    pub header_read_timeout: Duration,
}

impl ServeLimits {
    /// The limits `config` asks for.
    pub fn from_config(config: &Config) -> Self {
        Self {
            max_connections: config.max_connections,
            header_read_timeout: HEADER_READ_TIMEOUT,
        }
    }
}

/// Serve `app` on the configured address until `handle` shuts it down.
///
/// With TLS on, the certificate is resolved (and a self-signed one generated
/// if needed) first. The caller learns the bound address from
/// [`Handle::listening`], and starts shutdown with
/// [`Handle::graceful_shutdown`], typically with [`SHUTDOWN_GRACE`].
pub async fn serve(
    app: axum::Router,
    config: &Config,
    handle: Handle<SocketAddr>,
    limits: ServeLimits,
) -> Result<()> {
    let addr = config.socket_addr();
    let accept_errors = AcceptErrors::new(limits.max_connections);
    let make_service = app.into_make_service_with_connect_info::<SocketAddr>();

    if config.tls_enabled {
        // The process-wide provider; a second install (tests, or a second
        // server in one process) finds it already there, which is fine.
        //
        // rustls 0.23.48 deprecates the ring provider because it offers no
        // post-quantum key exchange; aws-lc-rs does. Moving to it changes the
        // C toolchain every build needs (the container's cross-compile to
        // arm64 included) and reqwest's TLS with it, so that is a change of
        // its own (ROADMAP `DEP-26`). Until then ring stays, and so does
        // classical ECDHE, which is what every NuGet client negotiates today.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let sans = crate::tls::certificate_sans(config.base_url.as_deref());
        let paths =
            crate::tls::ensure_certificate(config.tls_pair(), &config.data_dir, &sans).await?;
        let tls = RustlsConfig::from_pem_file(&paths.cert, &paths.key)
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("failed to load TLS certificate: {e}")))?;
        // The limit wraps the TLS acceptor, so the first-bytes deadline covers
        // the handshake and the first request bytes after it alike.
        let acceptor = ConnectionLimit::new(RustlsAcceptor::new(tls), limits.max_connections)
            .first_bytes_timeout(limits.header_read_timeout);
        let mut server = axum_server::from_tcp(listen(addr).await?)?
            .handle(handle)
            .acceptor(acceptor)
            .accept_error_handler(accept_errors.handler());
        limit_headers(server.http_builder(), limits);
        server.serve(make_service).await?;
    } else {
        let acceptor = ConnectionLimit::new(DefaultAcceptor, limits.max_connections)
            .first_bytes_timeout(limits.header_read_timeout);
        let mut server = axum_server::from_tcp(listen(addr).await?)?
            .handle(handle)
            .acceptor(acceptor)
            .accept_error_handler(accept_errors.handler());
        limit_headers(server.http_builder(), limits);
        server.serve(make_service).await?;
    }
    Ok(())
}

/// Bind the listening socket, with an error that says which address failed
/// and what to change. The bare "Address already in use (os error 98)" named
/// neither, on what is the likeliest failure of a first start: another
/// program on the port.
///
/// Bound through tokio, as `axum_server::bind` would, so that `SO_REUSEADDR`
/// lets a restart take the port back while old connections linger.
async fn listen(addr: SocketAddr) -> Result<std::net::TcpListener> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!(bind_error(addr, &e))))?;
    Ok(listener.into_std()?)
}

/// What to say when binding `addr` failed with `error`.
pub fn bind_error(addr: SocketAddr, error: &io::Error) -> String {
    let port = addr.port();
    match error.kind() {
        io::ErrorKind::AddrInUse => {
            // macOS 12 and later run the AirPlay Receiver on port 5000, the
            // default: there, a first start fails out of the box.
            let airplay = if cfg!(target_os = "macos") && port == 5000 {
                " On macOS that is often the AirPlay Receiver (System Settings > \
                 General > AirDrop & Handoff)."
            } else {
                ""
            };
            format!(
                "cannot listen on {addr}: the port is already in use by another program, \
                 or another YANuget.{airplay} Stop it, or choose a free port with `port` in \
                 the configuration or the YANUGET_PORT environment variable."
            )
        }
        io::ErrorKind::PermissionDenied if port < 1024 => format!(
            "cannot listen on {addr}: permission denied. Ports below 1024 need root or the \
             CAP_NET_BIND_SERVICE capability; choose a port from 1024 up with `port` or \
             YANUGET_PORT, and map it in a reverse proxy or container if need be."
        ),
        io::ErrorKind::AddrNotAvailable => format!(
            "cannot listen on {addr}: no network interface of this machine has that \
             address. Check `host` in the configuration or YANUGET_HOST; 0.0.0.0 listens on \
             every interface."
        ),
        _ => format!("cannot listen on {addr}: {error}"),
    }
}

/// How often a run of failed or refused accepts is summed up in the log.
const ACCEPT_LOG_INTERVAL: Duration = Duration::from_secs(60);

/// The error [`ConnectionLimit`] turns a connection away with, so that the
/// accept error handler can tell it apart from a failed TLS handshake.
#[derive(Debug)]
struct LimitReached;

impl std::fmt::Display for LimitReached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connection limit reached")
    }
}

impl std::error::Error for LimitReached {}

/// Logging for what goes wrong while accepting connections, without letting
/// a flood of them flood the log.
///
/// A connection over `max_connections` was a warning each, with no address:
/// one client opening sockets in a loop wrote over a hundred identical lines,
/// and still did not say who it was. Errors of the listener itself (`EMFILE`)
/// were not logged at all, since axum-server only hands them to a handler.
/// Now each kind logs when it starts, with an address where there is one, and
/// then at most once per [`ACCEPT_LOG_INTERVAL`] as a count. A failed TLS
/// handshake or a client that hung up mid-way is the client's affair and only
/// logs at debug level.
struct AcceptErrors {
    refused: Arc<Burst>,
    failed: Arc<Burst>,
}

impl AcceptErrors {
    fn new(max_connections: usize) -> Self {
        Self {
            refused: Burst::new(
                ACCEPT_LOG_INTERVAL,
                move |client, _| {
                    tracing::warn!(
                        client = %OrUnknown(client),
                        "connection limit reached (max_connections = {max_connections}): \
                         new connections are closed until others end; repeats are summed \
                         up once a minute"
                    )
                },
                move |count, first| {
                    tracing::warn!(
                        first = %OrUnknown(first),
                        "refused {count} more connections in the last {} s at the \
                         connection limit (max_connections = {max_connections})",
                        ACCEPT_LOG_INTERVAL.as_secs()
                    )
                },
            ),
            failed: Burst::new(
                ACCEPT_LOG_INTERVAL,
                |_, error| {
                    tracing::warn!(
                        %error,
                        "accepting a connection failed; retrying. \"Too many open files\" \
                         means the file descriptor limit (ulimit -n) is below what \
                         max_connections needs; repeats are summed up once a minute"
                    )
                },
                |count, _| {
                    tracing::warn!(
                        "accepting a connection failed {count} more times in the last {} s",
                        ACCEPT_LOG_INTERVAL.as_secs()
                    )
                },
            ),
        }
    }

    fn handler(&self) -> impl Fn(Option<&SocketAddr>, &io::Error) + Send + Sync + 'static {
        let (refused, failed) = (self.refused.clone(), self.failed.clone());
        move |client, error| {
            let limit = error
                .get_ref()
                .is_some_and(|inner| inner.is::<LimitReached>());
            match client {
                _ if limit => refused.record(client.copied(), error),
                // The listener itself: nothing is accepted while it lasts.
                None => failed.record(None, error),
                Some(client) => {
                    tracing::debug!(%client, %error, "connection closed before it was served")
                }
            }
        }
    }
}

/// An address for the log, or "unknown".
struct OrUnknown(Option<SocketAddr>);

impl std::fmt::Display for OrUnknown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(addr) => write!(f, "{addr}"),
            None => f.write_str("unknown"),
        }
    }
}

type StartedLog = Box<dyn Fn(Option<SocketAddr>, &io::Error) + Send + Sync>;
type SummaryLog = Box<dyn Fn(u64, Option<SocketAddr>) + Send + Sync>;

/// A run of like events: the first is logged at once, the rest are counted
/// and logged as one line per interval, until an interval passes without one.
struct Burst {
    state: std::sync::Mutex<BurstState>,
    interval: Duration,
    started: StartedLog,
    summary: SummaryLog,
}

#[derive(Default)]
struct BurstState {
    /// A run is under way: its first event was logged.
    open: bool,
    /// Events since the last line.
    count: u64,
    /// The address of the first of them, when known.
    first: Option<SocketAddr>,
}

impl Burst {
    fn new(
        interval: Duration,
        started: impl Fn(Option<SocketAddr>, &io::Error) + Send + Sync + 'static,
        summary: impl Fn(u64, Option<SocketAddr>) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            state: std::sync::Mutex::new(BurstState::default()),
            interval,
            started: Box::new(started),
            summary: Box::new(summary),
        })
    }

    fn record(self: &Arc<Self>, client: Option<SocketAddr>, error: &io::Error) {
        {
            let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if state.open {
                state.count += 1;
                if state.first.is_none() {
                    state.first = client;
                }
                return;
            }
            state.open = true;
        }
        (self.started)(client, error);
        let burst = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(burst.interval).await;
                let (count, first) = {
                    let mut state = burst.state.lock().unwrap_or_else(|p| p.into_inner());
                    if state.count == 0 {
                        state.open = false;
                        return;
                    }
                    (std::mem::take(&mut state.count), state.first.take())
                };
                (burst.summary)(count, first);
            }
        });
    }
}

fn limit_headers(builder: &mut Builder<TokioExecutor>, limits: ServeLimits) {
    // hyper only enforces the header timeout with a timer to measure it by.
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read_timeout);
    builder
        .http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(HTTP2_KEEP_ALIVE_INTERVAL)
        .keep_alive_timeout(HTTP2_KEEP_ALIVE_TIMEOUT)
        .max_concurrent_streams(HTTP2_MAX_CONCURRENT_STREAMS);
}

/// An acceptor that holds one permit per open connection and turns away
/// connections beyond the cap.
///
/// Refusing outright rather than queueing is deliberate: a queued connection
/// still holds its socket, which is the resource being protected.
#[derive(Debug, Clone)]
pub struct ConnectionLimit<A> {
    inner: A,
    slots: Option<Arc<Semaphore>>,
    first_bytes: Option<Duration>,
}

impl<A> ConnectionLimit<A> {
    /// Wrap `inner`, allowing `max` concurrent connections (`0` = no cap).
    pub fn new(inner: A, max: usize) -> Self {
        Self {
            inner,
            slots: (max > 0).then(|| Arc::new(Semaphore::new(max))),
            first_bytes: None,
        }
    }

    /// Close a connection that has not delivered a byte within `timeout` of
    /// being accepted, counting the time `inner` takes to accept it.
    pub fn first_bytes_timeout(mut self, timeout: Duration) -> Self {
        self.first_bytes = Some(timeout);
        self
    }
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

impl<A, I, S> Accept<I, S> for ConnectionLimit<A>
where
    A: Accept<I, S>,
    A::Future: Send + 'static,
    A::Stream: Send + 'static,
    A::Service: Send + 'static,
{
    type Stream = Limited<A::Stream>;
    type Service = A::Service;
    type Future = BoxFuture<io::Result<(Self::Stream, Self::Service)>>;

    fn accept(&self, stream: I, service: S) -> Self::Future {
        let permit = match &self.slots {
            None => None,
            Some(slots) => match slots.clone().try_acquire_owned() {
                Ok(permit) => Some(permit),
                Err(_) => {
                    // Dropping `stream` closes it. The accept error handler
                    // logs it (see `AcceptErrors`).
                    return Box::pin(std::future::ready(Err(io::Error::other(LimitReached))));
                }
            },
        };
        let deadline = self
            .first_bytes
            .map(|timeout| Box::pin(tokio::time::sleep(timeout)));
        let inner = self.inner.accept(stream, service);
        Box::pin(async move {
            let (stream, service) = inner.await?;
            Ok((
                Limited {
                    inner: stream,
                    _permit: permit,
                    first_bytes: deadline,
                },
                service,
            ))
        })
    }
}

/// A connection that gives its [`ConnectionLimit`] slot back when dropped,
/// and fails its reads once the first-bytes deadline passes with nothing read.
#[derive(Debug)]
pub struct Limited<S> {
    inner: S,
    _permit: Option<OwnedSemaphorePermit>,
    /// Cleared by the first read that returns data.
    first_bytes: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Limited<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Some(deadline) = &mut self.first_bytes {
            match &polled {
                Poll::Ready(Ok(())) if buf.filled().len() > before => self.first_bytes = None,
                Poll::Pending if deadline.as_mut().poll(cx).is_ready() => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "no request within the header read timeout",
                    )));
                }
                _ => {}
            }
        }
        polled
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Limited<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// `T1-7`: a run of refusals logs its first at once, then one count per
    /// interval, and a new run once an interval has passed without any.
    ///
    /// On a paused clock (`T2-8`): each `advance` moves it on at once, then
    /// lets the burst's task run, so the outcome does not depend on how busy
    /// the machine is.
    #[tokio::test(start_paused = true)]
    async fn a_burst_logs_its_first_event_and_then_counts() {
        // Lets the burst's task run: before the clock moves, so that it
        // starts its interval, and after, so that it ends it.
        async fn settle() {
            for _ in 0..4 {
                tokio::task::yield_now().await;
            }
        }
        async fn pass(d: Duration) {
            settle().await;
            tokio::time::advance(d).await;
            settle().await;
        }
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let (started, summed) = (lines.clone(), lines.clone());
        let burst = Burst::new(
            Duration::from_millis(500),
            move |client, _| {
                started
                    .lock()
                    .unwrap()
                    .push(format!("start {}", OrUnknown(client)))
            },
            move |count, first| {
                summed
                    .lock()
                    .unwrap()
                    .push(format!("{count} more, first {}", OrUnknown(first)))
            },
        );
        let error = io::Error::other(LimitReached);
        let a: SocketAddr = "192.0.2.1:1000".parse().unwrap();
        let b: SocketAddr = "192.0.2.2:2000".parse().unwrap();
        burst.record(Some(a), &error);
        for _ in 0..50 {
            burst.record(Some(b), &error);
        }
        assert_eq!(*lines.lock().unwrap(), ["start 192.0.2.1:1000"]);
        pass(Duration::from_millis(750)).await;
        assert_eq!(
            *lines.lock().unwrap(),
            ["start 192.0.2.1:1000", "50 more, first 192.0.2.2:2000"]
        );
        // A quiet interval ends the run; the next event starts a new one.
        pass(Duration::from_millis(750)).await;
        burst.record(None, &error);
        assert_eq!(lines.lock().unwrap().len(), 3);
        assert_eq!(lines.lock().unwrap()[2], "start unknown");
    }

    /// `D1-7`: a failed bind says where, and what to change.
    #[test]
    fn a_failed_bind_names_the_address_and_the_setting() {
        let addr: SocketAddr = "0.0.0.0:5000".parse().unwrap();
        let in_use = bind_error(addr, &io::Error::from(io::ErrorKind::AddrInUse));
        assert!(
            in_use.starts_with("cannot listen on 0.0.0.0:5000"),
            "{in_use}"
        );
        assert!(in_use.contains("YANUGET_PORT"), "{in_use}");
        assert_eq!(
            in_use.contains("AirPlay"),
            cfg!(target_os = "macos"),
            "{in_use}"
        );
        let low: SocketAddr = "0.0.0.0:80".parse().unwrap();
        let denied = bind_error(low, &io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(denied.contains("below 1024"), "{denied}");
    }
}
