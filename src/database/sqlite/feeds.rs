//! Feed-scoped reads: what a feed holds, joining `feed_packages` to
//! `packages`.

use sqlx::{AssertSqlSafe, Row};

use crate::database::{
    canonical_id, AdminFilter, AdminOverview, AdminPackageSummary, DatabaseStats, FeedVersion,
    RetentionVersion, VersionFootprint, VersionKey,
};
use crate::error::{Error, Result};
use crate::models::Package;
use crate::version::NuGetVersion;

use super::packages::row_to_feed_package;
use super::{placeholders, SqliteDatabase, ID_CHUNK};

pub(super) async fn find(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    version: &NuGetVersion,
) -> Result<Option<Package>> {
    let row = sqlx::query(concat!(
        feed_select!(),
        " WHERE fp.feed = ?1 AND fp.lower_id = ?2 \
           AND p.normalized_version = ?3 AND fp.enabled = 1 AND fp.pending = 0"
    ))
    .bind(feed)
    .bind(canonical_id(id))
    .bind(version.normalized())
    .fetch_optional(&db.pool)
    .await?;
    row.as_ref()
        .map(|r| row_to_feed_package(r).map(|fv| fv.package))
        .transpose()
}

pub(super) async fn find_versions(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    include_unlisted: bool,
) -> Result<Vec<Package>> {
    find_versions_filtered(db, feed, &canonical_id(id), true, true, !include_unlisted).await
}

pub(super) async fn version_keys(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    include_unlisted: bool,
) -> Result<Vec<VersionKey>> {
    // The visibility rules of `find_versions_filtered`, over two columns.
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT p.original_version, p.is_semver2 \
         FROM packages p \
         JOIN feed_packages fp \
           ON fp.lower_id = p.lower_id AND fp.normalized_version = p.normalized_version \
         WHERE fp.feed = ?1 AND fp.lower_id = ?2 \
           AND fp.enabled = 1 AND fp.pending = 0 \
           AND (?3 = 1 OR fp.listed = 1)",
    )
    .bind(feed)
    .bind(canonical_id(id))
    .bind(i64::from(include_unlisted))
    .fetch_all(&db.pool)
    .await?;
    let mut keys = rows
        .into_iter()
        .map(|(original, is_semver2)| {
            // Read with the rules it was written under, as a full row is.
            let version = NuGetVersion::parse_stored(&original)
                .map_err(|e| Error::InvalidVersion(e.to_string()))?;
            Ok(VersionKey {
                version,
                is_semver2: is_semver2 != 0,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    keys.sort_by(|a, b| a.version.cmp(&b.version));
    Ok(keys)
}

pub(super) async fn find_versions_in(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
    versions: &[String],
) -> Result<Vec<Package>> {
    // The list goes in as one JSON array: a statement with a placeholder per
    // version would be a different statement for every length.
    let wanted = serde_json::to_string(versions)
        .map_err(|e| Error::Other(anyhow::anyhow!("could not encode the version list: {e}")))?;
    let rows = sqlx::query(concat!(
        feed_select!(),
        " WHERE fp.feed = ?1 AND fp.lower_id = ?2 \
           AND fp.enabled = 1 AND fp.pending = 0 \
           AND fp.normalized_version IN (SELECT value FROM json_each(?3))"
    ))
    .bind(feed)
    .bind(canonical_id(id))
    .bind(wanted)
    .fetch_all(&db.pool)
    .await?;
    let mut packages = rows
        .iter()
        .map(|r| row_to_feed_package(r).map(|fv| fv.package))
        .collect::<Result<Vec<_>>>()?;
    packages.sort_by(|a, b| a.version.cmp(&b.version));
    Ok(packages)
}

pub(super) async fn find_all_versions(
    db: &SqliteDatabase,
    feed: &str,
    id: &str,
) -> Result<Vec<FeedVersion>> {
    let rows = sqlx::query(concat!(
        feed_select!(),
        " WHERE fp.feed = ?1 AND fp.lower_id = ?2"
    ))
    .bind(feed)
    .bind(canonical_id(id))
    .fetch_all(&db.pool)
    .await?;
    let mut versions = rows
        .iter()
        .map(row_to_feed_package)
        .collect::<Result<Vec<_>>>()?;
    versions.sort_by(|a, b| a.package.version.cmp(&b.package.version));
    Ok(versions)
}

pub(super) async fn find_all_versions_of(
    db: &SqliteDatabase,
    feed: &str,
    ids: &[String],
) -> Result<Vec<FeedVersion>> {
    let mut versions = Vec::new();
    for chunk in ids.chunks(ID_CHUNK) {
        // The only interpolation is `?2,?3,…`, generated from a range.
        let sql = format!(
            concat!(
                feed_select!(),
                " WHERE fp.feed = ?1 AND fp.lower_id IN ({placeholders})"
            ),
            placeholders = placeholders(2, chunk.len())
        );
        let mut query = sqlx::query(AssertSqlSafe(sql)).bind(feed);
        for id in chunk {
            query = query.bind(canonical_id(id));
        }
        for row in query.fetch_all(&db.pool).await? {
            versions.push(row_to_feed_package(&row)?);
        }
    }
    versions.sort_by(|a, b| {
        a.package
            .lower_id()
            .cmp(&b.package.lower_id())
            .then_with(|| a.package.version.cmp(&b.package.version))
    });
    Ok(versions)
}

pub(super) async fn retention_versions(
    db: &SqliteDatabase,
    feed: &str,
    ids: &[String],
) -> Result<Vec<RetentionVersion>> {
    let mut versions = Vec::new();
    for chunk in ids.chunks(ID_CHUNK) {
        // The only interpolation is `?2,?3,…`, generated from a range.
        let sql = format!(
            "SELECT p.id, p.original_version, p.package_size, p.published, \
                    fp.enabled, fp.pending, fp.pinned, fp.added \
             FROM packages p \
             JOIN feed_packages fp \
               ON fp.lower_id = p.lower_id AND fp.normalized_version = p.normalized_version \
             WHERE fp.feed = ?1 AND fp.lower_id IN ({})",
            placeholders(2, chunk.len())
        );
        let mut query = sqlx::query_as::<_, (String, String, i64, String, i64, i64, i64, String)>(
            AssertSqlSafe(sql),
        )
        .bind(feed);
        for id in chunk {
            query = query.bind(canonical_id(id));
        }
        for (id, original, size, published, enabled, pending, pinned, added) in
            query.fetch_all(&db.pool).await?
        {
            // Read with the rules it was written under, as a full row is.
            let version = NuGetVersion::parse_stored(&original)
                .map_err(|e| Error::InvalidVersion(e.to_string()))?;
            // The fallback of a full row (`row_to_feed_package`): a row that
            // is not RFC 3339 counts from `published`.
            let parse = |t: &str| t.parse::<jiff::Timestamp>();
            let added = match parse(&added) {
                Ok(added) => added,
                Err(_) => parse(&published)
                    .map_err(|e| Error::Other(anyhow::anyhow!("bad published timestamp: {e}")))?,
            };
            versions.push(RetentionVersion {
                id,
                version,
                package_size: size as u64,
                enabled: enabled != 0,
                pending: pending != 0,
                pinned: pinned != 0,
                added,
            });
        }
    }
    versions.sort_by_cached_key(|v| (canonical_id(&v.id), v.version.clone()));
    Ok(versions)
}

pub(super) async fn version_footprints(
    db: &SqliteDatabase,
    ids: &[String],
) -> Result<Vec<VersionFootprint>> {
    let mut out = Vec::new();
    for chunk in ids.chunks(ID_CHUNK) {
        let sql = format!(
            "SELECT fp.lower_id AS lower_id, fp.normalized_version AS normalized_version, \
                    COUNT(*) AS feeds, \
                    COALESCE((SELECT SUM(pf.size) FROM package_files pf \
                              WHERE pf.lower_id = fp.lower_id \
                                AND pf.normalized_version = fp.normalized_version), 0) \
                        AS file_bytes \
             FROM feed_packages fp WHERE fp.lower_id IN ({}) \
             GROUP BY fp.lower_id, fp.normalized_version",
            placeholders(1, chunk.len())
        );
        let mut query = sqlx::query(AssertSqlSafe(sql));
        for id in chunk {
            query = query.bind(canonical_id(id));
        }
        for row in query.fetch_all(&db.pool).await? {
            out.push(VersionFootprint {
                lower_id: row.try_get("lower_id")?,
                normalized_version: row.try_get("normalized_version")?,
                feeds: row.try_get("feeds")?,
                file_bytes: row.try_get::<i64, _>("file_bytes")?.max(0) as u64,
            });
        }
    }
    Ok(out)
}

pub(super) async fn all_package_ids(db: &SqliteDatabase, feed: &str) -> Result<Vec<String>> {
    let rows = sqlx::query(
        r#"SELECT MAX(p.id) AS id FROM packages p JOIN feed_packages fp
               ON fp.lower_id = p.lower_id AND fp.normalized_version = p.normalized_version
           WHERE fp.feed = ?1
           GROUP BY p.lower_id ORDER BY p.lower_id ASC"#,
    )
    .bind(feed)
    .fetch_all(&db.pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| r.try_get::<String, _>("id"))
        .collect::<std::result::Result<_, _>>()?)
}

pub(super) async fn admin_overview(
    db: &SqliteDatabase,
    feed: &str,
    filter: AdminFilter,
    skip: i64,
    take: i64,
) -> Result<AdminOverview> {
    // Every membership counts, as in `all_package_ids`: the dashboard is
    // where an operator finds what clients cannot see yet. One pass over the
    // feed's versions, grouped once, gives both the page and the counters:
    // the totals row comes back even when the page is empty, its page
    // columns NULL then.
    let rows = sqlx::query(
        "WITH per_id AS MATERIALIZED ( \
             SELECT MAX(p.id) AS id, fp.lower_id AS lower_id, COUNT(*) AS versions, \
                    COALESCE(SUM(fp.pending), 0) AS pending, \
                    COALESCE(SUM(fp.flagged), 0) AS flagged, \
                    COALESCE(SUM(fp.enabled = 0), 0) AS disabled, \
                    COALESCE(SUM(fp.pinned), 0) AS pinned, \
                    COALESCE(SUM(fp.listed = 0), 0) AS unlisted \
             FROM feed_packages fp JOIN packages p \
               ON p.lower_id = fp.lower_id AND p.normalized_version = fp.normalized_version \
             WHERE fp.feed = ?1 \
             GROUP BY fp.lower_id \
         ), totals AS ( \
             SELECT COUNT(*) AS total, \
                    COALESCE(SUM(pending > 0), 0) AS total_pending, \
                    COALESCE(SUM(flagged > 0), 0) AS total_flagged, \
                    COALESCE(SUM(disabled > 0), 0) AS total_disabled \
             FROM per_id \
         ), page AS ( \
             SELECT id, lower_id, versions, pending, flagged, disabled, pinned, unlisted \
             FROM per_id \
             WHERE ?2 = 'all' OR (?2 = 'pending' AND pending > 0) \
                OR (?2 = 'flagged' AND flagged > 0) OR (?2 = 'disabled' AND disabled > 0) \
             ORDER BY pending > 0 DESC, flagged > 0 DESC, lower_id ASC LIMIT ?3 OFFSET ?4 \
         ) \
         SELECT totals.total, totals.total_pending, totals.total_flagged, \
                totals.total_disabled, page.id, page.versions, page.pending, page.flagged, \
                page.disabled, page.pinned, page.unlisted \
         FROM totals LEFT JOIN page ON 1 \
         ORDER BY page.pending > 0 DESC, page.flagged > 0 DESC, page.lower_id ASC",
    )
    .bind(feed)
    .bind(filter.as_str())
    .bind(take.max(0))
    .bind(skip.max(0))
    .fetch_all(&db.pool)
    .await?;
    let first = rows
        .first()
        .ok_or(Error::Database(sqlx::Error::RowNotFound))?;
    let mut packages = Vec::with_capacity(rows.len());
    for r in &rows {
        let Some(id) = r.try_get::<Option<String>, _>("id")? else {
            continue;
        };
        packages.push(AdminPackageSummary {
            id,
            versions: r.try_get("versions")?,
            pending: r.try_get("pending")?,
            flagged: r.try_get("flagged")?,
            disabled: r.try_get("disabled")?,
            pinned: r.try_get("pinned")?,
            unlisted: r.try_get("unlisted")?,
        });
    }
    Ok(AdminOverview {
        packages,
        total: first.try_get("total")?,
        pending: first.try_get("total_pending")?,
        flagged: first.try_get("total_flagged")?,
        disabled: first.try_get("total_disabled")?,
    })
}

pub(super) async fn stats(db: &SqliteDatabase, feed: &str) -> Result<DatabaseStats> {
    let row = sqlx::query(
        r#"SELECT
               COUNT(DISTINCT p.lower_id)       AS package_count,
               COUNT(*)                         AS version_count,
               COALESCE(SUM(fp.listed), 0)      AS listed_count,
               COALESCE(SUM(fp.downloads), 0)   AS total_downloads,
               COALESCE(SUM(p.package_size), 0) AS total_size
           FROM packages p JOIN feed_packages fp
               ON fp.lower_id = p.lower_id AND fp.normalized_version = p.normalized_version
           WHERE fp.feed = ?1 AND fp.enabled = 1 AND fp.pending = 0"#,
    )
    .bind(feed)
    .fetch_one(&db.pool)
    .await?;
    let symbol_count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM symbols s WHERE EXISTS (
               SELECT 1 FROM feed_packages fp
               WHERE fp.feed = ?1 AND fp.lower_id = s.lower_id
                 AND fp.normalized_version = s.normalized_version)"#,
    )
    .bind(feed)
    .fetch_one(&db.pool)
    .await?;
    // The size counts each blob once: identical files share their bytes,
    // so this is what the feed's files take on disk.
    let files = sqlx::query(
        "SELECT COUNT(*) AS n, \
                COALESCE((SELECT SUM(size) FROM (SELECT DISTINCT pf2.sha256, pf2.size \
                    FROM package_files pf2 JOIN feed_packages fp2 \
                      ON fp2.lower_id = pf2.lower_id \
                     AND fp2.normalized_version = pf2.normalized_version \
                    WHERE fp2.feed = ?1 AND fp2.enabled = 1 AND fp2.pending = 0)), 0) AS bytes \
         FROM package_files pf JOIN feed_packages fp \
           ON fp.lower_id = pf.lower_id AND fp.normalized_version = pf.normalized_version \
         WHERE fp.feed = ?1 AND fp.enabled = 1 AND fp.pending = 0",
    )
    .bind(feed)
    .fetch_one(&db.pool)
    .await?;
    Ok(DatabaseStats {
        package_count: row.try_get("package_count")?,
        version_count: row.try_get("version_count")?,
        listed_count: row.try_get("listed_count")?,
        total_downloads: row.try_get("total_downloads")?,
        total_size: row.try_get("total_size")?,
        file_count: files.try_get("n")?,
        file_bytes: files.try_get("bytes")?,
        symbol_count,
    })
}

pub(super) async fn recent_packages(
    db: &SqliteDatabase,
    feed: &str,
    limit: i64,
) -> Result<Vec<Package>> {
    let rows = sqlx::query(concat!(
        feed_select!(),
        " WHERE fp.feed = ?1 AND fp.listed = 1 AND fp.enabled = 1 AND fp.pending = 0 \
         ORDER BY p.published DESC LIMIT ?2"
    ))
    .bind(feed)
    .bind(limit.max(0))
    .fetch_all(&db.pool)
    .await?;
    rows.iter()
        .map(|r| row_to_feed_package(r).map(|fv| fv.package))
        .collect()
}

async fn find_versions_filtered(
    db: &SqliteDatabase,
    feed: &str,
    lower_id: &str,
    include_prerelease: bool,
    include_semver2: bool,
    listed_only: bool,
) -> Result<Vec<Package>> {
    // Public listings never include disabled or pending memberships.
    let rows = sqlx::query(concat!(
        feed_select!(),
        " WHERE fp.feed = ?1 AND fp.lower_id = ?2 \
           AND fp.enabled = 1 AND fp.pending = 0 \
           AND (?3 = 1 OR fp.listed = 1) \
           AND (?4 = 1 OR p.is_prerelease = 0) \
           AND (?5 = 1 OR p.is_semver2 = 0)"
    ))
    .bind(feed)
    .bind(lower_id)
    .bind(i64::from(!listed_only))
    .bind(i64::from(include_prerelease))
    .bind(i64::from(include_semver2))
    .fetch_all(&db.pool)
    .await?;

    let mut packages = rows
        .iter()
        .map(|r| row_to_feed_package(r).map(|fv| fv.package))
        .collect::<Result<Vec<_>>>()?;
    packages.sort_by(|a, b| a.version.cmp(&b.version));
    Ok(packages)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;

    #[tokio::test]
    async fn feeds_are_isolated_in_listings() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        db.add_to_feed("a", &sample("Only.A", "1.0.0"))
            .await
            .unwrap();
        db.add_to_feed("b", &sample("Only.B", "1.0.0"))
            .await
            .unwrap();

        assert_eq!(db.all_package_ids("a").await.unwrap(), vec!["Only.A"]);
        assert_eq!(db.all_package_ids("b").await.unwrap(), vec!["Only.B"]);
        let page_a = db.search("a", &SearchRequest::default()).await.unwrap();
        assert_eq!(page_a.total_hits, 1);
        assert_eq!(page_a.groups[0].latest().id, "Only.A");
    }

    #[tokio::test]
    async fn versions_are_sorted_and_filtered() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        for v in ["1.0.0", "1.0.1", "2.0.0-rc.1", "0.9.0"] {
            db.add_to_feed(FEED, &sample("Pkg", v)).await.unwrap();
        }
        let all = db.find_versions(FEED, "pkg", false).await.unwrap();
        let versions: Vec<String> = all.iter().map(|p| p.normalized_version()).collect();
        assert_eq!(versions, vec!["0.9.0", "1.0.0", "1.0.1", "2.0.0-rc.1"]);

        // Hide an unlisted version.
        let v = NuGetVersion::parse("1.0.1").unwrap();
        assert!(db.set_listed(FEED, "pkg", &v, false).await.unwrap());
        let listed = db.find_versions(FEED, "pkg", false).await.unwrap();
        assert_eq!(listed.len(), 3);
        let with_unlisted = db.find_versions(FEED, "pkg", true).await.unwrap();
        assert_eq!(with_unlisted.len(), 4);
    }

    /// `Pkg` `version` in [`FEED`], waiting for approval.
    async fn add_pending(db: &SqliteDatabase, version: &str) {
        let package = sample("Pkg", version);
        db.upsert_package_data(&package).await.unwrap();
        db.add_membership(&Membership {
            pending: true,
            ..Membership::active(FEED, &package)
        })
        .await
        .unwrap();
    }

    /// `PERF-18`: retention reads these instead of full rows, so they must say
    /// what the full rows say about every version, withheld ones included.
    #[tokio::test]
    async fn retention_versions_are_the_full_rows_narrowed() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        for v in ["1.0.0", "2.0.0-rc.1", "0.9.0"] {
            db.add_to_feed(FEED, &sample("Pkg", v)).await.unwrap();
        }
        add_pending(&db, "4.0.0").await;
        let v = |s: &str| NuGetVersion::parse(s).unwrap();
        db.set_pinned(FEED, "pkg", &v("0.9.0"), true).await.unwrap();
        db.set_enabled(FEED, "pkg", &v("1.0.0"), false)
            .await
            .unwrap();
        db.add_to_feed(FEED, &sample("Other.Pkg", "3.0.0"))
            .await
            .unwrap();
        db.add_to_feed("other", &sample("Pkg", "9.0.0"))
            .await
            .unwrap();

        let ids = ["pkg".to_string(), "other.pkg".to_string()];
        let narrow = db.retention_versions(FEED, &ids).await.unwrap();
        let full: Vec<RetentionVersion> = db
            .find_all_versions_of(FEED, &ids)
            .await
            .unwrap()
            .into_iter()
            .map(|fv| RetentionVersion {
                id: fv.package.id,
                version: fv.package.version,
                package_size: fv.package.package_size,
                enabled: fv.package.enabled,
                pending: fv.pending,
                pinned: fv.pinned,
                added: fv.added,
            })
            .collect();
        assert_eq!(narrow, full);
        assert_eq!(narrow.len(), 5);
        assert!(narrow.iter().any(|r| r.pinned && r.version == v("0.9.0")));
        assert!(narrow.iter().any(|r| !r.enabled && r.version == v("1.0.0")));
        assert!(narrow.iter().any(|r| r.pending && r.version == v("4.0.0")));
    }

    #[tokio::test]
    async fn version_keys_are_the_versions_find_versions_serves() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        for v in ["1.0.0", "1.0.1", "2.0.0-rc.1", "0.9.0", "3.0.0"] {
            db.add_to_feed(FEED, &sample("Pkg", v)).await.unwrap();
        }
        add_pending(&db, "4.0.0").await;
        // SemVer2 by its dependencies, which the version does not show.
        let mut by_dependency = sample("Pkg", "5.0.0");
        by_dependency.is_semver2 = true;
        db.add_to_feed(FEED, &by_dependency).await.unwrap();
        // Another feed's versions, and another package's, are not this one's.
        db.add_to_feed("other", &sample("Pkg", "9.0.0"))
            .await
            .unwrap();
        db.add_to_feed(FEED, &sample("Pkg.Other", "8.0.0"))
            .await
            .unwrap();
        let v = |s: &str| NuGetVersion::parse(s).unwrap();
        db.set_listed(FEED, "pkg", &v("1.0.1"), false)
            .await
            .unwrap();
        db.set_enabled(FEED, "pkg", &v("3.0.0"), false)
            .await
            .unwrap();

        for include_unlisted in [true, false] {
            let keys = db
                .version_keys(FEED, "Pkg", include_unlisted)
                .await
                .unwrap();
            let full = db
                .find_versions(FEED, "Pkg", include_unlisted)
                .await
                .unwrap();
            let from_rows: Vec<VersionKey> = full
                .iter()
                .map(|p| VersionKey {
                    version: p.version.clone(),
                    is_semver2: p.is_semver2,
                })
                .collect();
            assert_eq!(keys, from_rows, "include_unlisted = {include_unlisted}");
        }
        let all: Vec<(String, bool)> = db
            .version_keys(FEED, "pkg", true)
            .await
            .unwrap()
            .into_iter()
            .map(|k| (k.version.normalized(), k.is_semver2))
            .collect();
        let expected = [
            ("0.9.0", false),
            ("1.0.0", false),
            ("1.0.1", false),
            ("2.0.0-rc.1", true),
            ("5.0.0", true),
        ]
        .map(|(v, s)| (v.to_string(), s));
        assert_eq!(all, expected);
        assert!(db
            .version_keys(FEED, "nope", true)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn find_versions_in_reads_only_the_versions_asked_for() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        for v in ["1.0.0", "1.0.1", "2.0.0", "3.0.0"] {
            db.add_to_feed(FEED, &sample("Pkg", v)).await.unwrap();
        }
        add_pending(&db, "4.0.0").await;
        db.add_to_feed("other", &sample("Pkg", "9.0.0"))
            .await
            .unwrap();
        let v = |s: &str| NuGetVersion::parse(s).unwrap();
        db.set_listed(FEED, "pkg", &v("1.0.1"), false)
            .await
            .unwrap();
        db.set_enabled(FEED, "pkg", &v("3.0.0"), false)
            .await
            .unwrap();

        let wanted = ["2.0.0", "1.0.1", "3.0.0", "4.0.0", "9.0.0", "7.7.7"].map(String::from);
        let page = db.find_versions_in(FEED, "Pkg", &wanted).await.unwrap();
        // Ascending; unlisted included and marked; nothing withheld, nothing
        // of another feed, nothing that was not asked for.
        let got: Vec<(String, bool)> = page
            .iter()
            .map(|p| (p.normalized_version(), p.listed))
            .collect();
        assert_eq!(
            got,
            [("1.0.1".to_string(), false), ("2.0.0".to_string(), true)]
        );
        // The rows are whole.
        assert_eq!(page[1].description, "description for Pkg");
        assert!(db
            .find_versions_in(FEED, "pkg", &[])
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn all_package_ids_and_stats() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        db.add_to_feed(FEED, &sample("Alpha", "1.0.0"))
            .await
            .unwrap();
        db.add_to_feed(FEED, &sample("Alpha", "1.1.0"))
            .await
            .unwrap();
        db.add_to_feed(FEED, &sample("Beta", "2.0.0"))
            .await
            .unwrap();
        let v = NuGetVersion::parse("2.0.0").unwrap();
        db.increment_downloads(FEED, "beta", &v).await.unwrap();

        let ids = db.all_package_ids(FEED).await.unwrap();
        assert_eq!(ids, vec!["Alpha".to_string(), "Beta".to_string()]);

        let stats = db.stats(FEED).await.unwrap();
        assert_eq!(stats.package_count, 2);
        assert_eq!(stats.version_count, 3);
        assert_eq!(stats.listed_count, 3);
        assert_eq!(stats.total_downloads, 1);
        assert!(stats.total_size > 0);
        assert_eq!(stats.symbol_count, 0);
    }

    #[tokio::test]
    async fn the_admin_overview_puts_pending_first_and_counts_every_version() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        for (id, version) in [
            ("Alpha", "1.0.0"),
            ("Alpha", "1.1.0"),
            ("Beta", "1.0.0"),
            ("Zed", "1.0.0"),
        ] {
            db.add_to_feed(FEED, &sample(id, version)).await.unwrap();
        }
        let gated = |id: &str, version: &str, pending: bool, flagged: bool| {
            let p = sample(id, version);
            let m = Membership {
                pending,
                flagged,
                ..Membership::active(FEED, &p)
            };
            (p, m)
        };
        for (p, m) in [
            gated("Zed", "2.0.0", true, false),
            gated("Beta", "2.0.0", false, true),
            gated("Gamma", "1.0.0", true, true),
        ] {
            db.upsert_package_data(&p).await.unwrap();
            db.add_membership(&m).await.unwrap();
        }
        // A disabled version is still one of the package's.
        let v = NuGetVersion::parse("1.1.0").unwrap();
        assert!(db.set_enabled(FEED, "alpha", &v, false).await.unwrap());
        // Another feed's pending versions are not this one's.
        let (p, mut m) = gated("Alpha", "9.0.0", true, true);
        m.feed = "elsewhere".into();
        db.upsert_package_data(&p).await.unwrap();
        db.add_membership(&m).await.unwrap();

        let all = db
            .admin_overview(FEED, AdminFilter::All, 0, 10)
            .await
            .unwrap();
        let row = |id: &str, versions, pending, flagged, disabled| AdminPackageSummary {
            id: id.into(),
            versions,
            pending,
            flagged,
            disabled,
            pinned: 0,
            unlisted: 0,
        };
        assert_eq!(
            all.packages,
            vec![
                row("Gamma", 1, 1, 1, 0),
                row("Zed", 2, 1, 0, 0),
                row("Beta", 2, 0, 1, 0),
                row("Alpha", 2, 0, 0, 1),
            ]
        );
        assert_eq!((all.total, all.pending, all.flagged), (4, 2, 2));
        // `D1-5`: what is disabled stays findable, and what is pinned shows.
        assert_eq!(all.disabled, 1);
        let disabled = db
            .admin_overview(FEED, AdminFilter::Disabled, 0, 10)
            .await
            .unwrap();
        assert_eq!(
            disabled
                .packages
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["Alpha"]
        );
        assert_eq!(disabled.matching(AdminFilter::Disabled), 1);
        assert!(db
            .set_pinned(FEED, "beta", &NuGetVersion::parse("2.0.0").unwrap(), true)
            .await
            .unwrap());
        let pinned = db
            .admin_overview(FEED, AdminFilter::All, 0, 10)
            .await
            .unwrap();
        assert_eq!(pinned.packages[2].pinned, 1);
        // `D2-7`: and what a client's delete unlisted.
        assert!(db
            .set_listed(FEED, "beta", &NuGetVersion::parse("2.0.0").unwrap(), false)
            .await
            .unwrap());
        let unlisted = db
            .admin_overview(FEED, AdminFilter::All, 0, 10)
            .await
            .unwrap();
        assert_eq!(unlisted.packages[2].unlisted, 1);
        assert_eq!(unlisted.packages[3].unlisted, 0);

        let ids = |o: &AdminOverview| o.packages.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        let pending = db
            .admin_overview(FEED, AdminFilter::Pending, 0, 10)
            .await
            .unwrap();
        assert_eq!(ids(&pending), ["Gamma", "Zed"]);
        assert_eq!(pending.matching(AdminFilter::Pending), 2);
        let flagged = db
            .admin_overview(FEED, AdminFilter::Flagged, 0, 10)
            .await
            .unwrap();
        assert_eq!(ids(&flagged), ["Gamma", "Beta"]);
        // The counts are the feed's, whatever the filter and the page.
        assert_eq!((flagged.total, flagged.pending, flagged.flagged), (4, 2, 2));

        let page = db
            .admin_overview(FEED, AdminFilter::All, 1, 2)
            .await
            .unwrap();
        assert_eq!(ids(&page), ["Zed", "Beta"]);
        assert_eq!(page.total, 4);
        // A filter and a page together: the second pending package, and the
        // filter's own count for the pager.
        let pending_page = db
            .admin_overview(FEED, AdminFilter::Pending, 1, 1)
            .await
            .unwrap();
        assert_eq!(ids(&pending_page), ["Zed"]);
        assert_eq!(pending_page.matching(AdminFilter::Pending), 2);
        assert_eq!(pending_page.total, 4);
        // Past the end: no rows, the counts all the same.
        let past = db
            .admin_overview(FEED, AdminFilter::Flagged, 5, 10)
            .await
            .unwrap();
        assert!(past.packages.is_empty());
        assert_eq!((past.total, past.pending, past.flagged), (4, 2, 2));

        let empty = db
            .admin_overview("nothing", AdminFilter::All, 0, 10)
            .await
            .unwrap();
        assert_eq!(empty, AdminOverview::default());
    }

    #[tokio::test]
    async fn recent_packages_orders_by_publish_time() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        let mut older = sample("Old", "1.0.0");
        older.published = Timestamp::now() - jiff::SignedDuration::from_hours(24 * 5);
        let newer = sample("New", "1.0.0");
        db.add_to_feed(FEED, &older).await.unwrap();
        db.add_to_feed(FEED, &newer).await.unwrap();
        let recent = db.recent_packages(FEED, 10).await.unwrap();
        assert_eq!(recent[0].id, "New");
        assert_eq!(recent[1].id, "Old");
        assert_eq!(db.recent_packages(FEED, 1).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn recent_packages_shows_only_what_search_shows() {
        let db = SqliteDatabase::in_memory().await.unwrap();
        for id in ["Listed", "Unlisted", "Disabled"] {
            db.add_to_feed(FEED, &sample(id, "1.0.0")).await.unwrap();
        }
        let pending = sample("Pending", "1.0.0");
        db.upsert_package_data(&pending).await.unwrap();
        db.add_membership(&Membership {
            pending: true,
            ..Membership::active(FEED, &pending)
        })
        .await
        .unwrap();
        let v = NuGetVersion::parse("1.0.0").unwrap();
        assert!(db.set_listed(FEED, "unlisted", &v, false).await.unwrap());
        assert!(db.set_enabled(FEED, "disabled", &v, false).await.unwrap());
        let recent = db.recent_packages(FEED, 10).await.unwrap();
        let ids: Vec<&str> = recent.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["Listed"]);
    }
}
