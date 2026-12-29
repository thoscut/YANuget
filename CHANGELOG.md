# Changelog

All notable changes to YANuget are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

While the major version is `0`, the minor version is bumped for breaking changes
to the configuration file, the CLI or the on-disk layout, and the patch version
for everything else. The NuGet v3 endpoints are a published protocol and are not
expected to change incompatibly at any version.

## [Unreleased]

**Upgrading** from 0.10.0. There is no schema change, and no setting is renamed
or removed. Before the restart, check:

1. **Blank keys in the file stop the server.** A key that is set but empty
   (`read_api_key = ""`, what a template writes for an empty value) is an
   error, as a blank `YANUGET_*` key variable already was. Before, it read as
   no key, so a read-gated feed was served to anyone. Remove the line, or give
   it a key.
2. **Large resumable uploads.** The new `files.max_upload_space_percent`
   (default `80`) caps the share of the free space above `min_free_disk_bytes`
   that the uploads of one push key's feeds may hold together. A resumable
   (tus) upload larger than that share is refused with `507` at its `POST`
   (with 120 GiB free: one over 94.4 GiB), and a push beside other uploads of
   the same key can see `507` where 0.10.0 took it. Such a file still goes in
   one `PUT` or through the SSH inbox; `100` restores the old behaviour. See
   *Free space* in `docs/large-packages.md`.
3. **A reverse proxy with a Basic login of its own** (nginx passes its password
   on by default): a wrong admin key at the file and upload endpoints now
   counts against `rate_limit.max_failed_auth`, so the proxy's password does
   too. List the proxy in `trusted_proxies`, or one client retrying locks every
   client out with `429`. A proxy that passes only the headers it knows has to
   let `X-YANuget-Admin-Key` through.
4. **`enable_web_ui = false`** no longer removes the admin area.
5. **Retention**: the first scheduled sweep runs 15 minutes after startup, not
   at startup.
6. **HTTP/2**: one connection carries at most 32 requests at once (200 before);
   further ones wait.
7. **Packages** whose entry names differ only in percent-encoding, or whose
   root `.nuspec` is one only before or after decoding, are refused, on a push
   and in a mirror alike.
8. **Building from source** needs Rust 1.94.
9. **Code that uses `yanuget` as a library**: see *Library* under *Changed*.
10. **Stricter configuration.** `base_url` must be an absolute `http(s)://` URL
    without query, fragment or credentials; `mirror.upstream` and
    `mirror.proxy` must be `http(s)://`; `retention.max_age_days = 0` is an
    error (it deleted every unpinned version). Run `yanuget config check`
    before the restart.
11. **`restore --force`** lists the versions the backup lacks and asks; a
    script without a terminal needs `--yes`.
12. **Answers and redirects.** A `429` names its cause in the status line, and
    browsers get an HTML page; `Retry-After` is the time left, not the whole
    window. The one-version admin actions redirect to
    `…?done={action}&v={version}`: scripts compare the `Location` path only.

### Security

- Blank keys in the configuration file (`api_key`, `api_keys`,
  `read_api_key`, `preview_api_key`, `admin_api_key`, globally and per feed)
  are an error instead of no key; a blank `read_api_key` left a gated feed
  open. (`T-1`, `T-4`)
- The admin page's file delete counts a wrong `X-YANuget-Admin-Key` against
  `rate_limit.max_failed_auth`, like the file endpoints. (`T-3`)
- At the file and upload endpoints, each wrong admin key counts as a failed
  sign-in, a request offering more admin keys than it could need is refused
  with `400`, and the `403` no longer tells which feeds' keys were right.
  (`SEC-51`, `SEC-55`)
- `yanuget backup` no longer writes through links in the backup directory: a
  link at the manifest's temp name could overwrite the live database.
  (`SEC-54`)
- `yanuget backup` removes any `-wal`, `-shm` or `-journal` next to the
  snapshot before it opens it, so a planted log is not replayed. (`DEP-17`)
- One push key can no longer promise the whole volume to resumable uploads that
  never arrive or trickle: a `PATCH` renews the space it holds only in
  proportion to the bytes it brings, and `files.max_upload_space_percent`
  caps a push-key group's share. (`SEC-41`, `SEC-48`)
- Packages whose entry names collide once percent-decoded, or whose root
  `.nuspec` differs before and after decoding, are refused, because the client
  would extract or read something else than the server checked. The
  internalizer finds Chocolatey scripts under such names too, and its prelude
  stops when a download helper is not Chocolatey's own. (`SEC-42`, `SEC-43`,
  `SEC-50`)
- One HTTP/2 connection may have at most 32 open requests. (`SEC-49`, partly)
- RUSTSEC-2026-0459 is fixed: sqlx 0.9 brings a bundled SQLite 3.54, and
  `cargo audit` no longer ignores the advisory. (`DEP-14`)
- `serde_json` 1.0.157 (RUSTSEC-2026-0649, -0650, -0659), `url` 2.5.9
  (RUSTSEC-2026-0592); yanked `serde` and `pin-project-lite` releases
  replaced. `chrono` (unmaintained, RUSTSEC-2026-0543) is replaced by `jiff`,
  and `rsa` (RUSTSEC-2023-0071) is no longer in the build.

### Fixed

- The failed-sign-in lockout logged its line only when two failures raced; the
  request that spends the budget logs it now, once, with the address.
  (`T1-1`, `P1-2`)
- The startup banner printed `/v3/index.json`, a `404` with `[[feeds]]`; it
  lists each feed's service index (with `base_url`), and the root `404` names
  them. (`T1-2`, `P1-4`)
- The first-run page still showed `dotnet restore` and "API key"; it follows
  the quick start, and a test keeps the two equal. (`L1-1`)
- Startup errors about TLS files, the mirror client and the inbox read
  "configuration error". (`T1-5`)
- A port in use says which address and setting; the log has no colour codes
  outside a terminal or with `NO_COLOR`. (`D1-7`, `L1-6`, `D1-8`)
- Narrow screens: no overflow at 320 px, long ids break after dots, the
  selected version has a visible mark. (`D1-1`, `D1-10`, `D1-11`)

- `enable_web_ui = false` removed `/admin`, so nothing could be approved. (`T-2`)
- A selection naming one version twice (`1.0`, `1.0.0`) failed with `404`. (`T-6`)
- `yanuget admin` took any redirect for success. (`T-7`)
- `--config` and the `yanuget admin` options work after the sub-command too.
  (`T-8`, `D-5`)
- The startup warning about short keys forgot the preview key. (`T-9`)
- A fresh database logged nine needless "database migrated" lines. (`D-9`)
- `Send-YanugetFile.ps1` can attach files to an approved version
  (`-AdminKey`).
- `yanuget migrate` indexes an unlisted source version as unlisted in one
  write, and holds all its downloads to one space guard. (`COR-44`, `MNT-29`)
- Files of a version approved in two feeds with different admin keys can be
  changed again (further keys in `X-YANuget-Admin-Key`). (`COR-45`)
- `yanuget backup` no longer deletes the last copy of a file the live store
  lost, and hashes the copies it keeps. (`COR-46`, `COR-54`)
- A symbol shared by two versions survives the delete of the first, and
  deleting a version with symbols no longer re-reads every other version's
  PDBs. (`COR-47`, `COR-52`, `COR-53`, `PERF-22`, `MNT-38`)
- A mirror refresh downloads a version the upstream lists twice only once.
  (`COR-48`)
- yanuget-internalize: errors name their cause and the package, once.
  (`MNT-30`, `MNT-33`)

### Added

- *List again* for unlisted versions in the admin area and as
  `yanuget admin relist`; a *Disabled* filter and badges on the dashboard; a
  status notice after each admin action. (`D1-3` to `D1-5`)
- `restore --force` lists what it takes away and asks (`--yes` to skip).
  (`P1-7`)
- `config check` and startup warn when one key holds two roles (admin and
  push, admin and read, read and push), about `keep_latest_* = 0`, and once
  about `prune_on_push` while previewing. (`T1-3`, `P1-1`, `T1-9`)
- A warning, once, when an untrusted peer sends `X-Forwarded-*`. (`T1-6`)
- Builds that are not from a release tag show their commit in `--version` and
  the banner (`0.10.0+48e5910`). (`K1-10`)
- The retention page says when the next cleanup runs. (`P1-6`)
- Docs: a scratch-folder quick start with `Contoso.Hello` and a clean-up box,
  plain HTTP for a try-out, Windows and `choco new`, two production variants,
  testing a backup; a "Running YANuget?" issue template. (`L1-2` to `L1-5`,
  `L1-7`, `L1-9`, `P1-8`, `K1-9`)

### Changed

- A `409` offers deleting for good only where that works; push warnings say
  where a pending version is approved and what a license flag means; the CLI
  says "already approved" instead of a false success and names the feed.
  (`P1-5`, `P1-10`, `P1-11`, `D1-12`)
- Refused connections at `max_connections` log the first with its address and
  then a count a minute; listener errors are logged again. (`T1-7`)
- "Push key" across the UI and log; admin row buttons carry their version in
  the accessible name. (`D1-9`, `D1-2`)
- A short global key is reported once, not per feed. (`P1-9`)
- CI: the macOS check is advisory, as hosted runners were often not acquired.
  (`K1-2`)
- A push answers `201` with an `X-NuGet-Warning` that `dotnet`, `nuget` and
  `choco` print when the version waits for approval, was flagged by the
  license policy, or `prune_on_push` removed older versions. (`P-2`)
- A lockout by `rate_limit.max_failed_auth` gets its own `429` message and one
  log line with the address. (`P-4`)
- Configuration errors read "configuration error: …". (`P-6`)
- Admin and settings pages: own colours for *pending*, *flagged* and
  *disabled*, buttons that stay in place, a visible focus ring, AA contrast,
  one *Approval* line. (`D-1` to `D-4`, `D-8`, `D-14`, `T-5`)
- `yanuget --help` says that without a command it runs the server. (`D-10`)
- Minimum supported Rust 1.94 (from 1.89), for sqlx 0.9. (`DEP-14`)
- The release archives carry `Send-YanugetFile.ps1`, and the release publishes
  only its own artifacts.
- Faster: the flat container, registration, mirror refresh, retention, the
  blob sweep and the upload share check read only what they need, in fewer
  queries; background loops no longer run missed ticks back to back.
  (`PERF-15` to `PERF-20`, `PERF-23`, `MNT-31`)
- Fewer dependencies: `Cargo.lock` lists 340 packages instead of 384. (`MNT-34`)
- Documentation: quick starts that build a package and restore it from a second
  project, certificate trust per system, the `NU1302` HTTP route, the
  failed-sign-in lockout, `base_url` with the port, the data lock, free space
  for uploads, and the advisories a release scan reports. (`L-1` to `L-3`,
  `L-12`, `K-10`, `DOC-28`, `DOC-31` to `DOC-34`, `DEP-24`)
- CI and tests: `cargo deny` and the SBOM run after a failed audit; the real
  binary is tested for the data lock, SIGTERM and backup with a running server;
  tests ignore the caller's `YANUGET_*`, `RUST_LOG` and proxy variables.
  (`TEST-17`, `TEST-18`, `TEST-21` to `TEST-30`)
- **Library** (code that uses `yanuget` as a crate):
  - `database::PackageDatabase` has nine new required methods
    (`version_keys`, `find_versions_in`, `held_versions`,
    `tombstoned_versions`, `feed_upload_bytes`, `retention_versions`,
    `referenced_blobs`, `hand_over_symbol`, `stored_versions`), and
    `set_upload_received` takes `held_since`.
  - `retention::Candidate` has `id` and `version` instead of `package`.
  - `migrate::MigrateOptions::min_free_disk_bytes` and
    `mirror::MirrorClient::set_min_free_disk_bytes` are gone; use
    `migrate::run_with_space` and `set_space`.
  - `config::FilesConfig::max_upload_space_percent` and
    `backup::BackupSummary::kept` are new fields; struct literals without `..`
    need them.
  - New, and compatible: `auth::ADMIN_KEY_HEADER`, `auth::offered_admin_keys`,
    `is_key` on the three auth types, `migrate::run_with_space`,
    `nuget::registration_is_paged`, `nuget::registration_index_paged`,
    `ratelimit::FailedAuth`, `retention::plan_for_rows`,
    `server::HTTP2_MAX_CONCURRENT_STREAMS`, `space::Share`, the `SpaceGuard`
    methods `check_with`, `share_pool` and `enforced`,
    `Reservation::counted_in` and `web::sweep_stale_uploads`.
  - From the review of 2026-12-29: `indexing::IndexOptions::delete_for_good`,
    `AdminFilter::Disabled`, new fields on `AdminPackageSummary`,
    `AdminOverview` and `ui::GalleryView`, a lifetime on `ui::DashboardView`,
    `admin_client::Action::Relist`; `config_check::short_key_roles` and
    `with_article` are replaced by `startup_warnings`; new `VERSION`,
    `backup::plan_restore`, `ratelimit::Spent`, `server::bind_error`.
  - `yanuget-pkg` (still 0.1.0) gains `nupkg::extracted_name` and
    `error::error_chain`; its `Error::Io` no longer prefixes `I/O error: `.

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
