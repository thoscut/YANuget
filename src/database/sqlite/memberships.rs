//! A feed's own state for a version: `feed_packages`.

use crate::time::ToRfc3339;
use jiff::Timestamp;
use sqlx::{Row, SqliteConnection};

use crate::database::{canonical_id, Membership, MembershipChange, StoredFeed};
use crate::error::{Error, Result};
use crate::version::NuGetVersion;

use super::{is_unique_violation, SqliteDatabase};

pub(super) async fn add_membership(db: &SqliteDatabase, m: &Membership) -> Result<()> {
    let mut conn = db.pool.acquire().await?;
    insert_membership(&mut conn, m).await
}

pub(super) async fn remove_membership(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<bool> {
    let result = sqlx::query(
        "DELETE FROM feed_packages WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .execute(&db.pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// [`remove_membership`] and, when a row was removed, its tombstone, in one
/// transaction: a failure leaves the membership in place rather than gone
/// without the tombstone that keeps a mirror from fetching it back.
pub(super) async fn remove_membership_for_good(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<bool> {
    let mut tx = db.write_tx().await?;
    let removed = sqlx::query(
        "DELETE FROM feed_packages WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if removed {
        super::tombstones::insert_tombstone(&mut tx, feed, id, version).await?;
    }
    tx.commit().await?;
    Ok(removed)
}

pub(super) async fn get_membership(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<Option<Membership>> {
    let row = sqlx::query(
        "SELECT * FROM feed_packages WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .fetch_optional(&db.pool)
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let flag = |name: &str| -> Result<bool> { Ok(r.try_get::<i64, _>(name)? != 0) };
    Ok(Some(Membership {
        feed: r.try_get("feed")?,
        lower_id: r.try_get("lower_id")?,
        normalized_version: r.try_get("normalized_version")?,
        listed: flag("listed")?,
        listing_set: flag("listing_set")?,
        enabled: flag("enabled")?,
        pending: flag("pending")?,
        flagged: flag("flagged")?,
        flag_reason: r.try_get("flag_reason")?,
        pinned: flag("pinned")?,
    }))
}

pub(super) async fn approve_membership(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE feed_packages SET pending = 0 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .execute(&db.pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub(super) async fn exists(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<bool> {
    let row = sqlx::query(
        "SELECT 1 FROM feed_packages WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3 LIMIT 1",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .fetch_optional(&db.pool)
    .await?;
    Ok(row.is_some())
}

pub(super) async fn set_listed(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
    listed: bool,
) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE feed_packages SET listed = ?4, listing_set = 1 \
         WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .bind(i64::from(listed))
    .execute(&db.pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub(super) async fn follow_upstream_listing(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
    listed: bool,
) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE feed_packages SET listed = ?4 \
         WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3 \
           AND listing_set = 0 AND listed <> ?4",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .bind(i64::from(listed))
    .execute(&db.pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub(super) async fn held_versions(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
) -> Result<std::collections::HashSet<String>> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT normalized_version FROM feed_packages WHERE feed = ?1 AND lower_id = ?2",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .fetch_all(&db.pool)
    .await?;
    Ok(rows.into_iter().collect())
}

pub(super) async fn upstream_listed(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
) -> Result<Vec<(String, bool)>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT normalized_version, listed FROM feed_packages \
         WHERE feed = ?1 AND lower_id = ?2 AND listing_set = 0",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .fetch_all(&db.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(version, listed)| (version, listed != 0))
        .collect())
}

pub(super) async fn set_enabled(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
    enabled: bool,
) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE feed_packages SET enabled = ?4 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .bind(i64::from(enabled))
    .execute(&db.pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub(super) async fn set_pinned(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
    pinned: bool,
) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE feed_packages SET pinned = ?4 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .bind(i64::from(pinned))
    .execute(&db.pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub(super) async fn update_memberships(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    versions: &[NuGetVersion],
    change: MembershipChange,
) -> Result<u64> {
    let (sql, value) = match change {
        MembershipChange::Enabled(on) => (
            "UPDATE feed_packages SET enabled = ?4 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
            i64::from(on),
        ),
        MembershipChange::Pinned(on) => (
            "UPDATE feed_packages SET pinned = ?4 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
            i64::from(on),
        ),
        MembershipChange::Approve => (
            "UPDATE feed_packages SET pending = ?4 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
            0,
        ),
        // Relisting a version that is listed already changes nothing, so it
        // does not mark the listing as set by hand either, as the single
        // relist does (`T2-11`): the mark stops a mirror from following its
        // upstream's listing. The row still counts as found.
        MembershipChange::Listed(true) => (
            "UPDATE feed_packages SET listing_set = CASE WHEN listed = ?4 THEN listing_set ELSE 1 END, listed = ?4 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
            1,
        ),
        MembershipChange::Listed(false) => (
            "UPDATE feed_packages SET listed = ?4, listing_set = 1 WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
            0,
        ),
    };
    // Dropping the transaction without committing rolls it back, so an
    // early return below leaves every row as it was.
    let mut tx = db.write_tx().await?;
    let mut updated = 0;
    for version in versions {
        let result = sqlx::query(sql)
            .bind(feed)
            .bind(canonical_id(id))
            .bind(version.normalized())
            .bind(value)
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() == 0 {
            return Err(Error::PackageNotFound);
        }
        updated += result.rows_affected();
    }
    tx.commit().await?;
    Ok(updated)
}

pub(super) async fn is_servable(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<bool> {
    let row = sqlx::query(
        "SELECT 1 FROM feed_packages
         WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3
           AND enabled = 1 AND pending = 0 LIMIT 1",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .fetch_optional(&db.pool)
    .await?;
    Ok(row.is_some())
}

pub(super) async fn increment_downloads(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<()> {
    sqlx::query(
        "UPDATE feed_packages SET downloads = downloads + 1
         WHERE feed = ?1 AND lower_id = ?2 AND normalized_version = ?3",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .execute(&db.pool)
    .await?;
    Ok(())
}

/// Insert a membership; [`Error::PackageAlreadyExists`] when the version is
/// already in the feed.
pub(super) async fn insert_membership(conn: &mut SqliteConnection, m: &Membership) -> Result<()> {
    let result = sqlx::query(
        r#"INSERT INTO feed_packages
               (feed, lower_id, normalized_version, listed, enabled, pending,
                flagged, flag_reason, added, downloads, pinned, listing_set)
           VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11)"#,
    )
    .bind(&m.feed)
    .bind(canonical_id(&m.lower_id))
    .bind(&m.normalized_version)
    .bind(i64::from(m.listed))
    .bind(i64::from(m.enabled))
    .bind(i64::from(m.pending))
    .bind(i64::from(m.flagged))
    .bind(&m.flag_reason)
    .bind(Timestamp::now().to_rfc3339())
    .bind(i64::from(m.pinned))
    .bind(i64::from(m.listing_set))
    .execute(&mut *conn)
    .await;
    match result {
        Ok(_) => Ok(()),
        Err(e) if is_unique_violation(&e) => Err(Error::PackageAlreadyExists),
        Err(e) => Err(Error::Database(e)),
    }
}

pub(super) async fn stored_feeds(db: &SqliteDatabase) -> Result<Vec<StoredFeed>> {
    let rows = sqlx::query(
        "SELECT name, SUM(versions) AS versions, SUM(exclusive) AS exclusive, \
                SUM(pending) AS pending, SUM(disabled) AS disabled, \
                SUM(tombstones) AS tombstones \
         FROM ( \
             SELECT fp.feed AS name, COUNT(*) AS versions, \
                    SUM(NOT EXISTS (SELECT 1 FROM feed_packages o \
                        WHERE o.lower_id = fp.lower_id \
                          AND o.normalized_version = fp.normalized_version \
                          AND o.feed <> fp.feed)) AS exclusive, \
                    SUM(fp.pending <> 0) AS pending, SUM(fp.enabled = 0) AS disabled, \
                    0 AS tombstones \
             FROM feed_packages fp GROUP BY fp.feed \
             UNION ALL \
             SELECT feed, 0, 0, 0, 0, COUNT(*) FROM tombstones GROUP BY feed \
         ) GROUP BY name ORDER BY name",
    )
    .fetch_all(&db.pool)
    .await?;
    rows.iter()
        .map(|r| {
            Ok(StoredFeed {
                name: r.try_get("name")?,
                versions: r.try_get("versions")?,
                exclusive: r.try_get("exclusive")?,
                pending: r.try_get("pending")?,
                disabled: r.try_get("disabled")?,
                tombstones: r.try_get("tombstones")?,
            })
        })
        .collect()
}

pub(super) async fn shared_versions(conn: &mut SqliteConnection, a: &str, b: &str) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM feed_packages x JOIN feed_packages y \
           ON y.lower_id = x.lower_id AND y.normalized_version = x.normalized_version \
         WHERE x.feed = ?1 AND y.feed = ?2",
    )
    .bind(a)
    .bind(b)
    .fetch_one(&mut *conn)
    .await?)
}

pub(super) async fn rename_feed(
    db: &SqliteDatabase,
    from: &str,
    to: &str,
    hold: bool,
) -> Result<u64> {
    let mut tx = db.write_tx().await?;
    // Checked inside the transaction, so nothing lands in between.
    let shared = shared_versions(&mut tx, from, to).await?;
    if shared > 0 {
        return Err(Error::BadRequest(format!(
            "{shared} version(s) are in both {from:?} and {to:?}; remove them from one first"
        )));
    }
    let moved = sqlx::query(
        "UPDATE feed_packages SET feed = ?2, pending = (pending OR ?3) WHERE feed = ?1",
    )
    .bind(from)
    .bind(to)
    .bind(hold)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    // A version deleted from both keeps one tombstone. One deleted only from
    // the new name but held under the old is held now, which a membership
    // and a tombstone together never say.
    sqlx::query("UPDATE OR IGNORE tombstones SET feed = ?2 WHERE feed = ?1")
        .bind(from)
        .bind(to)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM tombstones WHERE feed = ?1")
        .bind(from)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM tombstones WHERE feed = ?1 AND EXISTS (SELECT 1 FROM feed_packages fp \
           WHERE fp.feed = ?1 AND fp.lower_id = tombstones.lower_id \
             AND fp.normalized_version = tombstones.normalized_version)",
    )
    .bind(to)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE uploads SET feed = ?2 WHERE feed = ?1")
        .bind(from)
        .bind(to)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(moved)
}

pub(super) async fn feed_members(
    db: &SqliteDatabase,
    feed: &str,
) -> Result<Vec<(String, NuGetVersion)>> {
    let rows = sqlx::query(
        "SELECT lower_id, normalized_version FROM feed_packages WHERE feed = ?1 \
         ORDER BY lower_id, normalized_version",
    )
    .bind(feed)
    .fetch_all(&db.pool)
    .await?;
    rows.iter()
        .map(|r| {
            let version: String = r.try_get("normalized_version")?;
            let version = NuGetVersion::parse_stored(&version)
                .map_err(|e| Error::InvalidVersion(e.to_string()))?;
            Ok((r.try_get("lower_id")?, version))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;

    #[tokio::test]
    async fn a_removal_for_good_takes_the_membership_and_writes_the_tombstone_together() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let (a, b) = (sample("Gone.Pkg", "1.0.0"), sample("Gone.Pkg", "2.0.0"));
        db.add_to_feed(FEED, &a).await.unwrap();
        db.add_to_feed(FEED, &b).await.unwrap();

        assert!(db
            .remove_membership_for_good(FEED, "gone.pkg", &a.version)
            .await
            .unwrap());
        assert!(db
            .get_membership(FEED, "gone.pkg", &a.version)
            .await
            .unwrap()
            .is_none());
        assert!(db
            .is_tombstoned(FEED, "gone.pkg", &a.version)
            .await
            .unwrap());
        // Nothing to remove: no tombstone either.
        let absent = NuGetVersion::parse("3.0.0").unwrap();
        assert!(!db
            .remove_membership_for_good(FEED, "gone.pkg", &absent)
            .await
            .unwrap());
        assert!(!db.is_tombstoned(FEED, "gone.pkg", &absent).await.unwrap());

        // The tombstone cannot be written: the membership stays.
        sqlx::query(
            "CREATE TRIGGER refuse_tombstones BEFORE INSERT ON tombstones \
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        db.remove_membership_for_good(FEED, "gone.pkg", &b.version)
            .await
            .unwrap_err();
        assert!(db
            .get_membership(FEED, "gone.pkg", &b.version)
            .await
            .unwrap()
            .is_some());
        assert!(!db
            .is_tombstoned(FEED, "gone.pkg", &b.version)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn a_batch_membership_update_is_all_or_nothing() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let (a, b) = (sample("Batch.Pkg", "1.0.0"), sample("Batch.Pkg", "2.0.0"));
        db.add_to_feed(FEED, &a).await.unwrap();
        db.add_to_feed(FEED, &b).await.unwrap();
        let missing = NuGetVersion::parse("3.0.0").unwrap();

        // One version the feed does not hold: nothing changes.
        let err = db
            .update_memberships(
                FEED,
                "batch.pkg",
                &[a.version.clone(), missing, b.version.clone()],
                MembershipChange::Enabled(false),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, Error::PackageNotFound));
        assert!(db.is_servable(FEED, "batch.pkg", &a.version).await.unwrap());

        let n = db
            .update_memberships(
                FEED,
                "Batch.Pkg",
                &[a.version.clone(), b.version.clone()],
                MembershipChange::Enabled(false),
            )
            .await
            .unwrap();
        assert_eq!(n, 2);
        assert!(!db.is_servable(FEED, "batch.pkg", &a.version).await.unwrap());
        assert!(!db.is_servable(FEED, "batch.pkg", &b.version).await.unwrap());
    }

    #[tokio::test]
    async fn the_versions_a_feed_holds_are_read_at_once() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let v = |s: &str| NuGetVersion::parse(s).unwrap();
        for version in ["1.0.0", "1.1.0", "2.0.0-rc.1"] {
            db.add_to_feed(FEED, &sample("Held.Pkg", version))
                .await
                .unwrap();
        }
        // Held in any state: an unlisted, a disabled and a pending version
        // are all there, and must not be fetched again.
        db.set_listed(FEED, "held.pkg", &v("1.0.0"), false)
            .await
            .unwrap();
        db.set_enabled(FEED, "held.pkg", &v("1.1.0"), false)
            .await
            .unwrap();
        let waiting = sample("Held.Pkg", "3.0.0");
        db.upsert_package_data(&waiting).await.unwrap();
        db.add_membership(&Membership {
            pending: true,
            ..Membership::active(FEED, &waiting)
        })
        .await
        .unwrap();
        db.add_to_feed("other", &sample("Held.Pkg", "9.0.0"))
            .await
            .unwrap();
        db.add_to_feed(FEED, &sample("Held.Other", "8.0.0"))
            .await
            .unwrap();

        let held = db.held_versions(FEED, "HELD.PKG").await.unwrap();
        let expected = ["1.0.0", "1.1.0", "2.0.0-rc.1", "3.0.0"].map(String::from);
        assert_eq!(held, expected.into_iter().collect());
        // Exactly the versions `exists` says yes to, as it names them.
        for version in ["1.0.0", "1.1.0", "2.0.0-rc.1", "3.0.0", "8.0.0", "9.0.0"] {
            assert_eq!(
                held.contains(&v(version).normalized()),
                db.exists(FEED, "held.pkg", &v(version)).await.unwrap(),
                "{version}"
            );
        }
        assert!(db.held_versions(FEED, "never").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn pending_membership_is_withheld_until_approved() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let p = sample("Ring.Pkg", "1.0.0");
        db.upsert_package_data(&p).await.unwrap();
        db.add_membership(&Membership {
            pending: true,
            ..Membership::active("stable", &p)
        })
        .await
        .unwrap();

        // Pending: present, but not servable and hidden from listings/search.
        assert!(db.exists("stable", "ring.pkg", &p.version).await.unwrap());
        assert!(!db
            .is_servable("stable", "ring.pkg", &p.version)
            .await
            .unwrap());
        assert!(db
            .find("stable", "ring.pkg", &p.version)
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            db.search("stable", &SearchRequest::default())
                .await
                .unwrap()
                .total_hits,
            0
        );
        // Admin still sees it (as pending).
        let all = db.find_all_versions("stable", "ring.pkg").await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].pending);

        // Approving clears the gate.
        assert!(db
            .approve_membership("stable", "ring.pkg", &p.version)
            .await
            .unwrap());
        assert!(db
            .is_servable("stable", "ring.pkg", &p.version)
            .await
            .unwrap());
        assert_eq!(
            db.search("stable", &SearchRequest::default())
                .await
                .unwrap()
                .total_hits,
            1
        );
    }

    #[tokio::test]
    async fn disabled_versions_are_hidden_but_present() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        db.add_to_feed(FEED, &sample("Pkg", "1.0.0")).await.unwrap();
        db.add_to_feed(FEED, &sample("Pkg", "2.0.0")).await.unwrap();
        let v1 = NuGetVersion::parse("1.0.0").unwrap();

        // Disable 1.0.0 — hidden from public listings, search and serving.
        assert!(db.set_enabled(FEED, "pkg", &v1, false).await.unwrap());
        assert!(!db.is_servable(FEED, "pkg", &v1).await.unwrap());
        assert!(db
            .is_servable(FEED, "pkg", &NuGetVersion::parse("2.0.0").unwrap())
            .await
            .unwrap());
        assert!(db.find(FEED, "pkg", &v1).await.unwrap().is_none());

        let listed = db.find_versions(FEED, "pkg", true).await.unwrap();
        assert_eq!(listed.len(), 1); // only 2.0.0
        let page = db.search(FEED, &SearchRequest::default()).await.unwrap();
        assert_eq!(page.groups[0].packages.len(), 1);

        // But it still exists and admin listing shows it.
        assert!(db.exists(FEED, "pkg", &v1).await.unwrap());
        let all = db.find_all_versions(FEED, "pkg").await.unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|p| !p.package.enabled));

        // Re-enable restores visibility.
        assert!(db.set_enabled(FEED, "pkg", &v1, true).await.unwrap());
        assert!(db.is_servable(FEED, "pkg", &v1).await.unwrap());
        assert_eq!(db.find_versions(FEED, "pkg", true).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_rename_moves_memberships_tombstones_and_uploads() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let (a, b) = (sample("Moved.Pkg", "1.0.0"), sample("Moved.Pkg", "2.0.0"));
        db.add_to_feed("old", &a).await.unwrap();
        db.set_enabled("old", "moved.pkg", &a.version, false)
            .await
            .unwrap();
        db.add_tombstone("old", "moved.pkg", &b.version)
            .await
            .unwrap();
        // Deleted from the new name, but still held under the old one.
        db.add_tombstone("new", "moved.pkg", &a.version)
            .await
            .unwrap();
        db.create_upload(&UploadSession {
            id: "up".into(),
            feed: "old".into(),
            lower_id: "moved.pkg".into(),
            normalized_version: "1.0.0".into(),
            name: "f.iso".into(),
            length: 1,
            received: 0,
            expected_sha256: None,
            expires: Timestamp::now(),
            held_since: None,
        })
        .await
        .unwrap();

        assert_eq!(db.rename_feed("old", "new", false).await.unwrap(), 1);
        // The state comes along.
        let moved = db.get_membership("new", "moved.pkg", &a.version).await;
        let moved = moved.unwrap().unwrap();
        assert!(!moved.enabled);
        assert!(!moved.pending);
        assert!(!db.exists("old", "moved.pkg", &a.version).await.unwrap());
        assert!(db
            .is_tombstoned("new", "moved.pkg", &b.version)
            .await
            .unwrap());
        assert!(!db
            .is_tombstoned("new", "moved.pkg", &a.version)
            .await
            .unwrap());
        assert!(!db
            .is_tombstoned("old", "moved.pkg", &b.version)
            .await
            .unwrap());
        assert_eq!(db.get_upload("up").await.unwrap().unwrap().feed, "new");
        assert!(db
            .stored_feeds()
            .await
            .unwrap()
            .iter()
            .all(|f| f.name == "new"));
    }

    #[tokio::test]
    async fn a_rename_onto_a_feed_holding_the_same_version_is_refused() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let p = sample("Both.Pkg", "1.0.0");
        db.add_to_feed("old", &p).await.unwrap();
        db.add_to_feed("new", &p).await.unwrap();
        assert_eq!(db.shared_versions("old", "new").await.unwrap(), 1);
        assert!(matches!(
            db.rename_feed("old", "new", false).await,
            Err(Error::BadRequest(_))
        ));
        assert!(db.exists("old", "both.pkg", &p.version).await.unwrap());
    }

    /// `SEC-38`: held for approval, every version moved arrives pending, and
    /// only those; what the target held before is left as it was.
    #[tokio::test]
    async fn a_rename_can_hold_what_it_moves_for_approval() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let (a, b, c) = (
            sample("Held.Pkg", "1.0.0"),
            sample("Held.Pkg", "2.0.0"),
            sample("Kept.Pkg", "1.0.0"),
        );
        db.add_to_feed("old", &a).await.unwrap();
        db.add_to_feed("old", &b).await.unwrap();
        db.set_enabled("old", "held.pkg", &b.version, false)
            .await
            .unwrap();
        db.add_to_feed("new", &c).await.unwrap();
        let stored = db.stored_feeds().await.unwrap();
        let old = stored.iter().find(|f| f.name == "old").unwrap();
        assert_eq!((old.versions, old.pending, old.disabled), (2, 0, 1));

        assert_eq!(db.rename_feed("old", "new", true).await.unwrap(), 2);
        for v in [&a.version, &b.version] {
            let m = db.get_membership("new", "held.pkg", v).await.unwrap();
            assert!(m.unwrap().pending, "{v}");
        }
        let kept = db.get_membership("new", "kept.pkg", &c.version).await;
        assert!(!kept.unwrap().unwrap().pending);
        let stored = db.stored_feeds().await.unwrap();
        assert_eq!(stored[0].pending, 2, "{stored:?}");
    }
}
