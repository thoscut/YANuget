//! Files attached to package versions: disk images (`.wim`) and archives a
//! package's install script fetches at install time.
//!
//! * **Download** `GET|HEAD {feed}/files/{id}/{version}/{name}` — streamed,
//!   resumable (`Range`, `If-Range`), with a strong `ETag` (the SHA-256),
//!   `Last-Modified` and `Repr-Digest`, which is everything BITS and
//!   `Invoke-WebRequest -Resume` rely on. `…/index.json` lists a version's files.
//! * **Upload in one request** `PUT {feed}/api/v2/files/{id}/{version}/{name}`.
//! * **Resumable upload**: the tus 1.0.0 protocol (core, creation, expiration
//!   and termination) under `{feed}/api/v2/uploads`, so a multi-gigabyte
//!   upload that drops continues where it stopped.
//! * **Delete** `DELETE {feed}/api/v2/files/{id}/{version}/{name}`.
//!
//! The bytes are stored once, under their SHA-256, in the blob store; a file
//! is a named reference to a blob from one version. So nothing a client sends
//! ever becomes part of a path on the server, identical images uploaded for
//! several versions take the space of one, and a file goes wherever its
//! version goes — deleted with it, pruned with it, visible in every feed that
//! holds it.
//!
//! Uploading needs the feed's push key, and a push key must be configured: a
//! feed left open for package pushes does not accept multi-gigabyte files from
//! anyone who can reach it.

use crate::time::ToRfc3339;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use base64::Engine;
use futures::StreamExt;
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use super::helpers::{
    check_id, content_length, detached, map_upload_err, parse_stored_version, parse_version,
    to_io_err,
};
use super::state::Access;
use super::{files, AppState};
use crate::config::OverwriteMode;
use crate::database::{PackageFile, UploadSession};
use crate::error::{Error, Result};
use crate::storage::{PackageContent, TempPath};
use crate::streaming;
use crate::version::NuGetVersion;

const OCTET_STREAM: &str = "application/octet-stream";
const TUS_VERSION: &str = "1.0.0";
const TUS_EXTENSIONS: &str = "creation,expiration,termination";

// ---------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------

pub(super) async fn download(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    Path((id, version, name)): Path<(String, String, String)>,
) -> Result<Response> {
    check_id(&id)?;
    if !state.feed.preview_auth.presented(&headers) {
        state.require_read(&headers)?;
    }
    if !state.config.files.enabled {
        return Err(Error::PackageNotFound);
    }
    let v = parse_version(&version)?;
    // Only what a client may fetch here: a disabled or pending version's files
    // are withheld like its package (pending ones are served to the feed's
    // preview key).
    let access = state
        .download_access(&headers, &id, &v)
        .await?
        .ok_or_else(|| state.download_miss(&headers))?;
    if name.eq_ignore_ascii_case("index.json") {
        let mut response = index(&state, &headers, &id, &v).await?;
        if access == Access::Preview {
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            );
        }
        access.mark(&mut response);
        return Ok(response);
    }
    let file = state
        .db
        .get_file(&id, &v, &name)
        .await?
        .ok_or(Error::PackageNotFound)?;
    let PackageContent::LocalPath(path) = state.storage.get_blob(&file.sha256).await?;
    let digest = hex::decode(&file.sha256)
        .map(|d| base64::engine::general_purpose::STANDARD.encode(d))
        .ok();
    let mut response = files::serve_local_file(
        path,
        &headers,
        OCTET_STREAM,
        files::FileMeta {
            download_name: Some(&file.name),
            etag: Some(&file.sha256),
            last_modified: Some(file.uploaded),
            sha256_base64: digest.as_deref(),
            // A name can be detached and attached again with other bytes, so
            // never `immutable`; the content-hash ETag makes revalidating cheap.
            cache: match access {
                Access::Public => files::CachePolicy {
                    private: state.feed.read_auth.is_enabled(),
                    immutable: false,
                },
                Access::Preview => access.cache(&state.feed),
            },
        },
    )
    .await?;
    // Whatever the bytes are, a browser only ever saves them: always
    // `application/octet-stream` and `attachment`, and no policy under which
    // a hosted `.html` or `.svg` could run anything from this origin.
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'"),
    );
    // Counted like a package download: once per transfer, only when bytes go
    // out, and off the request path; a preview is not counted.
    access.mark(&mut response);
    if access == Access::Public
        && files::counts_as_download(&method, &headers)
        && files::sends_content(&response)
    {
        let db = state.db.clone();
        tokio::spawn(async move {
            if let Err(e) = db.increment_file_downloads(&id, &v, &name).await {
                tracing::debug!(%id, %name, error = %e, "file download not counted");
            }
        });
    }
    Ok(response)
}

/// `…/files/{id}/{version}/index.json`: the version's files, for scripts.
async fn index(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
    v: &NuGetVersion,
) -> Result<Response> {
    let urls = state.url_builder(headers);
    let list = state.db.files_for(id, v).await?;
    let files: Vec<serde_json::Value> = list
        .iter()
        .map(|f| {
            serde_json::json!({
                "name": f.name,
                "size": f.size,
                "sha256": f.sha256,
                "uploaded": f.uploaded.to_rfc3339(),
                "url": urls.file_download(&f.lower_id, &f.normalized_version, &f.name),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "files": files })).into_response())
}

// ---------------------------------------------------------------------------
// Attaching and detaching (shared by every way in)
// ---------------------------------------------------------------------------

/// Uploading needs the files feature, a configured push key, and that key.
fn authorize_upload(state: &AppState, headers: &HeaderMap) -> Result<()> {
    if !state.config.files.enabled {
        return Err(Error::PackageNotFound);
    }
    if !state.feed.auth.is_enabled() {
        return Err(Error::Forbidden(
            "attached files need a push key: set api_key for this feed".into(),
        ));
    }
    if !state.feed.auth.check_headers(headers) {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

/// The version a file is being attached to, which this feed must hold.
async fn version_in_feed(state: &AppState, id: &str, v: &NuGetVersion) -> Result<()> {
    if state.db.exists(state.feed(), id, v).await? {
        Ok(())
    } else {
        Err(Error::PackageNotFound)
    }
}

/// Whose approvals keep a version's files as they are, and which of them a
/// request may set aside (see [`check_not_approved`]).
///
/// Files hang off the version, not the feed, and the package hash does not
/// cover them: a feed that keeps its membership after a promotion could
/// otherwise replace `setup.exe` of a version another feed reviewed and
/// serves. So an approval in a feed that reviews what it serves
/// (`requires_approval`, or `allow_overwrite = "pending-only"`) holds the
/// files whatever the requesting feed's own `allow_overwrite`, and only the
/// admin key of that feed sets it aside: one feed's admin key is no say over
/// another's approval. A version approved in two such feeds with different
/// admin keys takes both: one as the Basic password, the other in an
/// `X-YANuget-Admin-Key` header (see [`crate::auth::offered_admin_keys`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct ApprovalGuard {
    /// Every approval counts, not only those of `reviewing` feeds: the
    /// requesting feed is under `pending-only`, which keeps a version
    /// approved anywhere as it is.
    any: bool,
    /// The configured feeds whose approval is a review.
    reviewing: Vec<String>,
    /// The feeds whose admin key the request presents.
    admin_of: Vec<String>,
    /// The feed the request came in on.
    feed: String,
    /// How many of the admin keys the request offered are no feed's (nor
    /// any other key of this feed's): a refusal then counts each as a
    /// failed guess (see [`Self::refusal`]).
    guesses: u32,
    /// The request offered more admin keys than it could need (see
    /// [`ADMIN_KEYS_PER_REQUEST`]); none of them was compared, and
    /// [`check_not_approved`] refuses it.
    too_many: bool,
}

/// The most admin keys a request may offer at the file endpoints, unless
/// more feeds review what they serve: then one for each of them and one for
/// this feed. Each wrong key counts as a failed guess, but without a bound
/// one request near the end of the budget would still compare as many
/// candidates as hyper lets headers through, some 95 over HTTP/1 and 270
/// over HTTP/2 (`SEC-55`).
const ADMIN_KEYS_PER_REQUEST: usize = 8;

impl ApprovalGuard {
    /// The guard for a request on `state`'s feed, with its credentials.
    pub(crate) fn for_request(state: &AppState, headers: &HeaderMap) -> Self {
        let own = &state.feed;
        let reviews = |requires_approval: bool, overwrite: OverwriteMode| {
            requires_approval || overwrite == OverwriteMode::PendingOnly
        };
        let mut reviewing: Vec<String> = state
            .feeds
            .iter()
            .filter(|m| m.name != own.name && reviews(m.requires_approval, m.allow_overwrite))
            .map(|m| m.name.clone())
            .collect();
        if reviews(own.requires_approval, own.allow_overwrite) {
            reviewing.push(own.name.clone());
        }
        let mut offered = crate::auth::offered_admin_keys(headers);
        // One key for each feed whose approval may hold the files, and this
        // feed's: more is no legitimate request, so nothing is compared.
        let too_many = offered.len() > ADMIN_KEYS_PER_REQUEST.max(reviewing.len() + 1);
        if too_many {
            offered.clear();
        }
        let opens = |admin: &crate::auth::AdminAuth| offered.iter().any(|k| admin.is_key(k));
        let mut admin_of: Vec<String> = state
            .feeds
            .iter()
            .filter(|m| m.name != own.name && opens(&m.admin))
            .map(|m| m.name.clone())
            .collect();
        if opens(&own.admin) {
            admin_of.push(own.name.clone());
        }
        // A client may send this feed's read key (or its push key) as Basic
        // credentials out of habit; that is no guess at an admin key.
        let known = |k: &str| {
            own.admin.is_key(k)
                || state.feeds.iter().any(|m| m.admin.is_key(k))
                || own.auth.is_key(k)
                || own.read_auth.is_key(k)
                || own.preview_auth.is_key(k)
        };
        Self {
            any: own.allow_overwrite == OverwriteMode::PendingOnly,
            reviewing,
            admin_of,
            feed: own.name.clone(),
            guesses: offered
                .iter()
                .filter(|k| !known(k))
                .count()
                .try_into()
                .unwrap_or(u32::MAX),
            too_many,
        }
    }

    /// The answer to a request this guard's approvals refused with `error`:
    /// when it offered admin keys that are none, marked as that many failed
    /// authentications ([`crate::ratelimit::FailedAuth`]), so that guessing
    /// an admin key here is held to `rate_limit.max_failed_auth` like
    /// guessing it at `/admin`, one key per failure however many headers
    /// carry them. Any other error is passed on as it is.
    pub(crate) fn refusal(&self, error: Error) -> Result<Response> {
        match error {
            Error::Forbidden(_) if self.guesses > 0 => {
                let mut response = error.into_response();
                response
                    .extensions_mut()
                    .insert(crate::ratelimit::FailedAuth(self.guesses));
                Ok(response)
            }
            error => Err(error),
        }
    }

    /// The guard of a caller without credentials, such as the inbox: an
    /// approval in one of the `reviewing` feeds holds the files, and with
    /// `keep_approved` (the target feed is under `pending-only`) an approval
    /// anywhere does. Nothing sets one aside.
    pub(crate) fn without_credentials(keep_approved: bool, reviewing: &[String]) -> Self {
        Self {
            any: keep_approved,
            reviewing: reviewing.to_vec(),
            ..Self::default()
        }
    }

    /// Whether an approval in `feed` holds the files.
    fn holds(&self, feed: &str) -> bool {
        self.any || self.reviewing.iter().any(|f| f == feed)
    }

    /// Whether the request may set aside an approval in `feed`: with that
    /// feed's admin key, or, for a feed that does not review (counted only
    /// under this feed's `pending-only`), this feed's.
    fn may_override(&self, feed: &str) -> bool {
        let admin = |f: &str| self.admin_of.iter().any(|a| a == f);
        admin(feed) || (!self.reviewing.iter().any(|f| f == feed) && admin(&self.feed))
    }
}

/// Refuse to change the files of a version an approval holds (see
/// [`ApprovalGuard`]), unless the request sets each such approval aside.
/// The approvals it set aside, which the caller logs once the change is made.
async fn check_not_approved(
    db: &dyn crate::database::PackageDatabase,
    id: &str,
    v: &NuGetVersion,
    guard: &ApprovalGuard,
) -> Result<Vec<String>> {
    if guard.too_many {
        return Err(Error::BadRequest(format!(
            "too many admin keys: the Basic password and the {} headers offer more \
             than one for each feed whose approval could hold these files",
            crate::auth::ADMIN_KEY_HEADER
        )));
    }
    let approved: Vec<String> = db
        .approved_in(id, v)
        .await?
        .into_iter()
        .filter(|f| guard.holds(f))
        .collect();
    if approved.is_empty() {
        return Ok(approved);
    }
    let missing: Vec<&str> = approved
        .iter()
        .map(String::as_str)
        .filter(|f| !guard.may_override(f))
        .collect();
    if missing.is_empty() {
        return Ok(approved);
    }
    // Which feeds still lack their key would tell a guesser which of the
    // keys offered beside a wrong one was right.
    if guard.guesses > 0 {
        return Err(Error::Forbidden(format!(
            "{id} {} is approved in {}, and an approved version keeps its files as they \
             were approved; changing them takes the admin key of each, and a key \
             offered is none",
            v.normalized(),
            approved.join(", "),
        )));
    }
    Err(Error::Forbidden(format!(
        "{id} {} is approved in {}, and an approved version keeps its files as they \
         were approved; changing them takes the admin key of {}",
        v.normalized(),
        approved.join(", "),
        missing.join(", ")
    )))
}

/// Log a change to the files of an approved version made with admin
/// credentials, naming where it is approved: what the approval reviewed is
/// no longer what is served.
fn log_override(feed: &str, id: &str, v: &NuGetVersion, name: &str, approved: &[String]) {
    if !approved.is_empty() {
        tracing::warn!(%feed, %id, version = %v.normalized(), %name,
            approved_in = %approved.join(", "),
            "changed a file of an approved version with admin credentials");
    }
}

/// How an attach went.
pub(crate) enum Attached {
    /// A new file.
    New(PackageFile),
    /// The version already had exactly this file; nothing changed.
    Same(PackageFile),
}

/// An uploaded file, complete and hashed, waiting in a server temp file.
pub(crate) struct Finished {
    pub temp: TempPath,
    pub sha256: String,
    pub size: u64,
}

/// Attach a finished file to a version under `name`, storing its bytes as a
/// blob.
///
/// Under the version lock, like a push or a purge, so the version cannot be
/// deleted between the check that it exists and the row that references it.
/// A file of the same name with the same content is a no-op; with different
/// content it is refused: a file's URL is cached as immutable, so it must not
/// start serving different bytes.
///
/// In a task of its own, so a client that disconnects — which cancels its
/// request — cannot stop an attach half-way, with a blob stored and no row
/// for it.
pub(crate) async fn attach(
    state: &AppState,
    id: &str,
    v: &NuGetVersion,
    name: &str,
    file: Finished,
    guard: ApprovalGuard,
) -> Result<Attached> {
    let state = state.clone();
    let (id, v, name) = (id.to_string(), v.clone(), name.to_string());
    detached(async move {
        let target = Target {
            storage: state.storage.as_ref(),
            db: state.db.as_ref(),
            feed: state.feed(),
            keep_approved: false,
            reviewing: &[],
        };
        let Finished { temp, sha256, size } = file;
        attach_guarded(
            &target,
            &guard,
            &id,
            &v,
            &name,
            temp.path().to_path_buf(),
            &sha256,
            size,
        )
        .await
    })
    .await
}

/// Where a file is attached: a feed, and the store behind it.
pub(crate) struct Target<'a> {
    pub storage: &'a dyn crate::storage::PackageStorage,
    pub db: &'a dyn crate::database::PackageDatabase,
    pub feed: &'a str,
    /// For a caller without credentials ([`attach_to`]): leave the files of
    /// a version approved anywhere alone (see
    /// [`ApprovalGuard::without_credentials`]). [`attach_guarded`] takes the
    /// request's guard instead and does not read it.
    pub keep_approved: bool,
    /// For [`attach_to`] as well: the feeds that review what they serve,
    /// whose approval holds the files whatever the target feed's settings.
    pub reviewing: &'a [String],
}

/// [`attach`] without the web layer, for the inbox importer. `temp` is
/// consumed either way: moved into the blob store, or removed.
pub(crate) async fn attach_to(
    target: &Target<'_>,
    id: &str,
    v: &NuGetVersion,
    name: &str,
    temp: PathBuf,
    sha256: &str,
    size: u64,
) -> Result<Attached> {
    let guard = ApprovalGuard::without_credentials(target.keep_approved, target.reviewing);
    attach_guarded(target, &guard, id, v, name, temp, sha256, size).await
}

/// [`attach_to`], held to a request's [`ApprovalGuard`].
#[allow(clippy::too_many_arguments)]
pub(crate) async fn attach_guarded(
    target: &Target<'_>,
    guard: &ApprovalGuard,
    id: &str,
    v: &NuGetVersion,
    name: &str,
    temp: PathBuf,
    sha256: &str,
    size: u64,
) -> Result<Attached> {
    let result = attach_locked(target, guard, id, v, name, &temp, sha256, size).await;
    if !matches!(result, Ok(Attached::New(_))) {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn attach_locked(
    target: &Target<'_>,
    approval: &ApprovalGuard,
    id: &str,
    v: &NuGetVersion,
    name: &str,
    temp: &std::path::Path,
    sha256: &str,
    size: u64,
) -> Result<Attached> {
    let Target {
        storage, db, feed, ..
    } = *target;
    // Under the lock an approval takes too, so the two cannot cross.
    let _guard = crate::locks::lock_version(id, &v.normalized()).await;
    if !db.exists(feed, id, v).await? || !db.package_data_exists(id, v).await? {
        return Err(Error::PackageNotFound);
    }
    if let Some(existing) = db.get_file(id, v, name).await? {
        return if existing.sha256 == sha256 {
            Ok(Attached::Same(existing))
        } else {
            Err(Error::Conflict(format!(
                "{id} {} already has a different file named {name}; delete it first",
                v.normalized()
            )))
        };
    }
    let overridden = check_not_approved(db, id, v, approval).await?;
    // The blob may be shared with other versions, whose locks are not ours:
    // from finding it stored to the row that references it, no detach or
    // purge elsewhere may count it unused and delete it.
    let _blob = crate::locks::lock_blob(sha256).await;
    storage.store_blob(sha256, temp.to_path_buf()).await?;
    let file = PackageFile {
        lower_id: id.to_lowercase(),
        normalized_version: v.normalized(),
        name: name.to_string(),
        sha256: sha256.to_string(),
        size,
        uploaded: Timestamp::now(),
        downloads: 0,
    };
    if let Err(e) = db.add_file(&file).await {
        // Nothing references the blob if this was its first use.
        if db.blob_references(sha256).await.unwrap_or(1) == 0 {
            let _ = storage.delete_blob(sha256).await;
        }
        return Err(match e {
            Error::PackageAlreadyExists => {
                Error::Conflict(format!("{name} was attached by another upload just now"))
            }
            e => e,
        });
    }
    tracing::info!(%feed, %id, version = %v.normalized(), %name, size, %sha256, "attached file");
    log_override(feed, id, v, name, &overridden);
    Ok(Attached::New(file))
}

/// Detach a file from a version, deleting its blob when nothing else uses it.
/// Not from a version an approval holds, unless `guard` sets it aside.
/// Returns the file's name as it was uploaded.
///
/// In a task of its own, like [`attach`]: a client that disconnects must not
/// stop it between the row and the blob. A blob left behind all the same (a
/// failed delete, a crash) goes with the next
/// [`sweep_unreferenced_blobs`](crate::retention::sweep_unreferenced_blobs).
pub(crate) async fn detach(
    state: &AppState,
    id: &str,
    v: &NuGetVersion,
    name: &str,
    guard: ApprovalGuard,
) -> Result<String> {
    let state = state.clone();
    let (id, v, name) = (id.to_string(), v.clone(), name.to_string());
    detached(async move {
        let _guard = crate::locks::lock_version(&id, &v.normalized()).await;
        version_in_feed(&state, &id, &v).await?;
        let overridden = check_not_approved(state.db.as_ref(), &id, &v, &guard).await?;
        let file = state
            .db
            .delete_file(&id, &v, &name)
            .await?
            .ok_or(Error::PackageNotFound)?;
        tracing::info!(feed = %state.feed(), %id, version = %v.normalized(), %name, "detached file");
        log_override(state.feed(), &id, &v, &name, &overridden);
        // Counted and deleted as one step against attaches to other versions.
        // The file is detached either way; a blob that stays is swept.
        let _blob = crate::locks::lock_blob(&file.sha256).await;
        let unused = matches!(state.db.blob_references(&file.sha256).await, Ok(0));
        if unused {
            if let Err(e) = state.storage.delete_blob(&file.sha256).await {
                tracing::warn!(sha256 = %file.sha256, error = %e, "could not delete the blob of a detached file");
            }
        }
        Ok(file.name)
    })
    .await
}

/// The JSON a successful upload answers with.
fn attached_json(state: &AppState, headers: &HeaderMap, file: &PackageFile) -> serde_json::Value {
    let urls = state.url_builder(headers);
    serde_json::json!({
        "name": file.name,
        "size": file.size,
        "sha256": file.sha256,
        "url": urls.file_download(&file.lower_id, &file.normalized_version, &file.name),
    })
}

/// A `sha256` value from a client: 64 hex digits, any case.
fn parse_sha256(raw: &str) -> Result<String> {
    let hex = raw.trim().to_ascii_lowercase();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(hex)
    } else {
        Err(Error::BadRequest(format!(
            "not a SHA-256 in hex: {:?}",
            raw.chars().take(80).collect::<String>()
        )))
    }
}

/// Refuse a declared size over the file limit before reading a byte of it.
fn check_size(state: &AppState, declared: Option<u64>) -> Result<()> {
    if let (Some(size), Some(limit)) = (declared, state.config.max_file_size_bytes()) {
        if size > limit {
            return Err(Error::PayloadTooLarge(format!(
                "{size} bytes is over the {limit}-byte limit for files"
            )));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Upload in one request
// ---------------------------------------------------------------------------

pub(super) async fn put(
    State(state): State<AppState>,
    Path((id, version, name)): Path<(String, String, String)>,
    request: Request,
) -> Result<Response> {
    check_id(&id)?;
    let headers = request.headers().clone();
    authorize_upload(&state, &headers)?;
    let v = parse_version(&version)?;
    crate::validation::validate_file_name(&name, &state.feed.allowed_extensions)?;
    version_in_feed(&state, &id, &v).await?;
    // Before the body, not to take gigabytes in vain; again when attaching.
    let guard = ApprovalGuard::for_request(&state, &headers);
    if let Err(e) = check_not_approved(state.db.as_ref(), &id, &v, &guard).await {
        return guard.refusal(e);
    }
    let expected = headers
        .get("x-checksum-sha256")
        .and_then(|h| h.to_str().ok())
        .map(parse_sha256)
        .transpose()?;
    let declared = content_length(&headers);
    check_size(&state, declared)?;
    let reservation = state.reserve_disk_space(declared).await?;

    let (temp, mut file) = state.create_temp().await?;
    let stream = Box::pin(
        request
            .into_body()
            .into_data_stream()
            .map(|r| r.map_err(to_io_err)),
    );
    let streamed = streaming::stream_to_writer_sha256(
        stream,
        &mut state.reserve_guard(&mut file, &reservation),
        state.config.max_file_size_bytes(),
        state.config.upload_idle_timeout(),
    )
    .await;
    drop(reservation);
    // `temp` removes the file on every way out that does not attach it.
    let (size, sha256) = streamed.map_err(map_upload_err)?;
    file.sync_all().await?;
    drop(file);
    if expected.as_deref().is_some_and(|want| want != sha256) {
        return Err(Error::BadRequest(format!(
            "checksum mismatch: the body's SHA-256 is {sha256}"
        )));
    }
    let finished = Finished { temp, sha256, size };
    let (status, file) = match attach(&state, &id, &v, &name, finished, guard.clone()).await {
        Ok(Attached::New(f)) => (StatusCode::CREATED, f),
        Ok(Attached::Same(f)) => (StatusCode::OK, f),
        Err(e) => return guard.refusal(e),
    };
    Ok((status, Json(attached_json(&state, &headers, &file))).into_response())
}

pub(super) async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, version, name)): Path<(String, String, String)>,
) -> Result<Response> {
    check_id(&id)?;
    authorize_upload(&state, &headers)?;
    let v = parse_version(&version)?;
    let guard = ApprovalGuard::for_request(&state, &headers);
    match detach(&state, &id, &v, &name, guard.clone()).await {
        Ok(_) => Ok(StatusCode::NO_CONTENT.into_response()),
        Err(e) => guard.refusal(e),
    }
}

// ---------------------------------------------------------------------------
// Resumable upload: tus 1.0.0
// ---------------------------------------------------------------------------

/// The hashing state of an upload being written, kept between its requests:
/// the SHA-256 of the first `received` bytes.
struct Hashing {
    received: u64,
    hasher: Sha256,
}

/// One lock per upload in progress. Holding it is writing to the upload, so
/// two requests never append to one file at once. The state inside is the
/// running hash; it is lost on restart, and rebuilt from the partial file by
/// the first request after it.
type Slot = Arc<tokio::sync::Mutex<Option<Hashing>>>;
static SLOTS: LazyLock<std::sync::Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);

fn slot(upload: &str) -> Slot {
    SLOTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(upload.to_string())
        .or_default()
        .clone()
}

fn forget_slot(upload: &str) {
    SLOTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(upload);
}

/// The slot of an upload whose last byte has arrived, held until its file is
/// attached: a request still coming in for it meanwhile is turned away as a
/// concurrent writer, and one after finds no upload. The slot is forgotten
/// before the lock is released, so nobody is left holding a stale one.
struct Finishing {
    upload: String,
    _writing: tokio::sync::OwnedMutexGuard<Option<Hashing>>,
}

impl Drop for Finishing {
    fn drop(&mut self) {
        forget_slot(&self.upload);
    }
}

/// Where an upload's bytes collect until it is finished. `.part`, not `.tmp`:
/// the startup sweep of abandoned temp files must leave these alone.
fn part_path(state: &AppState, upload: &str) -> PathBuf {
    state.temp_dir.join(format!("{upload}.part"))
}

/// A tus response: every one carries the protocol version.
fn tus_response(status: StatusCode) -> axum::http::response::Builder {
    Response::builder()
        .status(status)
        .header("tus-resumable", TUS_VERSION)
        .header(header::CACHE_CONTROL, "no-store")
}

fn built(b: axum::http::response::Builder) -> Result<Response> {
    b.body(axum::body::Body::empty())
        .map_err(|e| Error::Other(anyhow::anyhow!("failed to build response: {e}")))
}

/// Requests other than `OPTIONS` must say they speak tus 1.0.0: the answer
/// to one that does not, or `None` to go on.
fn wrong_tus_version(headers: &HeaderMap) -> Option<Response> {
    match headers.get("tus-resumable").and_then(|v| v.to_str().ok()) {
        Some(TUS_VERSION) => None,
        _ => Some(
            tus_response(StatusCode::PRECONDITION_FAILED)
                .header("tus-version", TUS_VERSION)
                .body(axum::body::Body::from("this server speaks tus 1.0.0"))
                .unwrap_or_default(),
        ),
    }
}

fn header_u64(headers: &HeaderMap, name: &str) -> Result<u64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
        .ok_or_else(|| Error::BadRequest(format!("missing or invalid {name} header")))
}

/// `Upload-Metadata`: comma-separated `key base64value` pairs.
fn parse_metadata(raw: &str) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for pair in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once(' ').unwrap_or((pair, ""));
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(value.trim())
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| {
                Error::BadRequest(format!("Upload-Metadata {key:?} is not base64 UTF-8"))
            })?;
        out.insert(key.to_string(), decoded);
    }
    Ok(out)
}

fn http_date(when: jiff::Timestamp) -> String {
    when.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// `OPTIONS …/uploads`: what this server supports.
pub(super) async fn tus_options(State(state): State<AppState>) -> Result<Response> {
    let mut b = tus_response(StatusCode::NO_CONTENT)
        .header("tus-version", TUS_VERSION)
        .header("tus-extension", TUS_EXTENSIONS);
    if let Some(max) = state.config.max_file_size_bytes() {
        b = b.header("tus-max-size", max);
    }
    built(b)
}

/// `POST …/uploads`: start an upload. `Upload-Length` is the file's size;
/// `Upload-Metadata` names the `id`, `version` and `filename`, and may give
/// the `sha256` the finished file must have.
pub(super) async fn tus_create(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response> {
    if let Some(r) = wrong_tus_version(&headers) {
        return Ok(r);
    }
    authorize_upload(&state, &headers)?;
    let length = header_u64(&headers, "upload-length")?;
    let meta = parse_metadata(
        headers
            .get("upload-metadata")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
    )?;
    let field = |k: &str| {
        meta.get(k)
            .map(String::as_str)
            .ok_or_else(|| Error::BadRequest(format!("Upload-Metadata needs {k:?}")))
    };
    let id = field("id")?;
    check_id(id)?;
    let v = parse_version(field("version")?)?;
    let name = field("filename")?;
    crate::validation::validate_file_name(name, &state.feed.allowed_extensions)?;
    let expected = meta.get("sha256").map(|s| parse_sha256(s)).transpose()?;
    version_in_feed(&state, id, &v).await?;
    let guard = ApprovalGuard::for_request(&state, &headers);
    if let Err(e) = check_not_approved(state.db.as_ref(), id, &v, &guard).await {
        return guard.refusal(e);
    }
    if state.db.get_file(id, &v, name).await?.is_some() {
        return Err(Error::Conflict(format!(
            "{id} {} already has a file named {name}",
            v.normalized()
        )));
    }
    check_size(&state, Some(length))?;

    // One creation at a time, so concurrent ones cannot all pass the count
    // before any of their rows exist.
    static CREATING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _creating = CREATING.lock().await;
    let limit = state.config.files.max_open_uploads;
    if limit > 0
        && state
            .db
            .open_uploads(state.feed(), Timestamp::now())
            .await?
            >= limit
    {
        return Err(Error::TooManyUploads(format!(
            "this feed already has {limit} unfinished resumable uploads (max_open_uploads); \
             finish or delete one, or wait for one to expire"
        )));
    }
    // Held until the row exists, which promises the space from then on. It
    // counts towards the feed's share from the start: a request of the same
    // feed that checks the share before the row exists sees it there.
    let _reservation = state.reserve_resumable(length).await?;

    let upload = uuid::Uuid::new_v4().simple().to_string();
    tokio::fs::File::create(part_path(&state, &upload)).await?;
    let expires = Timestamp::now()
        + jiff::SignedDuration::from_hours(
            state.config.files.upload_expiry_hours.min(24 * 365) as i64
        );
    state
        .db
        .create_upload(&UploadSession {
            id: upload.clone(),
            feed: state.feed().to_string(),
            lower_id: id.to_lowercase(),
            normalized_version: v.normalized(),
            name: name.to_string(),
            length,
            received: 0,
            expected_sha256: expected,
            expires,
            held_since: Some(Timestamp::now()),
        })
        .await?;
    let location = state.url_builder(&headers).upload(&upload);
    built(
        tus_response(StatusCode::CREATED)
            .header(header::LOCATION, location)
            .header("upload-expires", http_date(expires)),
    )
}

/// How far back an upload's hold on its space reaches: one that has held
/// since before this holds nothing any more.
pub(super) fn hold_cutoff() -> jiff::Timestamp {
    Timestamp::now()
        - jiff::SignedDuration::try_from(crate::space::RESUMABLE_HOLD).unwrap_or_default()
}

/// The hold an upload of `length` bytes has after a request that brought
/// `written` of them ended at `now`, when it held since `held_since` before.
///
/// A hold is bought with bytes, not with requests. The upload's pace is the
/// part of `length` due in each hold period for it to arrive within `expiry`
/// (`upload_expiry_hours`), and each request moves the start of the hold on
/// by as much of [`RESUMABLE_HOLD`] as its bytes are of that pace. An upload
/// that keeps that pace holds its space throughout, and one that is faster
/// holds it from `now`. One that trickles — a byte an hour — lets the hold
/// run out as if it had sent nothing, and is admitted afresh by its next
/// request: it cannot keep space promised for days with a few bytes. A hold
/// that has run out starts again from nothing.
///
/// [`RESUMABLE_HOLD`]: crate::space::RESUMABLE_HOLD
fn renewed_hold(
    held_since: Option<jiff::Timestamp>,
    written: u64,
    length: u64,
    expiry: std::time::Duration,
    now: jiff::Timestamp,
) -> Option<jiff::Timestamp> {
    if written == 0 {
        return held_since;
    }
    let hold = crate::space::RESUMABLE_HOLD;
    let periods = (expiry.as_secs() / hold.as_secs().max(1)).max(1);
    let pace = length.div_ceil(periods).max(1);
    let hold_ms = hold.as_millis();
    let bought = (u128::from(written) * hold_ms / u128::from(pace)).min(hold_ms) as i64;
    let lapsed = now - jiff::SignedDuration::from_millis(hold_ms as i64);
    let from = held_since.filter(|t| *t >= lapsed).unwrap_or(lapsed);
    Some((from + jiff::SignedDuration::from_millis(bought)).min(now))
}

/// The upload `upload` of this feed, still current.
async fn session(state: &AppState, upload: &str) -> Result<UploadSession> {
    match state.db.get_upload(upload).await? {
        Some(s) if s.feed == state.feed() && s.expires > Timestamp::now() => Ok(s),
        _ => Err(Error::PackageNotFound),
    }
}

/// Bring `hashing` to the SHA-256 of the first `received` bytes of the
/// partial file — after a restart, by reading them once.
async fn resume_hash(
    hashing: &mut Option<Hashing>,
    part: &std::path::Path,
    received: u64,
) -> Result<()> {
    if hashing.as_ref().is_some_and(|h| h.received == received) {
        return Ok(());
    }
    let mut hasher = Sha256::new();
    let mut file = tokio::fs::File::open(part).await?;
    let mut left = received;
    let mut buf = vec![0u8; 256 * 1024];
    while left > 0 {
        let want = buf.len().min(left as usize);
        let n = file.read(&mut buf[..want]).await?;
        if n == 0 {
            return Err(Error::Other(anyhow::anyhow!(
                "partial upload is shorter than recorded"
            )));
        }
        hasher.update(&buf[..n]);
        left -= n as u64;
    }
    *hashing = Some(Hashing { received, hasher });
    Ok(())
}

/// `HEAD …/uploads/{id}`: how much has arrived.
pub(super) async fn tus_head(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload): Path<String>,
) -> Result<Response> {
    if let Some(r) = wrong_tus_version(&headers) {
        return Ok(r);
    }
    authorize_upload(&state, &headers)?;
    let s = session(&state, &upload).await?;
    built(
        tus_response(StatusCode::OK)
            .header("upload-offset", s.received)
            .header("upload-length", s.length)
            .header("upload-expires", http_date(s.expires)),
    )
}

/// `PATCH …/uploads/{id}`: append bytes at `Upload-Offset`, which must be
/// exactly what has arrived so far. The request that brings the last byte
/// verifies the whole file and attaches it.
pub(super) async fn tus_patch(
    State(state): State<AppState>,
    Path(upload): Path<String>,
    request: Request,
) -> Result<Response> {
    let headers = request.headers().clone();
    if let Some(r) = wrong_tus_version(&headers) {
        return Ok(r);
    }
    authorize_upload(&state, &headers)?;
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !content_type.starts_with("application/offset+octet-stream") {
        return Ok(tus_response(StatusCode::UNSUPPORTED_MEDIA_TYPE)
            .body(axum::body::Body::from(
                "PATCH bodies are application/offset+octet-stream",
            ))
            .unwrap_or_default());
    }
    let offset = header_u64(&headers, "upload-offset")?;
    // Turn away an unknown upload before it gets a slot.
    session(&state, &upload).await?;

    // One writer at a time; a second request is turned away, not queued. The
    // upload's state is read again under the lock: read before it, it may
    // describe an upload another request has since finished and attached.
    let Ok(mut hashing) = slot(&upload).try_lock_owned() else {
        return Err(Error::Conflict(
            "another request is writing this upload".into(),
        ));
    };
    let s = match session(&state, &upload).await {
        Ok(s) => s,
        Err(e) => {
            forget_slot(&upload);
            return Err(e);
        }
    };
    if offset != s.received {
        return built(tus_response(StatusCode::CONFLICT).header("upload-offset", s.received));
    }
    // Checked at creation for the whole upload, but a resumed one may come
    // back hours later to a fuller disk, and one idle for longer than
    // `RESUMABLE_HOLD` holds nothing any more. So the request reserves what
    // is still to come itself, like a new upload, and the row stops promising
    // it until the request ends: promised here first, then given up there,
    // then checked, so it is never counted twice in a check, nor missed.
    // While the request runs the bytes count towards the feed's share too.
    let rest = s.length - s.received;
    let reservation = state
        .space
        .reserve(rest)
        .counted_in(&state.feed.resumable.promised);
    state.db.set_upload_held(&upload, None).await?;
    // An upload that still holds its space was admitted to the feed's share
    // with it. One that let its hold lapse comes back like a new one.
    let lapsed = s.held_since.is_none_or(|since| since < hold_cutoff());
    let admitted = async {
        let share = if lapsed { state.share().await? } else { None };
        state.space.check_with(rest, share).await
    };
    if let Err(e) = admitted.await {
        // Refused: the upload keeps whatever hold it had.
        let _ = state.db.set_upload_held(&upload, s.held_since).await;
        return Err(e);
    }
    let part = part_path(&state, &upload);
    resume_hash(&mut hashing, &part, s.received).await?;
    // Out of the slot while bytes go in: if this request is cancelled
    // half-way, the slot is left empty and the next request rebuilds the hash
    // from the file, instead of trusting a hasher that has seen bytes nobody
    // recorded.
    let mut h = hashing.take().expect("resume_hash sets the state");

    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .open(&part)
        .await?;
    // Anything past the recorded length is a write that never got counted.
    file.set_len(s.received).await?;
    file.seek(std::io::SeekFrom::Start(s.received)).await?;
    let mut body = Box::pin(
        request
            .into_body()
            .into_data_stream()
            .map(|r| r.map_err(to_io_err)),
    );
    let (written, streamed) = streaming::append_hashed(
        &mut body,
        &mut state.reserve_guard(&mut file, &reservation),
        &mut h.hasher,
        s.length - s.received,
        state.config.upload_idle_timeout(),
    )
    .await;
    // What arrived counts even when the connection then dropped: that is the
    // point of a resumable upload.
    let received = s.received + written;
    h.received = received;
    let _ = file.flush().await;
    // Should the row then not be updated, the two disagree and the next
    // request rebuilds the hash from the file.
    *hashing = Some(h);
    // The row holds what is left again (and so this request's reservation
    // can go): counted twice for a moment rather than not at all. For how
    // long depends on what the request brought (see `renewed_hold`): one
    // that brought nothing leaves the hold as old as it found it, and one
    // that brought a few bytes renews it by little more. Otherwise a `PATCH`
    // an hour would keep space promised to an upload that never arrives, for
    // as long as the upload may stay open. Should the update fail, the upload
    // holds nothing until its next request, which is admitted afresh.
    let expiry =
        std::time::Duration::from_secs(state.config.files.upload_expiry_hours.min(24 * 365) * 3600);
    let held_since = renewed_hold(s.held_since, written, s.length, expiry, Timestamp::now());
    let recorded = state
        .db
        .set_upload_received(&upload, received, held_since)
        .await;
    drop(reservation);
    recorded?;
    if let Err(e) = streamed {
        return Err(map_upload_err(e));
    }

    if received == s.length {
        file.sync_all().await?;
        drop(file);
        let h = hashing.take().expect("put back above");
        // The slot stays taken until the file is attached, then goes; and the
        // rest runs to its end whatever the client does meanwhile.
        let finishing = Finishing {
            upload: upload.clone(),
            _writing: hashing,
        };
        let (task_state, task_session) = (state.clone(), s.clone());
        let guard = ApprovalGuard::for_request(&state, &headers);
        let finished = detached(finish(
            task_state,
            task_session,
            part,
            h.hasher,
            finishing,
            guard.clone(),
        ))
        .await;
        if let Err(e) = finished {
            return guard.refusal(e);
        }
    }
    built(
        tus_response(StatusCode::NO_CONTENT)
            .header("upload-offset", received)
            .header("upload-expires", http_date(s.expires)),
    )
}

/// Verify and attach an upload whose last byte has arrived, still holding its
/// slot through `finishing`.
async fn finish(
    state: AppState,
    s: UploadSession,
    part: PathBuf,
    hasher: Sha256,
    finishing: Finishing,
    guard: ApprovalGuard,
) -> Result<()> {
    let sha256 = hex::encode(hasher.finalize());
    // The bytes leave the upload's name for one of their own before anything
    // else, so no request that opens the upload again can write into what is
    // being verified and stored. `.tmp`: a crash from here on leaves
    // something the startup sweep removes.
    let finished = TempPath::new(
        state
            .temp_dir
            .join(format!("tus-{}.tmp", uuid::Uuid::new_v4().simple())),
    );
    tokio::fs::rename(&part, finished.path()).await?;
    state.db.delete_upload(&s.id).await?;
    if s.expected_sha256
        .as_deref()
        .is_some_and(|want| want != sha256)
    {
        return Err(Error::BadRequest(format!(
            "checksum mismatch: the upload's SHA-256 is {sha256}; it was discarded"
        )));
    }
    let v = parse_stored_version(&s.normalized_version)?;
    let target = Target {
        storage: state.storage.as_ref(),
        db: state.db.as_ref(),
        feed: state.feed(),
        keep_approved: false,
        reviewing: &[],
    };
    let path = finished.path().to_path_buf();
    attach_guarded(
        &target,
        &guard,
        &s.lower_id,
        &v,
        &s.name,
        path,
        &sha256,
        s.length,
    )
    .await?;
    drop(finishing);
    Ok(())
}

/// `DELETE …/uploads/{id}`: abandon an upload.
pub(super) async fn tus_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(upload): Path<String>,
) -> Result<Response> {
    if let Some(r) = wrong_tus_version(&headers) {
        return Ok(r);
    }
    authorize_upload(&state, &headers)?;
    session(&state, &upload).await?;
    let slot = slot(&upload);
    let Ok(_writing) = slot.try_lock() else {
        return Err(Error::Conflict("the upload is being written".into()));
    };
    // Again under the lock: it may have finished in between.
    if let Err(e) = session(&state, &upload).await {
        forget_slot(&upload);
        return Err(e);
    }
    let _ = tokio::fs::remove_file(part_path(&state, &upload)).await;
    state.db.delete_upload(&upload).await?;
    forget_slot(&upload);
    built(tus_response(StatusCode::NO_CONTENT))
}

/// Drop uploads whose expiry has passed, with their partial files. Returns how
/// many went.
pub async fn sweep_expired_uploads(
    db: &dyn crate::database::PackageDatabase,
    temp_dir: &std::path::Path,
) -> usize {
    let expired = match db.expired_uploads(Timestamp::now()).await {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!(error = %e, "could not list expired uploads");
            return 0;
        }
    };
    let mut removed = 0;
    for upload in expired {
        // Skip one being written right now; the next sweep gets it.
        let slot = slot(&upload.id);
        let Ok(_writing) = slot.try_lock() else {
            continue;
        };
        let _ = tokio::fs::remove_file(temp_dir.join(format!("{}.part", upload.id))).await;
        if db.delete_upload(&upload.id).await.is_ok() {
            removed += 1;
        }
        forget_slot(&upload.id);
    }
    if removed > 0 {
        tracing::info!(removed, "dropped expired resumable uploads");
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_metadata_is_base64_pairs() {
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
        let raw = format!(
            "id {},version {}, filename {},empty",
            b64("Contoso.Images"),
            b64("1.2.0"),
            b64("base.wim")
        );
        let meta = parse_metadata(&raw).unwrap();
        assert_eq!(meta["id"], "Contoso.Images");
        assert_eq!(meta["version"], "1.2.0");
        assert_eq!(meta["filename"], "base.wim");
        assert_eq!(meta["empty"], "");
        assert!(parse_metadata("id !!notbase64!!").is_err());
    }

    #[test]
    fn a_hold_is_bought_with_bytes_at_the_uploads_pace() {
        let now = Timestamp::now();
        let hour = jiff::SignedDuration::from_hours(1);
        let expiry = std::time::Duration::from_secs(72 * 3600);
        // 72 hold periods: 1000 bytes an hour arrive in time.
        let length = 72_000;
        let renew = |since, written| renewed_hold(since, written, length, expiry, now);

        // Nothing brought, nothing renewed.
        let half_an_hour_ago = now - hour / 2;
        assert_eq!(renew(Some(half_an_hour_ago), 0), Some(half_an_hour_ago));
        assert_eq!(renew(None, 0), None);
        // An hour's pace renews it in full, and more never runs ahead of now.
        assert_eq!(renew(Some(half_an_hour_ago), 1000), Some(now));
        assert_eq!(renew(Some(half_an_hour_ago), 10_000), Some(now));
        // Half of it buys half an hour on top of what was left.
        assert_eq!(renew(Some(now - hour * 3 / 4), 500), Some(now - hour / 4));
        // A byte buys a few seconds: a byte an hour lets the hold run out.
        let trickled = renew(Some(now - hour + jiff::SignedDuration::from_mins(1)), 1).unwrap();
        assert!(
            trickled < now - hour + jiff::SignedDuration::from_mins(2),
            "{trickled}"
        );
        // A hold that ran out starts again from nothing, not from where it was.
        let lapsed = renew(Some(now - hour * 5), 1).unwrap();
        assert!(lapsed < hold_cutoff_at(now) + jiff::SignedDuration::from_secs(5));
        assert!(lapsed >= hold_cutoff_at(now));
        // An upload too small to split still renews in full.
        assert_eq!(renewed_hold(None, 1, 1, expiry, now), Some(now));
        assert_eq!(
            renewed_hold(Some(now), 1, 10, std::time::Duration::ZERO, now),
            Some(now)
        );
    }

    fn hold_cutoff_at(now: jiff::Timestamp) -> jiff::Timestamp {
        now - jiff::SignedDuration::try_from(crate::space::RESUMABLE_HOLD).unwrap()
    }

    #[test]
    fn a_checksum_is_64_hex_digits() {
        let hex = "AB".repeat(32);
        assert_eq!(parse_sha256(&hex).unwrap(), "ab".repeat(32));
        assert!(parse_sha256("abc").is_err());
        assert!(parse_sha256(&"zz".repeat(32)).is_err());
    }
}
