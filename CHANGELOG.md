# Changelog

All notable changes to YANuget are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

While the major version is `0`, the minor version is bumped for breaking changes
to the configuration file, the CLI or the on-disk layout, and the patch version
for everything else. The NuGet v3 endpoints are a published protocol and are not
expected to change incompatibly at any version.

## [Unreleased]

**Upgrading:** no schema change; 0.10.0 opens the database again. No setting
is renamed or removed. The new `files.max_upload_space_percent` (default `80`)
caps the share of the space free above `min_free_disk_bytes` that the uploads
of the feeds of one push key may hold together. A resumable (tus) upload larger than
that share is refused with `507` at its `POST`, where 0.10.0 admitted it: with
120 GiB free and the 2 GiB reserve, that is one over 94.4 GiB. A file that size
still goes in one `PUT` or through the SSH inbox; set
`files.max_upload_space_percent = 100` to admit it resumably as before (see
*Free space* in `docs/large-packages.md`). Pushes and `PUT`s in progress count
towards the share as well, so a push beside other uploads of the same push key
in progress, resumable or not, can see `507` where 0.10.0 took it, such as the
last of many large packages a CI run pushes in parallel with one key.

A wrong admin key at the file and upload endpoints now counts against
`rate_limit.max_failed_auth`, though the answer stays `403`. Behind a reverse
proxy that asks for a Basic login of its own and passes the password on (nginx
does by default), that password is taken for a wrong admin key on every such
`403`: list the proxy in `trusted_proxies`, or one client retrying in a loop locks every client out
with `429`. Further admin keys travel in `X-YANuget-Admin-Key` headers; a proxy
that passes only the headers it knows has to let that one through. One HTTP/2
connection carries at most 32 requests at once (200 before); further ones
wait. A package with entry names that differ only in percent-encoding, or whose
root `.nuspec` is one only before or after decoding, is refused, on a push and
in a mirror alike. Code that uses `yanuget` as a library: see *Changed*.
RUSTSEC-2026-0459 is still open, see *Security*.

A key that is set but blank in the configuration file (`read_api_key = ""`,
what a template writes for an empty value) now stops the server, as a blank
`YANUGET_*` key variable already did: before, it read as no key, so a
read-gated feed was served to anyone. Remove the line, or give it a key. The
admin area now stays when `enable_web_ui = false`. The first scheduled
retention sweep runs 15 minutes after startup instead of at startup.

### Security

- The admin page's file delete did not count a wrong `X-YANuget-Admin-Key`
  against `rate_limit.max_failed_auth`: holding one feed's admin key, a
  client could guess another feed's at the general request rate. It is now
  counted like at the file endpoints. (review of 2026-12-04, `T-3`)
- A blank key in the configuration file is an error instead of no key, for
  `api_key`, `api_keys`, `read_api_key`, `preview_api_key` and
  `admin_api_key`, globally and per feed. (`T-1`, `T-4`)
- RUSTSEC-2026-0459 is fixed: sqlx 0.9 takes `libsqlite3-sys` 0.40, which
  bundles SQLite 3.54. Before, the bundled SQLite (before 3.54.0) could return
  uninitialized page-cache memory when a database was opened with a crafted
  `-wal` file of another page size next to it, and `cargo audit` in CI
  ignored the advisory. The ignore is gone. (`DEP-14`)
- `serde_json` 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650,
  RUSTSEC-2026-0659) and `url` 2.5.9 (RUSTSEC-2026-0592); `serde` 1.0.230 and
  `pin-project-lite` 0.2.19 replace releases that were yanked.
- Each wrong admin key a request offers at the file and upload endpoints
  counts against `rate_limit.max_failed_auth` on its own, and a request
  offering more admin keys than it could need (more than eight, or one per
  feed that reviews what it serves and one more) is refused with `400` before
  any is compared. One request with repeated `X-YANuget-Admin-Key` headers
  could otherwise try some 95 (HTTP/1) to 270 (HTTP/2) keys for one counted
  failure, and the `403` told which feeds' keys were still missing, so which
  of them had been right; that list is left out when a wrong key was offered.
  (`SEC-55`)
- `yanuget backup` no longer writes through links in the backup directory.
  The manifest and every copied file are staged under fresh names created
  anew, a link in place of `.backup.lock` is not followed, and a directory
  link under `packages/` or `tls/` (or in their place) stops the run. A link
  at the manifest's fixed temp name used to overwrite whatever it pointed at,
  the live database included, and a directory link put package files wherever
  it pointed. The database snapshot is made and checked in a private
  directory (mode `0700`) inside the backup directory, so no `-wal` or
  `-journal` can be laid next to it between the clean-up and the open. The
  backup directory should still be writable by the user `backup` runs as
  alone. (`SEC-54`)
- A resumable upload's hold on the space it has still to receive is bought
  with bytes: each `PATCH` renews it by as much of the hour as its bytes are
  of the upload's pace (its length over `files.upload_expiry_hours`), and one
  without bytes does not renew it. Every `PATCH` used to renew the full
  hour, so an empty one, or one byte, an hour kept the space promised for as
  long as the upload may stay open (72 hours by default), and with it every
  feed's uploads out with `507`. (`SEC-41`, `SEC-48`)
- `files.max_upload_space_percent` (new, default `80`): the uploads of the
  feeds of one push key together hold at most that share of the space free
  above `min_free_disk_bytes`. Feeds count together when they accept a common
  push key, directly or through another feed, so one global key holds one
  share for all its feeds, not one each. Counted are the unfinished resumable
  uploads that still hold their space, and pushes and `PUT …/files` in
  progress with their declared `Content-Length`; a resumable upload being
  created counts from the start, so a `PATCH` checking the share at the same
  moment sees it. A resumable upload larger than the share is refused with
  `507` at its `POST`, where it was admitted before. A push or `PUT` is
  refused when it would take the group past its share beside what the group
  has promised already; alone it is held to the volume only, so a file larger
  than the share still goes in one `PUT`. One push key can no longer promise
  the whole volume to uploads that never arrive, or that trickle. `0` or
  `100` is no cap. (`SEC-41`, `SEC-48`)
- The internalizer finds a package's Chocolatey scripts, and the entries its
  prelude would replace, by the names NuGet extracts them under: an entry
  such as `tools/chocolateyInstall%2Eps1` used to run on the client without
  the prelude. A package with a script under a percent-encoded name is
  refused, an override's `script` does not go into one, and the static
  cross-check reads such scripts too. (`SEC-42`)
- A package whose entries differ only in percent-encoding (`a.dll` and
  `a%2Edll`) is refused, like one whose names differ only in case: a client
  extracts both to the same file. (`SEC-42`)
- The internalizer's prelude stops the install when a download helper is
  there but is not a function of Chocolatey's `chocolateyInstaller` module,
  instead of leaving it unwrapped. (`SEC-43`)
- A wrong admin key at the file and upload endpoints (`PUT`/`DELETE
  …/files/…`, `POST`/`PATCH …/uploads`) counts against
  `rate_limit.max_failed_auth` like a `401`, though the answer is `403`. It
  used to be held only to the general budget, and each guess was compared with
  the admin key of every feed. (`SEC-51`)
- One HTTP/2 connection may have at most 32 requests open at once (hyper's
  default was 200), which bounds the open files and send buffers a client
  that never reads its downloads can hold per connection. (`SEC-49`, partly)
- `yanuget backup` deletes any `-wal`, `-shm` or `-journal` next to the
  database snapshot in the backup directory before every time it opens it, as
  `restore` does next to the live database. A log planted in a backup
  directory other systems can write to was replayed into the snapshot it
  checks and keeps. (`DEP-17`)
- A package with an entry that is the root `.nuspec` only once percent-decoded
  (`evil%2Enuspec`), or only before (`x%2Fgood.nuspec`), is refused: the
  server and the NuGet client would read different manifests. (`SEC-50`)

### Fixed

- `enable_web_ui = false` also removed `/admin`, so a feed with
  `requires_approval` could approve nothing, and `yanuget admin` blamed a
  missing admin key. The admin area is now mounted either way. (`T-2`)
- A selection naming one version twice (`1.0` and `1.0.0`) moved it and then
  failed with `404`; it is now one version. (`T-6`)
- `yanuget admin` took any redirect for success; only `303` is, and another
  one now says that a proxy may be in the way. (`T-7`)
- `--config`, and `--url`, `--feed`, `--admin-key-file` and `--ca-cert` of
  `yanuget admin`, are accepted after the sub-command too. (`T-8`, `D-5`)
- A fresh database logged nine "database migrated" lines for steps it never
  needed. (`D-9`)
- The startup warning about short keys forgot the preview key, which
  `config check` reported. Both use one list now. (`T-9`)
- `scripts/Send-YanugetFile.ps1` could not attach a file to a version a feed
  had approved, which since 0.10.0 takes admin credentials next to the push
  key. It has `-AdminKey` (a `SecureString`) now, sent as HTTP Basic
  credentials on every request and, like the push key, only to the origin of
  `-Feed`.
- `yanuget migrate` indexes a version the source has unlisted as unlisted, in
  the write that adds it. It used to be listed first and unlisted in a second
  write: visible in between, listed for good when that write failed (the next
  run skips what the feed has), and counted as unlisted by hand, so a mirror
  on the same feed never followed the source's listing for it again.
  (`COR-44`)
- `yanuget migrate` admits all downloads of a run through one space guard,
  which also counts what the resumable uploads of a server running beside it
  hold. Each download used to check the free space on its own, so parallel
  ones could together write several times what was checked. (`MNT-29`)
- The internalizer no longer prints the cause of an I/O or rewrite error
  twice (`download cache: Permission denied: Permission denied`). (`MNT-30`)
- The files of a version approved in two feeds that review what they serve,
  with different admin keys, can be changed again: a request may carry
  further admin keys in `X-YANuget-Admin-Key` headers next to its Basic
  password, and still needs the key of every feed that approved the version.
  No request could change them before. (`COR-45`)
- A `yanuget backup` into an existing backup no longer deletes the last copy
  of a file the live store has lost while its database still references it,
  and reports a file missing from both. The check ran before the prune and
  counted the earlier run's copy, which the prune then removed, leaving
  `missing: []`. The kept copies are logged. (`COR-46`)
- A symbol shared by two versions of a package (built once, packed twice) is
  handed to the other version when the version that first stored it is
  deleted or overwritten, if that version's own symbol package holds the same
  PDB. It used to go with the first version, and the debugger got `404` for
  the second. (`COR-47`)
- Deleting or overwriting a version with symbols no longer extracts and
  verifies the same-named PDBs of every other version of the package, once
  per symbol, to look for one to hand each symbol to. A PDB is only read when
  the symbol package's directory already lists it with the stored one's
  length and CRC-32, each symbol package is listed once per delete, and
  nothing is written out. With `prune_on_push` the cost was paid by the push.
  (`COR-52`, `PERF-22`)
- A symbol push that finds its PDBs already stored for another version keeps
  their keys locked until its own symbol package is stored, so a delete of
  that other version running alongside hands them over rather than deleting
  them, and a delete releases each symbol's mapping together with its file,
  so a push of the same PDB in the meantime is not refused as "already
  claimed". A symbol is not handed to a version that is itself being deleted,
  overwritten or given symbols at that moment; it goes, as in 0.10.0.
  (`COR-53`, `MNT-38`)
- A copy that `yanuget backup` keeps because the live store lost the file is
  hashed, not only measured: when the version was overwritten since with a
  build of the same size, the backup's copy holds the old bytes, and it is
  reported under `missing` (and kept, as the last copy there is). (`COR-54`)
- A mirror refresh downloads a version the upstream lists twice (`1.0` and
  `1.0.0`, or a repeated entry) once. (`COR-48`)
- yanuget-internalize: errors from HTTP requests (`config check`, downloads,
  the upstream's package and document streams, building the HTTP client)
  name their cause, such as "Connection refused" or the JSON error, instead
  of only "error sending request". (`MNT-33`)
- yanuget-internalize: an I/O error while reading or rewriting a package
  names the package again ("cannot read the package …: No such file or
  directory"), not just the operating system's message.

### Changed

- Times are kept with `jiff` instead of `chrono`, which is unmaintained
  (RUSTSEC-2026-0543); `cargo audit` reports no warning any more. What is
  written does not change: the database, `backup.json` and the JSON answers
  carry the same RFC 3339 text as before, so rows and backups of earlier
  releases sort and read as they did.

- The minimum supported Rust is 1.94 (from 1.89), for sqlx 0.9; the
  container image is built with 1.94. (`DEP-14`)

- A push answers `201` with an `X-NuGet-Warning`, which `dotnet`, `nuget`
  and `choco` print, when the version waits for approval, was flagged by the
  license policy, or `prune_on_push` removed older versions. (`P-2`)
- An address locked out by `rate_limit.max_failed_auth` gets its own `429`
  message ("too many failed sign-ins … a correct key included"), and the
  server logs the lockout once with the address. (`P-4`)
- Configuration errors read "configuration error: …" instead of "invalid
  request: …". (`P-6`)
- The first scheduled retention sweep waits 15 minutes (or one interval, if
  shorter) after startup, so a restart with new rules leaves time to look at
  `/admin/retention`. (`P-1`)
- Admin page: own colours for *pending*, *flagged* and *disabled*; disabled
  rows are dimmed; *prerelease* spelled out; Download moved behind the state
  actions so the buttons stay in place, with Delete set apart; the
  selection's Approve asks when an internalizer report does not match.
  The focus ring on the selected segment of a segmented control is visible
  again, the *active* badge meets AA contrast in the light theme, and tags are
  larger on touch screens. (`D-1` to `D-3`, `D-8`, `D-14`, `T-5`)
- Settings page: one *Approval* line instead of two that seemed to disagree,
  and the preferred client by name. (`D-4`)
- `yanuget --help` says that without a command it runs the server. (`D-10`)
- Docs: the quick starts make a package to push if there is none, show the
  restore from a second project, and say how to trust the certificate before
  the first client command, including in the container and on macOS; the
  HTTP route names the .NET 10 `NU1302` error. A troubleshooting row covers
  the failed-sign-in lockout. (`L-1` to `L-3`, `L-12`, `K-10`, `P-4`)
- The share check of an upload reads what the uploads of the whole push-key
  group hold in one query, not one per feed. (`PERF-23`)
- `quinn-udp` 0.5.16 replaces 0.5.15 in `Cargo.lock`, against
  RUSTSEC-2026-0538 (its receive loop can spin after a truncated datagram).
  Lockfile only: the crate is listed for reqwest's optional HTTP/3 support,
  which YANuget does not enable, so it is not compiled into the server or
  the internalizer and no released binary was exposed.
- CI: the license and source check (`cargo deny`) and the SBOM run after a
  failed `cargo audit` too. An open advisory used to skip them, so a pull
  request merged while the audit was red had its new dependencies' licenses
  and sources checked by nobody. The job still fails with the audit.
- Documentation: the 0.10.0 upgrade note names the blank `[monitoring] token`
  and the admin key for files of an approved version; troubleshooting covers
  the data lock at startup and links the `403` for attached files to the
  right section; the container recipes explain stopping the service by the
  data lock; the architecture page's module map matches the source tree and
  shows `yanuget-pkg`; `config check`'s list has the mirror proxy warning;
  RELEASING.md has a step for ROADMAP.md.
- Documentation: the Compose example and the minimal setup give `base_url`
  the port clients reach, which a URL without it sent to 443; the systemd
  section shows how to run `config check` and `yanuget admin` with the
  unit's `secrets.env`; *Large packages* explains the free space an upload
  needs and the share a single resumable upload is held to, and the `507`
  row in troubleshooting says what to change for it; the limit on two
  approving feeds with different admin keys is documented, with the way
  round it; SECURITY.md lists the advisories a scan of a release reports
  and why each is accepted; the README describes the three crates;
  the nginx recipe says it needs `tls_enabled = false`; `--help` of
  `yanuget feeds` and of the internalizer's `config check --offline` say
  what they do. RELEASING.md asks for the **Upgrading** paragraph and for a
  review of the audit ignores.
- The release archives carry `Send-YanugetFile.ps1`, so a server on an
  isolated network has the upload script that matches its version. The
  documentation pointed at the copy on GitHub's `main`.
- The flat container's version list, the version enumeration and a paged
  registration index are built from the version list alone, and a
  registration page reads only its own rows; each used to build the full row
  of every version of the package. (`PERF-15`)
- A mirror's listing refresh reads which versions the feed holds and which
  were deleted from it in two queries, not two per upstream version, and the
  cached upstream listing of a package is dropped once it is older than
  `refresh_secs`. (`PERF-16`, `PERF-17`)
- Upload temp files a previous run left are removed once at startup, not
  once per feed. (`MNT-31`)
- Tests: the real binary is run as a server to show that it holds the data
  lock, that `restore` and `feeds rename` stop at it and that no second
  server starts on the same data; a `pending-only` push is held to the
  license policy of every feed holding the version, end to end. (`TEST-17`,
  `TEST-18`)
- Retention (the scheduled run, prune on push, the admin preview and "delete
  now") reads only the columns its plan needs, and the scheduled run reads
  200 package IDs per query instead of one query per ID. The daily blob sweep
  reads which blobs are referenced in one query instead of counting each
  blob. (`PERF-18`, `PERF-20`)
- The background loops (inbox scan, retention, orphan and blob sweeps,
  expired uploads) wait a full period after a run that overran it, instead of
  running every tick they missed back to back. (`PERF-19`)
- Creating a resumable upload, and resuming one whose hold lapsed, measures
  the free space once instead of twice under the lock all creations share.
- Library: code that uses `yanuget` as a library, rather than running the
  server, has to change where it implements or builds these:
  - `database::PackageDatabase` has nine new methods without a default:
    `version_keys`, `find_versions_in`, `held_versions`,
    `tombstoned_versions`, `feed_upload_bytes`, `retention_versions`,
    `referenced_blobs`, `hand_over_symbol` and `stored_versions` (with the
    new `database::VersionKey` and `database::RetentionVersion`), and
    `set_upload_received` takes `held_since` as well.
  - `retention::Candidate` has `id` and `version` in place of `package`.
  - `migrate::MigrateOptions::min_free_disk_bytes` is gone:
    `migrate::run_with_space` takes the guard that holds the reserve, and
    `migrate::run` keeps none.
  - `mirror::MirrorClient::set_min_free_disk_bytes` is gone: `set_space` is
    the one way to give a client a reserve, and one without it holds none.
  - `config::FilesConfig` has the new field `max_upload_space_percent`, and
    `backup::BackupSummary` the new field `kept`; neither is
    `#[non_exhaustive]`, so a struct literal without `..` needs them.

  New, and compatible: `auth::ADMIN_KEY_HEADER`, `auth::offered_admin_keys`,
  `is_key` on `ApiKeyAuth`, `ReadAuth` and `AdminAuth`,
  `migrate::run_with_space`, `nuget::registration_is_paged` and
  `nuget::registration_index_paged`, `ratelimit::FailedAuth`,
  `retention::plan_for_rows`, `server::HTTP2_MAX_CONCURRENT_STREAMS`,
  `space::Share`, `SpaceGuard::check_with`, `SpaceGuard::share_pool`,
  `SpaceGuard::enforced`, `Reservation::counted_in` and
  `web::sweep_stale_uploads`.
- `yanuget-pkg` (still 0.1.0, not on crates.io yet) gains
  `nupkg::extracted_name`, the name a NuGet client writes an entry to disk
  under, and `error::error_chain`, which the server and the internalizer now
  share. Its `Error::Io` prints the I/O error's own text, no longer
  `I/O error: …`. `nupkg` refuses archives whose entry names collide once
  percent-decoded and a root `.nuspec` that is one only before or after
  decoding, and `rewrite` refuses a new name that would extract over an
  encoded entry. (`SEC-42`, `SEC-50`)
- Tests: every test that runs the `yanuget` binary starts it without the
  caller's `YANUGET_*` variables and `RUST_LOG`. An exported
  `YANUGET_DATA_DIR` used to send a test's `restore --force` or `migrate`
  into that directory, and a `RUST_LOG` stricter than `info` made the server
  tests time out after a minute. (`TEST-21`, `TEST-22`)
- Tests: the real server is stopped with SIGTERM, idle and with a push still
  arriving: it exits 0, by the grace period at the latest, and lets go of the
  data lock. `yanuget admin` and `yanuget backup` run as commands against a
  running server. A resumable upload's hash is rebuilt from its partial file
  after a restart, and expired uploads are swept. Bulk copy and move are held
  to the target feed's license policy. Backup and restore are covered with
  attached files and symbols. The internalizer's refusal of an https-to-http
  redirect and its resolver behind `allow_private_hosts` have tests of their
  own. (`TEST-24` to `TEST-29`)
- CI: the prelude's end-to-end test fails instead of skipping itself when
  `pwsh` is missing (`YANUGET_REQUIRE_PWSH`), and the job prints the
  PowerShell version it ran with. (`TEST-23`)
- Unused dependencies (`tower`, `futures-util`, `quick-xml`, `mime`, and
  `flate2` in the internalizer) and sqlx's default features (its query macros
  and the MySQL and Postgres drivers) are gone from the build; `Cargo.lock`
  lists 340 packages instead of 384. `rsa` is no longer in it, so `cargo
  audit` no longer ignores RUSTSEC-2023-0071. (`MNT-34`)
- CI: the weekly run fails once an sqlx release accepts the `libsqlite3-sys`
  that fixes RUSTSEC-2026-0459, so the ignore does not outlive its reason. A
  release does not run that check, one started by hand included, so the fix
  arriving upstream cannot stop it. (`CI-22`, `DEP-14`)
- The release publishes and attests only its own artifacts (`yanuget-*`: the
  archives and the SBOM), whatever else the CI run it calls uploads, and stops
  when an archive or the SBOM is missing rather than publishing without it.
- Tests: every end-to-end test talks to its servers through one client that
  takes no proxy from the environment, and the binary is started without
  `HTTP(S)_PROXY`. Behind a proxy whose `NO_PROXY` leaves out loopback, the
  requests went to the proxy and the tests failed. The internalizer's refusal
  of an https-to-http redirect is tested on the path every redirect takes.
  (`TEST-30`, `TEST-27`)
- Documentation: the example configuration and the architecture page describe
  `files.max_upload_space_percent` per push key; *Rate limiting* says what a
  reverse proxy with a Basic login of its own does to `max_failed_auth`; the
  resumable upload section says how to run the unsigned `Send-YanugetFile.ps1`
  under `RemoteSigned` (`Unblock-File`, after checking `SHA256SUMS`);
  SECURITY.md's *Known advisories* says which advisory CI still ignores; the
  README of `yanuget-pkg` lists all its modules; RELEASING.md asks to merge
  changelog entries a later fix superseded, to list the library's changes, and
  to decide the version of `yanuget-pkg`. (`DOC-28`, `DOC-31` to `DOC-34`,
  `DEP-24`)

## [0.10.0] — 2026-11-04

**Upgrading:** the database is migrated on first start to schema version 10,
which records when a resumable upload last held its space. Afterwards 0.9.0
refuses to open it, so take a `yanuget backup` first and go back with
**0.9.0's** `yanuget restore --force`; pushes since the backup are lost. The
server now holds a lock on `<database_path>.lock` while it runs: a second
server on the same data refuses to start, and so do `restore` and
`yanuget feeds` while one runs, even where it does not answer on loopback.
A blank `token = ""` under `[monitoring]` now stops startup, even with
`enabled = false`: remove the line or give it a token (`yanuget config check`
reports it). Once a feed with `requires_approval` has approved a version,
attaching or deleting its files with the push key alone is `403` from every
feed that holds it, where it used to be so only under `pending-only`: send
the admin key of each feed that approved it as well (see *Attached files of
an approved version* in `docs/configuration.md`).

### Security

- Once a feed with `requires_approval` or `pending-only` has approved a
  version, its attached files can no longer be changed with the push key from
  any feed holding it, whatever that feed's `allow_overwrite`; it takes the
  admin key of every feed that approved it. The file inbox is held the same
  way. It used to apply only under `pending-only`, and a source feed's admin
  key could always change them.
- A single resumable upload could reserve all free space for 72 hours and
  block every push with `507`. An upload now holds its remaining space for an
  hour after its last request, and a push declaring more than
  `max_package_size_bytes` is refused with `413` before it reserves anything.
- Behind a proxy (`mirror.proxy`, or `HTTP(S)_PROXY` for `migrate`) the mirror
  resolves each upstream host locally too and refuses private addresses, as
  the internalizer does; `config check` warns that the proxy should refuse
  them as well.
- A blank `[monitoring] token` in the configuration file is an error, like a
  blank `YANUGET_MONITORING_TOKEN`, and `config check` warns about a token
  shorter than 32 characters.
- Only a wrong key offered where the preview key goes (`X-NuGet-ApiKey` or a
  Basic password) turns a download miss into `401`; push keys, admin
  credentials and Bearer tokens get `404` and no longer count against
  `max_failed_auth`, which could lock out clients that always send one.
- The approve page shows invisible and bidirectional control characters in an
  internalizer report as `[U+XXXX]` instead of letting them reorder or hide
  text.
- The internalizer's prelude refuses provider-qualified paths to other
  machines (`Microsoft.PowerShell.Core\FileSystem::\\host\share`), other
  PowerShell providers, mapped network drives and drives rooted at a UNC
  path; it keeps the SHA-256 pin of an internalized package's files under
  `--ignore-checksums`, and refuses a `YANUGET_INTERNALIZED_FEED_URL` that is
  not an http or https URL (plain http with a warning).

### Fixed

- Promoting, copying or moving a version keeps whether its listing was set by
  hand, so a mirror in the target feed no longer relists a version unlisted
  on purpose.
- A version the upstream has unlisted is mirrored unlisted from the start,
  instead of being listed until the whole fetch finished.
- The mirror resolves relative catalog page ids, and registration page ids
  against the URL it was redirected to.
- Mirror downloads and inbox imports reserve their size on the same space
  pool as uploads and see what uploads were promised; the four free-space
  checks are one shared guard.
- `feeds rename/remove --dry-run` opens the database read-only and no longer
  migrates it.
- `feeds rename` into a feed that requires approval asks for
  `--keep-approval` or `--hold-for-approval`, and `--dry-run` reports
  approved, pending and disabled counts.
- An override's `script` replaces every `chocolateyInstall.ps1` in the
  package, found by the same search the prelude uses, instead of whichever
  the ZIP listed first.
- The internalizer reads a registration leaf without a `catalogEntry` as the
  mirror does, and takes a `published` date in 1900 as unlisted.
- Database and backup row reads report errors instead of panicking.

### Changed

- `config check` warns about a relative `data_dir`, `storage_path` or
  `database_path`, which `restore` refuses.
- Free-space measurements and the inbox scan no longer block an async worker.
- A mirror refresh reads the registration once and no longer loads full
  package rows to follow the upstream's listing; read-through fetches share
  one registration read.
- Registration and search responses are serialized straight from structs;
  the output is unchanged.
- A push copies the other feeds' license policies only under `pending-only`;
  the admin dashboard gets its page and counters from one aggregation; the
  gallery and search share one headline rule.
- The mirror and the internalizer share how they read registration leaves,
  decode gzipped documents and redact URLs; the internalizer parses off the
  async runtime, and its errors keep their causes, so `config check` and
  failed syncs name the underlying I/O, TOML, JSON or HTTP error.
- The internalizer writes its sync state and metrics through `tempfile`.
- The server uses sha2 0.11 like the internalizer.
- Dependencies: `rustix` 1.1.6, `zip` 9.2.1 and `sha2` 0.11.1; the runtime image's
  `debian:trixie-slim` digest and `taiki-e/install-action` 2.88.0 in CI.
- Release binaries, in the archives and in the image, are built with
  `cargo auditable` and carry their dependency tree (`cargo audit bin` reads
  it); each GitHub Release attaches a CycloneDX SBOM,
  `yanuget-vX.Y.Z.cdx.json`, attested with the archives, and the image has a
  BuildKit SBOM attestation.
- Releases: each binary and each image platform is started before it is
  published, the crates.io step stops on any answer but `200` or `404`, and a
  release that changed `yanuget-pkg` without a new version is refused. CI
  checks rustdoc, tests `yanuget-pkg` without default features, runs the
  ignored tests weekly and reports line coverage.
- Documentation: troubleshooting for the newer status codes, a Compression
  section in the API reference, the dashboard filters, `config check`'s
  warnings, and `yanuget feeds` in a container.

### Added

- `retention.exclude_id_prefixes` (`YANUGET_RETENTION_EXCLUDE_ID_PREFIXES`,
  comma-separated): package-id prefixes that retention leaves alone, matched
  like `reserved_id_prefixes` and ignoring ASCII case. Every version of such
  an id is kept, whatever the limits say, so a feed can prune upstream
  packages while keeping every release of its own. The retention and
  settings pages list them.

## [0.9.0] — 2026-10-28

**Upgrading:** the database is migrated on first start to schema version 9,
which marks a listing set by hand on a feed. Afterwards 0.8.0 refuses to open
it, so take a `yanuget backup` first, and go back with **0.8.0's** `yanuget
restore --force` (this release's would migrate it again); pushes since the
backup are lost. Versions that are unlisted at migration time count as
unlisted by hand, so a mirror does not relist them. If the TOML file still has
the example's `data_dir = "./data"`, set the absolute path the service uses:
`restore` now refuses a relative one.

### Security

- `rustls-webpki` 0.103.16 (RUSTSEC-2026-0382, RUSTSEC-2026-0381), used by
  the TLS server and by the mirror's and `migrate`'s client. 0.8.0 shipped
  0.103.15.
- A blank `YANUGET_MONITORING_TOKEN` is an error, as for the keys; it used to
  remove the token and leave `/metrics` and `/health/status` open. It can come
  from `YANUGET_MONITORING_TOKEN_FILE` too.
- On a feed with a preview key, a download that carries a wrong credential is
  answered `401` instead of `404`, so guessing the preview key counts toward
  `max_failed_auth`.

### Fixed

- Overwriting a version takes the new build's SemVer 2.0.0 flag; the old
  build's decided which clients saw the new one.
- A promotion or copy checks the target feed's license policy under the
  version lock, so a pending-only push at the same moment cannot slip a
  blocked build past it.
- The shutdown waits, within its grace period, for a push, overwrite, move or
  attach that a disconnected client left running.
- `max_age_days` counts from when a version entered the feed, not from when
  it was first published: an old version promoted into a feed today is not
  deleted there by the next sweep. An overwriting push restarts the count.
  Sweeps can delete less than before.
- A backup hashes every file it copied against the database (SHA-512 for
  packages, SHA-256 for attached files), not only its size. The first full
  backup reads the store a second time; `missing` in `backup.json` also lists
  files whose bytes do not match their row.
- Moving a version, and retention's purge, remove the membership and record
  the tombstone in one transaction; a failed tombstone no longer lets the
  mirror fetch a moved version back.
- A mirror follows the upstream's unlisting and relisting on every refresh,
  not only when it first mirrors a version, except where the listing was set
  on the feed (`dotnet nuget delete`, a relist).
- Concurrent uploads reserve the space they declare, so together they cannot
  pass `min_free_disk_bytes` one by one; the one that does not fit gets `507`.
- Under `allow_overwrite = "pending-only"`, the push key can no longer attach
  or detach files of a version some feed has approved (`403`); the feed's
  admin key, and the admin page, still can. An approval from the admin page
  answers `409` if the attached files changed since the page was loaded.
- Detaching a file finishes when the client disconnects, and the daily orphan
  sweep deletes stored blobs no file references.
- Adding a content type to `[Content_Types].xml` (the internalizer's
  rewrite) parses the XML instead of looking for the last `</Types>`, and part
  names with control characters are refused.
- The mirror reads a service index whose `@type` is a list, and resolves a
  relative `@id` (and a registration page's) against the document it is in,
  as the internalizer does; both now share one NuGet v3 reader. Upstream JSON
  is decompressed and parsed off the async threads.

### Changed

- **`yanuget restore` refuses a relative `data_dir`**, `storage_path` or
  `database_path`, and both `backup` and `restore` name the directory they
  read or write; their summary lines changed. Run by hand or by the
  documented backup timer, they do not see the unit's `YANUGET_DATA_DIR`:
  put an absolute `data_dir` into the TOML file you pass with `--config`.
- Responses are compressed (gzip or brotli) when the client asks for it:
  JSON, HTML and text. Downloads, ranges and `application/octet-stream` are
  not. A compressed response carries a weak `ETag` and
  `Vary: Accept-Encoding`. A client that refuses every encoding
  (`identity;q=0`) gets `406`.
- `/metrics` and `/health/status` cache their database scans for 5 seconds;
  a push, promotion or mirrored version on this server refreshes them, while
  a delete, relist or retention sweep shows up within the 5 seconds.
- The bundled docs under `/docs` carry an `ETag` and
  `Cache-Control: public, max-age=300`, and answer `304` to a matching
  `If-None-Match`.
- The gallery and statistics pages load each package's headline version
  and a version count instead of every version.

### Added

- `yanuget feeds rename <old> <new>` and `yanuget feeds remove <name>` move or
  clear the versions of a feed the configuration no longer declares; the
  server and `yanuget config check` warn about such versions.
- `files.max_open_uploads` (`YANUGET_FILES_MAX_OPEN_UPLOADS`, default 32)
  caps the open resumable uploads per feed; one more is answered `429`.
- The admin dashboard lists packages with pending versions first, marks
  pending and flagged versions with counted badges, filters by
  All/Pending/Flagged (`?filter=`) and pages like the gallery.
- The server warns at startup about `YANUGET_*` variables nothing reads, and
  `yanuget config check` reports them along with monitoring enabled without a
  token.

## [0.8.0] — 2026-10-20

**Upgrading from 0.7.x needs attention.** One change can stop a deployment that
ran under 0.7.0, one changes what a reverse proxy must send, the database
moves to a schema 0.7.0 cannot open, and old clients see fewer versions:

- **A blank key variable stops startup.** `YANUGET_API_KEY`,
  `YANUGET_API_KEYS`, `YANUGET_FEED_{NAME}_READ_API_KEY` and the other key
  variables used to drop the key when set to an empty string; now the server
  refuses to start. Compose turns `${UNSET}` into an empty string, so check
  your `environment:` entries and remove a variable rather than leaving it
  empty.
- **The reverse proxy must set `X-Forwarded-Host` and `X-Forwarded-Proto`
  itself.** From a trusted proxy these headers are now read from the right,
  as `X-Forwarded-For` already was. A proxy that passes the client's own
  headers through unchanged lets the client choose the host the check and the
  generated URLs see; configure it to set (or append to) them.
- The database is migrated on first start to schema version 8, which marks
  versions that depend on a SemVer 2.0.0 range. Afterwards 0.7.0 refuses to
  open it, so **back the database up first** if you may need to go back, and
  go back with **0.7.0's** `yanuget restore`: this release's `restore`
  migrates the restored database to version 8 as it opens it.
- Versions that depend on a SemVer 2.0.0 range drop out of what SemVer 1.0.0
  clients see (search and registration without `semVerLevel=2.0.0`, as
  nuget.exe before 4.3 and some Chocolatey setups request them). A package
  whose versions all do answers `404` there. Clients that send
  `semVerLevel=2.0.0`, as `dotnet` and current NuGet do, see no change.
- The minimum supported Rust for `cargo install` is 1.89.

### Added

- A feed can set its own file types for attached files in `[feeds.files]`
  (`allowed_extensions`), replacing `[files].allowed_extensions` for that feed
  only, over HTTP and through the SSH inbox. An internal Chocolatey feed can
  take `exe` and `msi` while every other feed keeps the narrower default. The
  feed's settings page shows its list, and `yanuget config check` warns about
  an empty list or an entry no file name can match. A feed without the table
  behaves as before. (`INT-03`)
- `allow_overwrite = "pending-only"` (also `YANUGET_ALLOW_OVERWRITE=pending-only`
  and per feed): a push may replace a version while it is pending in every feed
  that holds it. A different build takes the old build's attached files with
  it; pushing the same build again keeps them, so a re-run can finish what an
  earlier one left. A version approved in any feed stays immutable; the check
  runs in the same transaction as the replacement, so an approval racing a
  push is never lost. The new build is held to the license policy of every
  feed that holds the version: one that blocks it refuses the push, one that
  warns flags the version there. Downloads stay `immutable` under it.
  `yanuget config check` warns when a feed sets it without
  `requires_approval`. (`INT-04`, `COR-26`)
- A per-feed `preview_api_key` (also `YANUGET_FEED_{NAME}_PREVIEW_API_KEY`,
  with `_FILE`) downloads pending versions as well as approved ones (never
  disabled ones), and their attached files, from the flat container and the
  file URLs, and does nothing else: no search, push, approve or admin. Its
  responses are private, never `immutable`, and not counted as downloads. The
  feed's settings page says whether pending versions can be previewed, and
  `yanuget config check` warns when the preview key repeats another key of the
  feed or is short. (`INT-32`)
- The admin page of a package shows the internalizer report
  (`internalizer/report.json`, schema version 1) of each pending version that
  carries one: upstream, downloads with their files and checksum status,
  warnings, the overrides a person set for the package, and the prelude, all
  escaped. A report listing files that are not attached, or that differ, is
  flagged and its **Approve** asks for confirmation. **Approve** on the page
  approves the build the page showed: when a push has replaced it since the
  page was loaded, the approval answers `409` and asks for a reload. An
  approval sent without the page's form field, from a script, approves what
  is pending, as before. The schema lives in `yanuget-pkg` as
  `report::Report`; its optional `overrides` field is new and does not change
  the schema version. (`INT-30`, `INT-25`)
- `yanuget-pkg` can rewrite a `.nupkg` (`rewrite::Rewrite`): replace, add or
  remove entries and the manifest while every other entry is copied raw,
  without recompressing, in memory that does not grow with the package. It
  completes `[Content_Types].xml` for new extensions, writes the core
  properties anew from a replaced manifest, and drops `.signature.p7s`.
  Copies are checked against the source after writing, and entries of 4 GiB
  and more keep their sizes. (`INT-02`)
- `yanuget-pkg` has the rule for the names of attached files (`files`:
  `file_name_problem`, `extension_allowed`), so a tool names its files by the
  definition the server enforces. The server accepts and refuses the same
  names as before, with the same messages. (`INT-18`)

### Changed

- The minimum supported Rust is 1.89 (from 1.88), for `uuid` 1.27 and later;
  the container image is built with 1.89. (`DEP-07`)
- `axum-server` 0.8 replaces 0.7, which drops the unmaintained
  `rustls-pemfile` (RUSTSEC-2025-0134) from the dependencies: certificates
  are read through `rustls-pki-types`. (`DEP-06`)
- Package handling moved into a workspace crate, `yanuget-pkg`
  (`crates/yanuget-pkg/`): NuGet versions, the `.nuspec` parser, `.nupkg`
  reading and the upstream address policy, with no axum or sqlx dependency and
  an error type of its own. The server re-exports the modules under their old
  paths and behaves as before. For code that uses `yanuget` as a library,
  `validation::validate_file_name` takes the allowed extensions as
  `&[String]`, and the `nupkg` functions return `yanuget_pkg::Error`. The crate adds `VersionRange`, NuGet's interval
  notation (parse, normalize, `contains`, best match), for tools that resolve
  dependencies. A release that publishes to crates.io publishes `yanuget-pkg`
  first; see RELEASING.md. (`INT-01`)
- `zip` 9 replaces `zip` 2.4.2, against RUSTSEC-2026-0367, -0368 and -0369.
  Those concern extracting an archive to disk, which YANuget never does (it
  reads packages entry by entry), so no released version was exposed. A
  package with an entry name that is neither UTF-8 nor CP437 is still
  refused when it is opened.
- A key variable that is set but blank (`YANUGET_API_KEY`, `..._API_KEYS`,
  `YANUGET_FEED_{NAME}_READ_API_KEY` and the rest) stops the server at
  startup instead of removing the key. Compose writes `${UNSET}` as an empty
  string, and a blank read key made a read-gated feed public; the `_FILE`
  form already refused an empty file. To remove a key, unset the variable.
- From a trusted proxy, `X-Forwarded-Host` and `X-Forwarded-Proto` are read
  from the **right**, as `X-Forwarded-For` already was: a proxy that appends
  leaves the client's own value on the left, and that value passed the host
  check and chose the generated URLs. A proxy must set or append these
  headers, not pass on the client's.

### Fixed

- The host check exempted every path starting with `/health`, so a feed named
  `healthcare` answered any `Host`. Only `/health` and the paths under
  `/health/` are exempt now.
- A connection that sent nothing held one of `max_connections` slots for as
  long as it stayed open: until the first bytes arrive the server cannot tell
  HTTP/1 from HTTP/2, and no timeout ran. It now gets the header timeout (30
  seconds, counted from accept and covering the TLS handshake) to send them,
  and idle HTTP/2 connections are pinged every 60 seconds and closed when a
  ping goes unanswered for 20.
- The statistics page listed unlisted versions among the recent packages.
- An archive whose entry names differ only in case or in `\` against `/`
  (`lib/a.pdb`, `LIB/A.pdb`, `lib\a.pdb`) is refused. They counted as one name
  but were all extracted, so a symbol package could pass the 512-PDB cap many
  times over and have each copy verified; a readme or icon lookup could also
  take a different one than the client. Directory entries are not compared.
  A package with such names stored before the upgrade is still served, but
  the admin page reports its internalizer report as unreadable.
- `yanuget backup` refuses a destination inside a `storage_path` that lies
  outside the data directory, or one containing it; the copy used to recurse
  into itself. `yanuget restore` refuses a backup in such a place too.
- `yanuget restore --force` copies every file from the backup. It skipped live
  files with the same size and modification time, so one damaged in place was
  kept, although the store is meant to match the backup exactly.
- `min_free_disk_bytes` is checked again every 64 MiB while an upload streams
  in, and on every resumable-upload `PATCH`. A chunked body without a
  `Content-Length` was only checked against the reserve itself, once, so it
  could fill the volume. An upload that runs into the reserve is answered
  with `507 Insufficient Storage`.
- A version whose own number is SemVer 1.0.0 but which depends on a SemVer
  2.0.0 range (`[2.0.0-beta.1, )`, build metadata) is now SemVer 2.0.0, as on
  nuget.org: it is withheld from SemVer 1.0.0 clients, which cannot resolve the
  dependency. Schema step 8 marks the versions already stored.
- A hard delete (`nuget delete` with `hard_delete_enabled`) and an admin delete,
  bulk delete or move now run to completion when the client disconnects, as a
  push does. Stopped between removing the version from the feed and recording
  the deletion, they left no tombstone, so a read-through mirror fetched the
  version back.
- A mirror download that failed for a moment (a timeout, a reset connection, a
  `5xx`) no longer blocks that version for 15 minutes. Only a failure that
  would repeat (absent upstream, over the size cap, the wrong identity, refused
  by policy) does; transient ones back off the upstream as before.
- The error page of the gallery and the admin area shows what went wrong for a
  client error (`400`, `403`, `409`, `413` …), escaped, instead of generic
  text: an expired form says to reload the page, and a copy or move the target
  feed's license policy refuses says why. Server errors stay generic, and
  `401`, `404` and `429` keep their own text.
- The gallery's `?take=` is capped at 100, the largest page size its pager
  offers (or `gallery_page_size` when that is larger), instead of 1000: every
  package on a page loads all of its versions, so one anonymous request could
  load a thousand packages' worth.
- Shutdown takes at most the documented ten seconds. Requests and background
  work now drain against one deadline set when the signal arrives; the
  background tasks used to get a second ten seconds after the server stopped.
  The Compose example in the deployment guide sets `stop_grace_period: 15s`, so
  `docker stop` does not kill the server at the moment its grace runs out.

## [0.7.0] — 2026-10-15

Upgrading from 0.6.x needs no change to the configuration or the database.

### Added

- The Linux release archives ship a hardened systemd unit, `yanuget.service`,
  and its system user, `yanuget.sysusers` (also under `contrib/systemd/`). The
  unit runs as an unprivileged user with `ProtectSystem=strict`, only the data
  directory writable, and `CAP_NET_BIND_SERVICE` as its one capability, so the
  server can listen on port 443 without root. The
  [systemd](docs/deployment.md#systemd) section describes installing it, port
  443, and the certificate names clients check.
- `yanuget backup <dir>` takes a consistent backup of the database, the package
  store and the self-signed TLS pair while the server runs: a `VACUUM INTO`
  snapshot, an incremental copy of the store through temp files and renames,
  and a check that every file the snapshot references made it, retrying when a
  delete raced the copy. `yanuget restore <dir>` puts a backup back into a
  stopped server. The documentation gains a page on backups and on moving a
  server to a new host.
- `[monitoring]`, off by default: `GET /metrics` in the Prometheus text format
  and `GET /health/status` as JSON, optionally behind a bearer token. Both
  report the database, packages, versions and bytes per feed, pushes,
  promotions and downloads since startup, and each mirror's upstream status.
- Mirrors record whether their upstream answers. The first failure logs
  `mirror upstream unreachable`, recovery logs `mirror upstream reachable
  again`, and each mirror probes its upstream's service index at startup and
  every `probe_interval_secs` (default 300, `0` off), so an outage is visible
  before a client needs the upstream. `/health` and `/health/ready` are
  unaffected by it.
- `yanuget admin` promotes, approves, enables, disables, pins, unpins or
  deletes a version through a running server's admin area, so a promotion
  can be scripted. On the server's machine it needs no arguments beyond the
  feed; elsewhere `--url` and the admin key (`YANUGET_ADMIN_KEY` or
  `--admin-key-file`).
- `yanuget config check` checks a configuration before the server starts with
  it: every value, the TLS certificate and key (that they parse, that the key
  belongs to the certificate, and that the certificate names the configured
  hosts), mirror CA bundles and promotion targets. It exits `1` on an error.
- A feed's keys can be set from the environment
  (`YANUGET_FEED_{NAME}_API_KEY`, `..._READ_API_KEY`, `..._ADMIN_API_KEY`,
  `..._MIRROR_PASSWORD`, …), and every key variable, global or per feed, can
  be read from a file named by the same variable with `_FILE` appended, such
  as a systemd credential.

### Changed

- An admin or gallery error answered to a request that asks for
  `application/json` (and not `text/html`) keeps its JSON body with the
  reason, instead of the HTML error page.

### Fixed

- Promoting a version looked like it did nothing: the admin page reloaded
  unchanged, and in a target feed with `requires_approval` the version sat
  pending there, invisible to clients. The package page now reports what a
  promote, copy or move did in the target feed, links to where a pending version
  is approved, and marks each version the `promotes_to` feed already holds
  instead of offering a Promote that would change nothing.
- The release workflow now signs the container image. It named the image
  `ghcr.io/thoscut/YANuget`, which cosign refuses because registry references
  are lowercase, so the 0.6.0 image was published and attested but not signed.
  The `cosign verify` command in SECURITY.md now matches the workflow identity
  as GitHub spells it (`thoscut/YANuget`), and says the signature starts with
  0.7.0.

## [0.6.0] — 2026-10-01

**Upgrading from 0.5.x needs attention.** This release follows a full review
(see [ROADMAP.md](ROADMAP.md)); several changes fail closed where 0.5 was
lenient:

- An unparseable `YANUGET_*` environment value, a zero rate-limit window, a
  half-configured TLS certificate/key pair, or mirror Basic and token auth set
  together now **stop startup** instead of being ignored. `YANUGET_HOST`
  accepts an IP address or `localhost`.
- With `base_url` set, a request for any other host is answered `421`; list
  further names in `allowed_hosts`.
- Listed `cors_allowed_origins` allow `GET`/`HEAD`/`OPTIONS` only, and a
  browser request marked `Sec-Fetch-Site: cross-site` cannot push, delete or
  change anything.
- Manifests are read as NuGet reads them, capped at 1 MiB; versions follow
  NuGet's rules (no leading `v`, no leading zeros in numeric pre-release
  parts, Int32 components, at most 64 characters). Symbol packages must match
  an assembly in the package they belong to, as on nuget.org.
- `yanuget migrate` overwrites only with `--overwrite`, no longer following the
  target feed's `allow_overwrite`.
- `scripts/Send-YanugetFile.ps1` takes the key as a `SecureString` or from
  `YANUGET_API_KEY`, and requires https unless `-AllowHttp` is given.
- The database is migrated on first start, to schema version 7: pre-release
  keys stored before 0.5.0 are lower-cased, a search index is built, the
  unused `packages` columns are dropped, and memberships, tags, attached-file
  rows and symbol mappings get foreign keys to their version. That rebuilds
  `packages` and four child tables once, which takes a while on a large
  database. **Back the database up first**: afterwards older releases refuse
  to open it, and restoring the backup is the only way back. Rows that point at
  a version which no longer exists are counted in the log and removed; their
  blobs and PDBs stay on disk, unserved.
- The container image runs `yanuget healthcheck` and no longer contains
  `curl`.

### Added

- The gallery list can be sorted by downloads (still the default), name, or
  most recently updated, from links above the list. Paging, the page-size form
  and a new search keep the order; the default stays out of the URL, so existing
  bookmarks mean what they meant.
- The admin page acts on several versions at once: tick them (or all of them)
  and enable, disable, approve, delete — or, with more than one feed, **copy**
  or **move** them to another feed. A move keeps each version's listed and
  enabled state and never touches its files, since the other feed then holds
  them. Every version is checked before anything changes, and the target feed's
  approval gate and license policy apply as for a push. Copying or moving into
  a feed takes credentials valid for that feed too, except into this feed's
  `promotes_to` target.
- A package's gallery page links to its admin page ("Manage versions"), and the
  header links to the admin area, whenever one is configured. Without one, the
  settings page says which setting turns it on.
- The server's version is shown in every page's footer and on the settings
  page. The stats page's lists show each package's version.
- The gallery filters by tag: every tag shown is a link to `/packages?tag=…`,
  which narrows the list — and a search — to packages carrying it,
  case-insensitively, and keeps the tag across paging, the page-size form and
  a new search. `/tags` lists every tag of the feed's visible packages
  alphabetically, set larger the more packages use it, with the count written
  out; the landing page offers the twelve most used. Tags are indexed in a new
  `package_tags` table, filled for existing databases once on startup.
- A package page links its `.nupkg` ("Download .nupkg"), and the admin page
  links each servable version's, both from the flat-container endpoint clients
  restore from.
- A feed can no longer be named `tags`.
- Versions can be **pinned** in the admin area, one at a time or as a
  selection. Retention never deletes a pinned version, and a pin does not use up
  one of the "newest N" the rules keep. A pin survives an overwriting push and a
  move to another feed; it does not stop an explicit delete, whose confirmation
  says the version is pinned. Stored in a new `feed_packages.pinned` column,
  added to existing databases on startup.
- `/admin/retention` shows the feed's retention rules as configured, what the
  last cleanup did, and every version the next one would delete, with the
  reason ("beyond the newest 5 stable versions", "older than 90 days") and the
  space it frees. Its button deletes exactly that list: it sends a fingerprint
  of the plan it showed, and the server recomputes the plan and deletes only if
  it still matches, so a push between looking and clicking cannot widen what is
  deleted. A cleanup and the scheduled sweep never run at once. The admin
  package page marks the versions the next cleanup would delete.
- **Attached files**: large files (`.wim` and other disk images, archives)
  attached to a package version, for its install script to fetch.
  - Served at `/files/{id}/{version}/{name}` for resumable clients: `HEAD`,
    single ranges, `If-Range`, a strong `ETag` (the SHA-256), `Last-Modified`,
    `Repr-Digest`, and always as a download (`octet-stream`, `attachment`,
    `default-src 'none'`). Verified with BITS (including a suspended and
    resumed job), `Invoke-WebRequest -Resume` and `curl -C -`.
  - Uploaded with the push key in one `PUT` (optionally checked against
    `X-Checksum-SHA256`), or resumably over tus 1.0.0 at `/api/v2/uploads`
    (creation, expiration, termination; stock clients work, and a resume also
    works across a server restart). `scripts/Send-YanugetFile.ps1` uploads
    resumably from PowerShell 7. A feed without a push key refuses files.
  - Or dropped over SSH into `[files].inbox_dir` with a `sha256sum` checksum
    file; the importer opens each file once, without following links, copies
    and verifies it through that handle into server-owned staging, attaches
    it, and explains a failure in a `.error` file next to it. Symbolic links,
    hard-linked files and anything but a regular file are refused wherever the
    upload account could plant them — the file, its checksum file, its
    directories and the `.error` report — so the account cannot make the
    server read or write outside the inbox. The copy needs as much free space
    again on the store's volume while it runs. YANuget runs no SSH server of
    its own.
  - Stored once per content under `.blobs/sha256/`, so versions that attach
    the same image share its bytes; a file goes with its version when it is
    deleted, pruned or moved, and its blob when nothing references it any
    more. File names are held to `A-Z a-z 0-9 . _ -` with an allowed
    extension, and never become part of a server path.
  - The package page lists a version's files with their SHA-256 and the
    `chocolateyInstall.ps1` lines (BITS plus `Get-ChecksumValid`) that fetch
    and check them; the admin page lists, downloads and deletes them; the
    stats page counts them; the settings page shows the file limits.
  - Configured under `[files]`. A feed can no longer be named `files`.
- `reserved_id_prefixes` on a feed: ids under a reserved prefix (`Contoso.`
  covers `Contoso` and `Contoso.*`) can be pushed, mirrored or migrated only
  into that feed; every other feed answers `403`. Reservations may not
  overlap. An id and version are one namespace across all feeds, so this is
  how a feed keeps a low-trust feed or a public mirror from claiming its names.
- `allowed_hosts` (`YANUGET_ALLOWED_HOSTS`), `max_connections` (default 4096)
  and `rate_limit.max_failed_auth` (default 30 failed authentications per
  window and client).
- Mirror settings `proxy`, `ca_cert_path`, `download_timeout_secs` (default
  3600) and `refresh_secs` (default 600); `yanuget migrate` gained
  `--source-ca-cert`, `--source-password-file`, `--source-token-file` and the
  `YANUGET_SOURCE_USERNAME`/`_PASSWORD`/`_TOKEN`/`_HEADERS` environment
  variables, so credentials no longer have to appear on the command line.
- `yanuget healthcheck`, which the container's `HEALTHCHECK` now runs: it reads
  the same configuration as the server, so a port or `tls_enabled` set in the
  TOML file is honoured.
- The container image is published for `linux/amd64` and `linux/arm64`.
  Release archives, `SHA256SUMS` and the image carry signed build provenance,
  and the image is signed with cosign; SECURITY.md explains how to verify
  them.
- An orphan sweep, at startup and daily, removes package data no feed
  references any more.

### Changed

- The gallery has a design of its own instead of a copy of GitHub's colours: a
  package page is laid out as a shipping label, lists as ruled manifests, and
  its one accent colour is kept for the primary action. It follows the
  browser's light or dark preference as before, and still loads nothing from
  outside the server.
- The gallery's typeface is Atkinson Hyperlegible Next (SIL Open Font License
  1.1), embedded in the binary (34 KB) and served from
  `/_assets/fonts/…woff2` with an immutable cache. The gallery's
  Content-Security-Policy gained `font-src 'self'`.
- The embedded documentation at `/docs` wears the same look: Material's
  palette remapped onto the gallery's colours in `docs/stylesheets/extra.css`,
  the gallery's font (loaded from the server, with the system fonts as the
  fallback when the site is opened any other way), and the taped-box mark as
  its logo and favicon. It follows the browser's light or dark preference, with
  Material's switch to override it. The theme's `custom_dir` is the new
  top-level `overrides/`, which the Dockerfile now copies into the docs build.
- The README's screenshots and walkthrough GIFs are recaptured from the new
  design, and `scripts/media/capture.mjs` clicks the gallery's new list markup
  (`.pkg h2 a`) — with the old selector the capture, and so the media workflow,
  would have failed.
- A feed can no longer be named `_assets`: that is where the font is served.
- `web::FeedMeta` carries the feed's admin key and has a
  `FeedMeta::from_resolved` constructor.
- Downloads now carry `Last-Modified` (the publish time) and honour `If-Range`,
  so a resuming client — BITS compares both between the requests of one
  transfer — never splices bytes of two different builds together: a resume
  whose validator no longer matches gets the whole current file. A download is
  counted once per transfer, for a `GET` of the whole file or of a range from
  its first byte, rather than once per ranged request and `HEAD`.
- An upload is aborted (`408`) once no byte has arrived for
  `upload_idle_timeout_secs` (default 300). Only silence counts; a slow but
  moving transfer is never cut off. Nothing timed a request body out before, so
  a stalled client held its connection and temp file open indefinitely.
- An upload is refused (`507`) when it would leave less than
  `min_free_disk_bytes` (default 2 GiB) free on the storage volume, checked
  against the declared size when the client sends one.
- A package keeps at most 64 tags of at most 64 characters, de-duplicated
  case-insensitively, and a gallery row shows at most 32. Nothing bounded the
  field but the 16 MiB manifest cap, so one push could put millions of tags on
  every page and search result.
- Retention ranks and protects only versions clients can restore: pending and
  disabled versions are neither counted towards `keep_latest_*` nor pruned.
  Unlisted versions still count, since they restore by exact version.
- An overwriting push keeps the version's listed, enabled and pinned state, its
  download count and its attached files, and sends new content back to
  approval in a gated feed. Copy and promote carry the source's listed,
  enabled and pending state.
- Search uses an SQLite FTS5 trigram index (still a case-insensitive substring
  match). `q` is cut to 256 characters, and only the first 4000 characters of a
  description are searched. The database runs with `synchronous = FULL`.
- Registration and search show versions as published (original casing and
  build metadata); embedded icons get an `iconUrl` served by the feed when the
  web UI is on, and license expressions a `licenses.nuget.org` `licenseUrl`.
  The standalone registration leaf has the shape the spec gives it.
- Downloads are counted only for `200`/`206` responses, off the request path.
- The read-through mirror fetches a requested version on a download miss even
  outside the newest-N cap, re-lists a package after `refresh_secs`, bounds a
  whole download by `download_timeout_secs` instead of the 30-second request
  timeout, caches unknown ids and a failing upstream negatively with backoff,
  and lets concurrent requests wait for a fetch in progress instead of
  answering `404`. A version deleted, pruned or moved out of a feed is recorded
  and never fetched back; pushing it again clears the record.
- `yanuget migrate` unions search and catalog, reports failed catalog pages and
  content mismatches as failures, keeps versions the source had unlisted
  unlisted, and stages each run in its own directory.
- Outbound TLS (mirror, migrate) trusts the system CA store as well as the
  bundled roots.
- The root feed index lists only feeds without a read key.
- The release workflow runs with least-privilege tokens, SHA-pinned actions, no
  caches and a protected `release` environment, and publishes to crates.io by
  trusted publishing. CI adds `cargo deny`, a weekly audit and tests at the
  MSRV. The docs and media toolchains install from hashed lock files. The
  image is built on Debian trixie with base images pinned by digest.
- Symbol packages for assemblies built without a PDB checksum (compilers
  older than Visual Studio 15.9) are refused, as on nuget.org.
- Only the manifest (and a declared readme or icon) is opened in a pushed
  archive, so an unreadable entry elsewhere no longer rejects the package.
- Every schema change is a numbered migration, run once in its own
  `BEGIN IMMEDIATE` transaction and recorded in `user_version`, so a changed
  index or trigger reaches existing databases instead of being kept by
  `IF NOT EXISTS`. A database newer than the running build is refused.
- Memberships, tags, attached files and symbol mappings are deleted with their
  version by foreign key; a symbol push racing a purge fails instead of leaving
  a mapping nothing owns.
- The web layer and the SQLite backend are split into modules by concern
  (`src/web/{protocol,publish,gallery,admin,…}.rs`, `src/web/ui/`,
  `src/database/sqlite/`), with no change in behaviour.
- A refused request now says why in its status line, where NuGet and
  Chocolatey print it: every client error's message is also sent as the HTTP/1
  reason phrase (printable ASCII, capped). A push of an id/version the feed
  already holds says what state it is in (unlisted, disabled, pending), which
  setting refuses the overwrite, and what to do instead, e.g. `409
  (octave.install 11.3.0 already exists in this feed (unlisted - which is all
  a delete does while hard_delete_enabled is off - and still downloadable),
  and overwriting is off (allow_overwrite = false). Push it as a new version,
  such as 11.3.0.20260930. Or delete it for good first.)` instead of `409
  (Conflict)`.
- A `DELETE` that only unlists (without `hard_delete_enabled`) says so in an
  `X-NuGet-Warning` header, since the client reports "deleted" either way.

### Removed

- The unused `packages` columns `listed`, `enabled`, `downloads` and
  `version_major` to `version_revision`, and two redundant indexes.

### Fixed

- An overwrite that had to be refused — another feed holds the version, with
  different bytes — no longer takes the version out of the feed it was pushed
  to. The feed's membership was removed before the check that refused the push.
- Storage path segments are refused when Windows would read them as something
  other than a file name: a `:` (a drive-relative path, which escaped the store
  when joined, or an NTFS alternate data stream), a device name such as `NUL`
  or `COM1.pdb`, a trailing dot or space, or a control character. A symbol file
  named `c:x.pdb` inside a `.snupkg` could otherwise be written outside the
  store on a Windows host.
- Retention no longer deletes approved versions in favour of pending ones: in
  a gated feed with `prune_on_push`, pushing new builds could delete every
  approved version before any was approved.
- Versions stored before 0.5.0 with a mixed-case pre-release label could not be
  downloaded, deleted, unlisted or pruned by exact version; they are migrated.
- An overwriting push is atomic: it stores the new payload first, swaps the
  rows in one transaction, and puts the previous build back if anything fails.
  A failed store no longer loses the version.
- A purge that failed part-way no longer strands a version whose payload is
  gone; the leftovers are replaced on the next push or removed by the sweep.
  Pins set while a cleanup runs are honoured.
- A client disconnecting no longer interrupts indexing, symbol indexing,
  attaches or mirror fetches half-way, and no longer leaks upload temp files.
  Store writes are atomic and synced, and a failed rename no longer falls back
  to copying over the live file.
- Deleting a shared attached-file blob can no longer race an attach of the same
  bytes to another version, and a retried tus `PATCH` can no longer write into
  an upload that is being finished.
- Package ids that start with a Windows device name (`Aux.Core`, `Con.Utils`)
  are refused at push with a clear message, not at store time.
- Two processes opening the same database no longer race the schema
  migration.
- A 304 no longer counts as a download; `Range: bytes=5-3` is ignored as RFC
  9110 says; the `.nuspec` is streamed and, like the icon, has an `ETag`; an
  overwrite can no longer pair new bytes with an old `ETag`; the CORS layer's
  `Vary` is kept.
- Admin bulk enable, disable, approve, pin and unpin apply in one transaction.
- Graceful shutdown has a deadline on plain HTTP as it had on TLS; a retention
  sweep stops between versions, and background tasks are awaited.
- A credentialed mirror whose upstream redirects downloads to a CDN works.
- `build.rs` no longer recompiles the crate on every build when `site/` is
  absent. `chacha20` moves off the yanked 0.10.1.
- Documentation: the trusted-proxy default, the Compose example, the nginx
  client-address headers, consistent `base_url` advice, backups (ordering,
  `tls/`, the full layout), the upload idle timeout, the feeds table, and the
  systemd unit's `AF_UNIX`.
- Versions follow NuGet's rules for new input: no leading `v`, no leading
  zeros in numeric pre-release parts, components up to Int32, validated build
  metadata, at most 64 characters. `1.0.0-01` and `1.0.0-1` can no longer
  become two versions. Versions already stored stay readable under the rules
  they were stored with.
- An embedded readme or icon over 1 MiB is refused with a clear error instead
  of being stored cut off (possibly mid-UTF-8) and still marked present.
- Symbol pushes take the version lock and are all-or-nothing.
- Autocomplete's `prerelease` defaults to `false`; search `totalDownloads`
  counts every version; dependency-group `@id`s are percent-encoded.
- An inbox import is refused, like a push, when it would leave less than
  `min_free_disk_bytes` free.
- A database created by the first multi-feed build failed to migrate (its
  `feed_packages` lacked `downloads`).

### Security

- Read-gated content is served `private` with `Vary: Authorization,
  X-NuGet-ApiKey` instead of `public`, so a shared cache cannot hand it to
  anyone; `immutable` is sent only while overwrite is off.
- Behind a trusted proxy the rate limiter keys on the rightmost untrusted
  `X-Forwarded-For` hop rather than the client-chosen leftmost; IPv6 clients
  are counted per /64; failed authentications have their own budget; keys
  under 32 characters draw a warning. `X-Forwarded-Proto` is honoured only for
  `http`/`https`.
- Requests for a host other than `base_url`'s (or `allowed_hosts`) are refused,
  which stops DNS rebinding from reaching an intranet feed through a browser.
- Admin CSRF tokens are HMAC-signed with a per-process secret and expire after
  12 hours; admin pages are `no-store`; key comparison no longer depends on the
  key's length; read and admin keys are trimmed like push keys.
- Package ids in URLs are validated before any lookup, and ids are case-folded
  as ASCII in the database, matching storage and the version lock.
- Header-read timeout and a connection cap; the plain index page escapes its
  URL.
- `/settings` shows only the scheme, host and port of an upstream, and `Debug`
  output of configuration and credentials is redacted, as are upstream URLs in
  logs and errors.
- The mirror checks the addresses every host name resolves to, on every
  connection and redirect (not only literal IPs), refuses more reserved and
  embedded-IPv4 ranges and `localhost.`, and ignores `HTTP(S)_PROXY` unless
  `mirror.proxy` is set. Upstream credentials go only to the upstream's own
  scheme, host and port; redirects are checked hop by hop and `https` → `http`
  is refused. Mirror and migrate downloads respect `min_free_disk_bytes`.
- The license policy normalises SPDX ids (`+`, `-only`/`-or-later`, deprecated
  ids) on both sides, so `GPL-2.0+` no longer passes a `GPL-2.0` deny rule, and
  an allow list accepts only known SPDX exceptions after `WITH`.
- Different content under an id and version the server already stores is
  reported as a failure (`409`) rather than skipped as a race.
- Symbol packages are verified against the version they belong to, as on
  nuget.org: each Portable PDB must match the CodeView entry and PDB checksum
  of the `.dll`/`.exe` beside it in the stored package. A symbol key is claimed
  once, under a lock, and stored bytes are never replaced by different ones, so
  an identical copy of a package pushed to another feed can no longer replace
  the PDBs the first feed serves, and nobody can claim a key before its owner.
- The manifest is read the way NuGet's reader reads it: fields only as direct
  children of `<metadata>`, in its namespace, case-sensitively. Manifests NuGet
  could read differently are refused — repeated `id`, `version`, `license` and
  similar fields, elements inside a text field, dependencies outside
  `metadata/dependencies`, a DOCTYPE or an undeclared prefix — so the feed can
  no longer index an identity, dependencies or a license other than the one a
  client sees.
- A crafted manifest can no longer cost CPU out of proportion to its size: at
  most 64 attributes per element, manifests capped at 1 MiB (was 16 MiB), and
  parsing moved off the async runtime.
- Symbol pushes stream PDBs to disk instead of holding up to 512 MiB in memory,
  and an oversized PDB is refused rather than stored cut off.
- A ZIP whose central directory is inconsistent — disagreeing entry counts,
  ZIP64 records, extra or duplicate records — or that has two root manifests is
  refused; an archive may hold at most 100 000 entries.

## [0.5.1] — 2026-09-24

### Added

- The gallery pager can go to a page by number and change how many packages a
  page shows: 20, 50, 100, or the configured `gallery_page_size`. Both are plain
  GET forms, so they work without JavaScript. After a size change the page shown
  is the one that holds the package that was first on screen, because `page`
  wins over `skip` and any offset now snaps to the start of its page. Later
  pages carry their number in the page title, the size choice stays on offer
  when everything fits on one page, and paging keeps `prerelease` and
  `packageType` filters as well as the search.

### Changed

- `base64` 0.22 → 0.23, `toml` 0.8 → 1.1 and `tower-http` 0.6 → 0.7. All three
  are majors; none needed a source change. `toml` 1.x replaces `toml_edit` with
  the smaller `toml_parser`/`toml_writer` pair.
- The `fs` and `limit` features of `tower-http` are no longer requested. Nothing
  in the crate used `ServeDir` or `RequestBodyLimitLayer` — the documentation is
  served from `rust-embed` and the upload limit is enforced while streaming — so
  they only added compile time.
- The SQLite queries are assembled at compile time rather than with `format!` on
  every request. Ten statements on the search, autocomplete and lookup paths were
  building the same string on each call; they are now `concat!`ed constants. The
  three places that genuinely must interpolate a name — `PRAGMA table_info` and
  `ALTER TABLE` in the migration, and the `IN (?…)` placeholder list — take
  `&'static str` or generated placeholders only, never caller data.
- `yanuget migrate` exits non-zero when any version failed to migrate, not only
  when nothing got through. A partial copy used to exit 0, so a script gating on
  the exit code read it as finished. Re-running retries only the failures.

### Fixed

- The Copy buttons showed on feeds served over plain HTTP, and without
  JavaScript, where they could not copy anything (browsers withhold the
  clipboard API outside a secure context). They now appear only where they
  work, each names its command for screen readers, and a copy is announced
  through a status region.
- The stats page set its six tiles in as many columns as fit (five and an
  orphan on a desktop) and its two lists in the package page's `1fr 340px`
  split. Tiles are now in rows of three (two on a phone) and the lists share
  the width evenly.
- Install commands wrapped after any hyphen, so `--version` could end one line
  as `--` and start the next as `version`. Each flag now stays on one line with
  its value; the URL still wraps, and the copied text is unchanged.
- The stats, settings, package and first-run pages went from `<h1>` straight to
  `<h3>`; every section heading is now an `<h2>`, and the package page's client
  labels sit under a new "Install" heading. Counts of one read "1 download" and
  "1 version". Links in running text and the footer are underlined, not told
  apart by colour alone. The install and first-run labels are no longer set in
  capitals, the first-run steps are an ordered list, the settings labels get a
  wider column, and a phone gets a little more width for content. Gallery
  cards now show how many versions a package has.
- The package page kept its version list out of reach. The sticky install card
  (over 500 px tall) covered Info and Versions while scrolling, and on a phone
  the list came only after the whole readme. The card no longer sticks, the
  sidebar reads Install, Versions, Info, and the readme is a grid item of its
  own that follows the sidebar on a narrow screen.
- Form controls rendered in the browser's own font (Arial on Windows) and
  with borders of 1.4–1.6:1 against the page. They now use the page font and
  a `--ctl` border token (3:1 or more in both themes); the dark theme's button
  hover colour was darkened to keep white text readable.
- A search paged past its last page said "No packages match", although it had
  matches. It now says there is nothing on that page and links to the last page
  and the first, keeping the search and the page size.
- The gallery answered an empty or mistyped `?skip=`, `?take=`, `?page=` or
  `?prerelease=` with a 400 page. Its query string is now read leniently: a value
  that does not parse means the default. The 400 page's advice now reads "Check
  the address for a typo."
- `yanuget migrate` found only the first 100 packages on a BaGetter source.
  BaGetter reports the number of results on the current page as `totalHits`,
  and discovery stopped once `skip` passed it. Discovery now pages until the
  source returns an empty page, advances by the results actually received (a
  source may return fewer than `take` asked for), and stops early only when a
  page repeats ids it has already seen.
- `yanuget migrate` failed every package the source could not send within
  `--timeout-secs`, because the timeout covered the whole download: at ~2 MiB/s
  and the default 60 s, anything past ~120 MB. The failure read "error decoding
  response body". A migration download is now bounded only by how long the
  source goes silent (connect and read timeouts). Listing requests keep a total
  deadline, and so do read-through mirror downloads, which an anonymous request
  can start.

## [0.5.0] — 2026-08-11

The first release with a changelog. Versions 0.1.0 to 0.4.0 predate it; what
follows describes the server as it stands, not only what changed since 0.4.0,
because there is no earlier entry to read it against.

**Upgrading from 0.4.0 or earlier needs attention.** Three defaults changed to
fail closed, and a deployment relying on the old ones will behave differently:

- `trusted_proxies` is now empty rather than trusting private ranges, so
  `X-Forwarded-*` is ignored unless you list your proxy. **Behind a reverse
  proxy, set `trusted_proxies` — or better, set `base_url`** — or the URLs
  handed to clients will be derived from the `Host` header alone.
- CORS headers are no longer sent unless `cors_allowed_origins` lists an
  origin. Browser tooling that read the feed cross-origin will need listing.
- The rate limit rose from 1000 to 10 000 requests/minute per IP.

The on-disk layout and the database are unchanged, and no migration is needed.

### Added

**NuGet v3 server**

- Service index, flat container, registration (index, pages and leaves — served
  as separate SemVer1 and SemVer2 hives), search, and autocomplete for both
  package ids and versions.
- Push (`PUT /api/v2/package`), delete/unlist (`DELETE`) and relist (`POST`),
  accepting both `multipart/form-data` and raw request bodies.
- Configurable overwrite behaviour: `false`, `true` or `prerelease-only`; hard
  delete is opt-in, and `DELETE` unlists by default.
- API-key authentication with multiple accepted keys, an optional separate
  read key, and a per-IP rate limiter.
- Verified against the real `dotnet` CLI end to end — pack, push, restore,
  build and run — in CI, not only against an HTTP client library.

**Large packages without large memory**

- Uploads stream chunk-by-chunk to a temp file while SHA-512 is computed
  incrementally, so nothing is buffered and the payload is never re-read.
- The `.nuspec` is read by seeking to the ZIP central directory, so a 25 GB
  `.nupkg` is touched in two small reads rather than scanned end to end.
- The finished temp file is atomically renamed into the store.
- Downloads stream from disk with `Range` support, so multi-gigabyte restores
  are resumable and never buffered.
- All sizes are `u64`/`i64` end to end; nothing truncates at the 4 GB boundary.
- Measured on a 5 GiB package: ≈16 MB RSS at peak for push and download alike,
  and ≈15 MB with six concurrent 5 GiB downloads in flight.

**Feeds and distribution**

- Multiple feeds in one server, each mounted under `/{name}`, with a feed index
  at `/`. Payload and metadata are stored once and referenced by per-feed
  membership, so a version in five feeds costs one copy on disk.
- Approval gates (`requires_approval`) and release-ring promotion
  (`promotes_to`) for staged rollouts.
- Upstream mirroring: a read-through cache of any NuGet v3 feed, with optional
  Basic/Bearer/custom-header upstream authentication.
- `yanuget migrate`: bulk import of every package from another server, with
  live progress, ETA and transfer rate. Idempotent and resumable.
- Offline license policy per feed, evaluating SPDX `licenseExpression` (or the
  legacy `licenseUrl`) against allow/deny lists with `warn` or `block`.
- Opt-in retention policies that prune old versions by count and age while
  always keeping the newest stable version.

**Symbols**

- `.snupkg` ingest at `PUT /api/v2/symbol`, extracting every Portable PDB and
  indexing it by its SSQP key, served at the path the .NET debugger requests.
- Native (Windows) PDBs are stored but not indexed.

**Web and operations**

- A dependency-free HTML gallery at `/`: package list with search, per-package
  detail pages with readme and install commands for Chocolatey / `dotnet` /
  `nuget.exe`, embedded package icons, a statistics page and a read-only
  settings overview that never reveals secrets. No external resources are
  loaded, so it works on an air-gapped network, and the palette follows the
  browser's light or dark preference.
- An empty feed answers with the three commands that fill it — add source,
  push, restore — already carrying this server's own service-index URL, rather
  than with "no packages".
- A startup summary listing the gallery, service index and documentation URLs,
  the configured feeds and the data directory, with a wildcard bind shown as a
  URL a client will actually accept.
- An `/admin` area (HTTP Basic) to disable, re-enable, delete, approve and
  promote individual versions.
- The full MkDocs documentation site, embedded in the binary and served offline
  at `/docs`.
- `GET /health` (readiness — probes the database) and `GET /health/live`.
- TLS on by default, with a self-signed certificate generated and cached on
  first start; supply `tls_cert_path`/`tls_key_path` for a real one, or set
  `tls_enabled = false` to run behind a terminating proxy.
- Layered configuration: built-in defaults → TOML file → `YANUGET_*`
  environment variables. Unknown keys are rejected rather than ignored, so a
  typo in a config file is reported instead of silently doing nothing.

### Security

The threat this release is most concerned with is not the server being
compromised but the server becoming a hazard to the clients that restore from
it. The following are properties of this release, not fixes to a shipped one:

**The defaults fail closed.** Each of these is the safe answer rather than the
convenient one, because the convenient one is what an unconfigured deployment
gets:

- `X-Forwarded-*` and `Forwarded` are honoured only from peers listed in
  `trusted_proxies`, which is **empty by default**. Trusting private ranges
  would cover reverse proxies, but the common deployment is an internal feed on
  a LAN with no proxy — where every client machine is in those ranges and could
  rotate `X-Forwarded-For` to evade the rate limiter, or steer the absolute
  URLs a restoring client is handed.
- **No CORS headers** unless `cors_allowed_origins` lists an origin. CORS
  constrains browsers and nothing else, so a permissive default would buy
  clients nothing while letting any page a user with network reach visits read
  a private feed's whole inventory.
- The rate limit is on at 10 000 requests/minute per IP — above what a large
  restore needs (a few hundred packages behind one NAT address), because NuGet
  treats `429` as terminal and neither retries nor honours `Retry-After`.

Beyond the defaults:

- Mirrored packages are verified to be the package that was requested — id,
  version and hash — before being published locally under a trusted name. A
  version already held by another feed with a different hash is rejected.
- Mirror upstreams are checked for scheme and private-address targets on
  **every redirect hop, not just the first**, and DNS names are resolved before
  being classified. Cross-host redirects are refused when credentials are
  attached. Downloads are size-bounded (2 GiB unless configured) and one
  read-through miss has a 60-second budget, so an anonymous read cannot hold a
  connection open fetching fifty packages.
- A symbol package cannot claim a symbol key another package already owns. Both
  halves of an SSQP key come from the upload, so without that check any push
  credential could repoint another feed's symbols at itself and serve its own
  PDB to someone debugging the victim.
- A version's identity is case-insensitive in its pre-release label, matching
  what NuGet clients assume — so `1.0.0-Beta` and `1.0.0-beta` cannot become two
  database rows sharing one file, where one advertises a hash the served bytes
  no longer match.
- Archives with mismatched or duplicate central-directory entries (split-view
  ZIPs, where a validator and a consumer disagree about the contents) are
  refused.
- Package icons are content-sniffed and only raster formats are served; an
  "icon" that is really an SVG — a script-bearing document — is refused rather
  than handed to a browser.
- Gallery pages ship a Content-Security-Policy whose inline script and style
  are pinned by SHA-256 hash; admin actions require a CSRF token derived from
  the admin key; responses carry `nosniff`, `X-Frame-Options: DENY`, a
  `Referrer-Policy`, `Vary` on the headers that select the generated URLs, and
  HSTS when serving TLS.
- Downloads are conditional and immutably cacheable (`ETag` and `304`), and
  `Content-Disposition` filenames are sanitised.
- Manifest parsing is bounded in depth and element count — every element,
  including the ones with their own handling — so a small, highly compressible
  manifest cannot cost minutes of CPU on an async worker. Symbol packages are
  bounded in entry count and total extracted bytes, and are read in one pass
  rather than one pass per entry.
- The stored `.nuspec` is served as an attachment with `default-src 'none'` and
  `nosniff`, so a manifest carrying an XSLT processing instruction cannot
  execute script in the feed's own origin.
- Error responses do not leak internal detail.
- Symbol downloads require read authorisation and resolve to a package the
  requester is allowed to see.

[Unreleased]: https://github.com/thoscut/yanuget/compare/v0.10.0...HEAD
[0.10.0]: https://github.com/thoscut/yanuget/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/thoscut/yanuget/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/thoscut/yanuget/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/thoscut/yanuget/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/thoscut/yanuget/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/thoscut/yanuget/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/thoscut/yanuget/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/thoscut/yanuget/releases/tag/v0.4.0
