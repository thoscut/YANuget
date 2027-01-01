//! Changing a feed through the NuGet push API: pushing a package or a symbol
//! package (streamed to a temp file, then indexed), deleting or unlisting a
//! version, and relisting it.

use axum::extract::{FromRequest, Multipart, Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::StreamExt;

use super::helpers::{
    check_id, content_length, detached, map_upload_err, parse_version, to_io_err,
};
use super::{AppState, FeedCounters};
use crate::config::OverwriteMode;
use crate::error::{Error, Result};
use crate::indexing::{self, DeleteForGood, IndexOptions};
use crate::retention::{self, RetentionPolicy};
use crate::space::Reservation;
use crate::storage::TempPath;
use crate::streaming::{self, StreamSummary};
use crate::symbols;

pub(super) async fn push_package(
    State(state): State<AppState>,
    request: Request,
) -> Result<Response> {
    // Where the version is approved, for the warning on a gated feed: the
    // address the pusher reached this server at.
    let admin_page = state
        .feed
        .admin
        .is_enabled()
        .then(|| state.url_builder(request.headers()).base().to_string());
    let (temp, summary) = receive_push(&state, request).await?;

    let options = IndexOptions {
        overwrite: state.feed.allow_overwrite,
        pending: state.feed.requires_approval,
        license_policy: state.feed.license_policy.clone(),
        // A push is self-describing: the manifest defines the identity.
        expect: None,
        reserved_elsewhere: state.feed.reserved_elsewhere.clone(),
        // Read only when a pending-only push replaces a build every feed
        // holding it gets (see `indexing`): not copied for any other push.
        other_license_policies: if state.feed.allow_overwrite == OverwriteMode::PendingOnly {
            state
                .feeds
                .iter()
                .filter(|f| f.name != state.feed.name)
                .map(|f| (f.name.clone(), f.license_policy.clone()))
                .collect()
        } else {
            Vec::new()
        },
        unlisted: false,
        delete_for_good: if state.feed.hard_delete_enabled {
            DeleteForGood::PushKey
        } else if state.feed.admin.is_enabled() {
            DeleteForGood::Admin
        } else {
            DeleteForGood::No
        },
        // `P2-6`: a refusal names the feed that holds the version only where
        // anyone may read that feed anyway.
        nameable_feeds: state
            .feeds
            .iter()
            .filter(|f| f.readable_by_all && f.name != state.feed.name)
            .map(|f| f.name.clone())
            .collect(),
    };
    let state = state.clone();
    let warnings = detached(async move {
        let result = indexing::index_package(
            state.storage.as_ref(),
            state.db.as_ref(),
            state.feed(),
            temp.path().to_path_buf(),
            summary,
            &options,
        )
        .await?;
        FeedCounters::count(&state.feed.counters.pushes);
        // Pushing a deleted version back is how it is un-deleted for the
        // mirror.
        if let Err(e) = state
            .db
            .clear_tombstone(state.feed(), &result.id, &result.version)
            .await
        {
            tracing::warn!(id = %result.id, error = %e, "could not clear the version's tombstone");
        }

        // Optionally prune older versions of this id in this feed
        // (best-effort: never fail the push because of retention).
        let mut pruned = 0;
        if state.feed.retention.enabled && state.feed.retention.prune_on_push {
            let policy = RetentionPolicy::from(&state.feed.retention);
            match retention::prune_package(
                state.storage.as_ref(),
                state.db.as_ref(),
                state.feed(),
                &result.id,
                &policy,
            )
            .await
            {
                Ok(n) => pruned = n,
                Err(e) => tracing::error!(id = %result.id, error = %e, "prune-on-push failed"),
            }
        }
        Ok(push_warnings(
            &state.feed.name,
            admin_page.as_deref(),
            &result,
            pruned,
        ))
    })
    .await?;

    // NuGet, dotnet and choco print an `X-NuGet-Warning` after the push: a
    // bare `201` read as "published" when the version still waits for an
    // approval, carries a policy flag, or took older versions with it.
    let mut response = StatusCode::CREATED.into_response();
    for warning in warnings {
        if let Ok(value) = HeaderValue::from_str(&warning) {
            response.headers_mut().append("x-nuget-warning", value);
        }
    }
    Ok(response)
}

/// What a person who pushed `result` to `feed` should know beyond "created",
/// each with what they can do about it: where the version is approved (the
/// feed's address, `feed_base`, when it has an admin area), and what a
/// license flag means for the version and how to clear it.
fn push_warnings(
    feed: &str,
    feed_base: Option<&str>,
    result: &indexing::IndexResult,
    pruned: usize,
) -> Vec<String> {
    let v = result.version.normalized();
    let id = &result.id;
    let mut warnings = Vec::new();
    if result.pending {
        // The address goes last and without a full stop: ids hold dots, and
        // a terminal that links it would take a trailing one along (`P2-10`).
        let place = feed_base
            .map(|base| format!(" (admin page: {base}/admin/packages/{})", id.to_lowercase()))
            .unwrap_or_else(|| ".".to_string());
        warnings.push(format!(
            "{id} {v} is pending in feed {feed}: clients will not see it until an admin \
             approves it{place}"
        ));
    }
    if let Some(reason) = &result.flag_reason {
        // `P3-3`: the way out depends on why. A blocked license stays
        // refused even when it is also allowed, and a package without one
        // has nothing to add to a list.
        let way_out = if reason == "package declares no license" {
            "If that is acceptable to you, ask an admin to set \
             license_policy.allow_unlicensed = true; otherwise publish a new version that \
             declares a license."
        } else if reason.ends_with(" is blocked") {
            "If the license is acceptable to you, ask an admin to remove it from \
             license_policy.blocked; otherwise publish a new version under another license."
        } else {
            "If the license is acceptable to you, ask an admin to add it to \
             license_policy.allowed; otherwise publish a new version under an allowed license."
        };
        // A header value is one line of visible ASCII; the reason may not be.
        let reason: String = reason
            .chars()
            .map(|c| {
                if c.is_ascii_graphic() || c == ' ' {
                    c
                } else {
                    '?'
                }
            })
            .collect();
        warnings.push(format!(
            "{id} {v} was flagged by the license policy of feed {feed}: {reason}. The \
             version was accepted and is marked; an admin may disable it. {way_out}"
        ));
    }
    if pruned > 0 {
        warnings.push(format!(
            "retention removed {pruned} older version{s} of {id} from feed {feed} \
             (prune_on_push).",
            s = if pruned == 1 { "" } else { "s" }
        ));
    }
    warnings
}

/// The part of a push that a package and a symbol package share: check the
/// push key, then stream the body (raw or multipart) to a fresh temp file,
/// synced to disk. The temp file is removed on every way out that does not
/// store it — an error here, a failed index later, or a dropped connection.
async fn receive_push(state: &AppState, request: Request) -> Result<(TempPath, StreamSummary)> {
    let headers = request.headers();
    if !state.feed.auth.check_headers(headers) {
        return Err(Error::Unauthorized);
    }
    let is_multipart = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.starts_with("multipart/"));

    let declared = content_length(headers);
    let limit = state.config.max_package_size_bytes;
    check_declared_size(declared, limit, is_multipart)?;
    let reservation = state.reserve_disk_space(declared).await?;
    let (temp, mut file) = state.create_temp().await?;

    let summary =
        write_upload(request, &mut file, is_multipart, limit, state, &reservation).await?;
    drop(reservation);
    // Flush the OS page cache to stable storage before the payload is renamed
    // into the store. The database row that follows says the package exists; if
    // a crash lands between the rename and the kernel's own writeback, that row
    // would point at a truncated or empty file.
    file.sync_all().await?;
    drop(file);
    Ok((temp, summary))
}

/// What a multipart push may add around the package: the boundaries and part
/// headers, a few hundred bytes from any real client.
const MULTIPART_OVERHEAD: u64 = 64 * 1024;

/// Refuse a push whose `Content-Length` says it is over the package size
/// limit (`413`) before anything is reserved or written: the reservation
/// would otherwise promise that length to an upload the streaming cap is
/// bound to stop, and keep it promised for as long as the client trickles.
/// A multipart body may be [`MULTIPART_OVERHEAD`] longer than the package.
fn check_declared_size(declared: Option<u64>, limit: Option<u64>, multipart: bool) -> Result<()> {
    let (Some(size), Some(limit)) = (declared, limit) else {
        return Ok(());
    };
    let allowed = if multipart {
        limit.saturating_add(MULTIPART_OVERHEAD)
    } else {
        limit
    };
    if size > allowed {
        return Err(Error::PayloadTooLarge(format!(
            "the request is {size} bytes, over the {limit}-byte package size limit"
        )));
    }
    Ok(())
}

/// Write the upload (raw body or the first multipart file field) to `file`.
async fn write_upload(
    request: Request,
    file: &mut tokio::fs::File,
    is_multipart: bool,
    limit: Option<u64>,
    state: &AppState,
    reservation: &Reservation,
) -> Result<StreamSummary> {
    if is_multipart {
        let mut multipart = Multipart::from_request(request, state)
            .await
            .map_err(|e| Error::BadRequest(format!("invalid multipart body: {e}")))?;
        // The package is the first field; NuGet sends exactly one file part.
        let field = multipart
            .next_field()
            .await
            .map_err(|e| Error::BadRequest(format!("invalid multipart field: {e}")))?
            .ok_or_else(|| Error::BadRequest("multipart body contained no file".into()))?;
        let stream = Box::pin(field.map(|r| r.map_err(to_io_err)));
        let mut file = state.reserve_guard(file, reservation);
        streaming::stream_to_writer_limited(
            stream,
            &mut file,
            limit,
            state.config.upload_idle_timeout(),
        )
        .await
        .map_err(map_upload_err)
    } else {
        let stream = Box::pin(
            request
                .into_body()
                .into_data_stream()
                .map(|r| r.map_err(to_io_err)),
        );
        let mut file = state.reserve_guard(file, reservation);
        streaming::stream_to_writer_limited(
            stream,
            &mut file,
            limit,
            state.config.upload_idle_timeout(),
        )
        .await
        .map_err(map_upload_err)
    }
}

pub(super) async fn delete_package(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, version)): Path<(String, String)>,
) -> Result<Response> {
    check_id(&id)?;
    if !state.feed.auth.check_headers(&headers) {
        return Err(Error::Unauthorized);
    }
    let version = parse_version(&version)?;

    if state.feed.hard_delete_enabled {
        // Hard delete removes this feed's membership (and, when it was the last
        // feed, the payload, sidecars and indexed symbols). Detached, so a
        // client that disconnects cannot stop it between the membership and
        // the tombstone that keeps a mirror from fetching the version back.
        let purging = state.clone();
        let removed = detached(async move {
            retention::purge_version(
                purging.storage.as_ref(),
                purging.db.as_ref(),
                purging.feed(),
                &id,
                &version,
            )
            .await
        })
        .await?;
        if removed {
            Ok(StatusCode::NO_CONTENT.into_response())
        } else {
            Err(Error::PackageNotFound)
        }
    } else {
        // The NuGet client's "delete" means "unlist".
        let updated = state
            .db
            .set_listed(state.feed(), &id, &version, false)
            .await?;
        if !updated {
            return Err(Error::PackageNotFound);
        }
        // The client reports "deleted successfully" either way, so say what
        // actually happened: NuGet prints an `X-NuGet-Warning` as a warning.
        // Without it, "deleted" read as gone — and the next push of a fixed
        // build under the same version was refused with a bare 409.
        let warning = format!(
            "{id} {v} was unlisted, not deleted: it can still be downloaded, and pushing {v} \
             again is refused. With hard_delete_enabled, a delete removes it for good.",
            v = version.normalized()
        );
        let mut response = StatusCode::NO_CONTENT.into_response();
        if let Ok(value) = HeaderValue::from_str(&warning) {
            response.headers_mut().insert("x-nuget-warning", value);
        }
        Ok(response)
    }
}

pub(super) async fn relist_package(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, version)): Path<(String, String)>,
) -> Result<StatusCode> {
    check_id(&id)?;
    if !state.feed.auth.check_headers(&headers) {
        return Err(Error::Unauthorized);
    }
    let version = parse_version(&version)?;
    if state
        .db
        .set_listed(state.feed(), &id, &version, true)
        .await?
    {
        Ok(StatusCode::OK)
    } else {
        Err(Error::PackageNotFound)
    }
}

pub(super) async fn push_symbol_package(
    State(state): State<AppState>,
    request: Request,
) -> Result<Response> {
    // The size and hash are computed while the bytes stream past, so recording
    // them costs nothing. Dropping them left the one number in the log that says
    // how much a symbol push actually cost, and any later question about which
    // bytes were stored, unanswerable.
    let (temp, summary) = receive_push(&state, request).await?;

    let indexing = state.clone();
    let result = detached(async move {
        symbols::index_symbol_package(
            indexing.storage.as_ref(),
            indexing.db.as_ref(),
            indexing.feed(),
            temp.path().to_path_buf(),
        )
        .await
    })
    .await?;
    tracing::info!(
        id = %result.id,
        version = %result.version.normalized(),
        indexed = result.indexed,
        skipped = result.skipped,
        bytes = summary.size,
        sha512 = %summary.sha512_base64,
        "indexed symbol package",
    );
    Ok(StatusCode::CREATED.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `T1-8`: a license reason is the package's own text, and may hold
    /// anything. A warning that is not a valid header value is dropped
    /// without a word, so the reason has to be made one.
    #[test]
    fn a_flag_reason_that_is_no_header_value_is_made_one() {
        let result = indexing::IndexResult {
            id: "Pkg".into(),
            version: crate::version::NuGetVersion::parse("1.0.0").unwrap(),
            pending: false,
            flag_reason: Some("MIT\nÄ\u{7f}".into()),
        };
        let warnings = push_warnings("dev", None, &result, 0);
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0]
                .starts_with("Pkg 1.0.0 was flagged by the license policy of feed dev: MIT???"),
            "{}",
            warnings[0]
        );
        for warning in &warnings {
            assert!(HeaderValue::from_str(warning).is_ok(), "{warning:?}");
        }
    }

    /// `P1-11`: each warning says what the pusher can do: where the version
    /// is approved, and what a license flag means and how to clear it.
    #[test]
    fn push_warnings_say_what_can_be_done() {
        let result = indexing::IndexResult {
            id: "Gpl.Thing".into(),
            version: crate::version::NuGetVersion::parse("1.0.0").unwrap(),
            pending: true,
            flag_reason: Some("license \"GPL-3.0-only\" is not allowed".into()),
        };
        let warnings = push_warnings("stable", Some("https://nuget.test/stable"), &result, 0);
        // `P2-10`: the address ends the warning, with no full stop to be
        // taken along into it.
        assert_eq!(
            warnings[0],
            "Gpl.Thing 1.0.0 is pending in feed stable: clients will not see it until an \
             admin approves it (admin page: https://nuget.test/stable/admin/packages/gpl.thing)"
        );
        // `P2-9`: ways out a pusher of someone else's package can take.
        assert!(
            warnings[1].ends_with(
                "The version was accepted and is marked; an admin may disable it. If the \
                 license is acceptable to you, ask an admin to add it to \
                 license_policy.allowed; otherwise publish a new version under an allowed \
                 license."
            ),
            "{}",
            warnings[1]
        );
        // A feed without an admin area has no page to point at.
        let warnings = push_warnings("stable", None, &result, 0);
        assert!(
            warnings[0].ends_with("until an admin approves it."),
            "{}",
            warnings[0]
        );
        // `P3-3`: a blocked license and a missing one have their own way out.
        for (reason, way_out) in [
            (
                "license \"GPL-3.0-only\" is blocked",
                "ask an admin to remove it from license_policy.blocked; otherwise publish \
                 a new version under another license.",
            ),
            (
                "package declares no license",
                "ask an admin to set license_policy.allow_unlicensed = true; otherwise \
                 publish a new version that declares a license.",
            ),
        ] {
            let result = indexing::IndexResult {
                pending: false,
                flag_reason: Some(reason.into()),
                ..result.clone()
            };
            let warnings = push_warnings("stable", None, &result, 0);
            assert!(warnings[0].ends_with(way_out), "{}", warnings[0]);
            assert!(
                !warnings[0].contains("license_policy.allowed"),
                "{}",
                warnings[0]
            );
        }
    }
}
