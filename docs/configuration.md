# Configuration

YANuget reads configuration from three layers, each overriding the previous:

1. **Built-in defaults** (see below).
2. **A TOML file**, passed via `--config <path>` (or `YANUGET_CONFIG=<path>`).
3. **Environment variables** (`YANUGET_*`) — these win.

A fully commented template lives in
[`yanuget.example.toml`](https://github.com/thoscut/yanuget/blob/main/yanuget.example.toml).

## Options

| TOML key | Env var | Type | Default | Description |
| --- | --- | --- | --- | --- |
| `host` | `YANUGET_HOST` | IP | `0.0.0.0` | Interface to bind. |
| `port` | `YANUGET_PORT` | int | `5000` | TCP port. |
| `base_url` | `YANUGET_BASE_URL` | string | *(per-request)* | External base URL: an absolute `http://` or `https://` URL, optionally with a path, without query, fragment or credentials (anything else is refused at startup). Set it whenever you know the public address, and always behind a proxy. If unset, derived from `Host`, and from `X-Forwarded-*` only when the peer is in `trusted_proxies`. When set, requests for any other host get `421` (see [Host validation](#host-validation)). |
| `allowed_hosts` | `YANUGET_ALLOWED_HOSTS` | string[] | `[]` | Further host names the server answers to (env: comma-separated). `*` accepts any. |
| `cors_allowed_origins` | *(TOML only)* | string[] | `[]` | Browser origins allowed to read the server cross-origin, e.g. `["https://portal.example.com"]`, or `["*"]` for any. Empty sends no CORS headers at all. Read-only either way (`GET`, `HEAD`, `OPTIONS`); NuGet clients are not affected. `*` lets any page a user visits read the feed, so see the [security policy](https://github.com/thoscut/yanuget/blob/main/SECURITY.md#running-yanuget-safely) first. |
| `data_dir` | `YANUGET_DATA_DIR` | path | `./data` | Root for all data. |
| `storage_path` | `YANUGET_STORAGE_PATH` | path | `{data_dir}/packages` | Package store. |
| `database_path` | `YANUGET_DATABASE_PATH` | path | `{data_dir}/yanuget.db` | SQLite file. |
| `api_key` | `YANUGET_API_KEY` | string | *(none)* | The push/delete key. Unset (and no `api_keys`), anyone who can reach the server may push and delete. A blank value is an error. |
| `api_keys` | `YANUGET_API_KEYS` | string[] | `[]` | Additional accepted push/delete keys (env: comma-separated). Any of these or `api_key` authenticates. |
| `admin_api_key` | `YANUGET_ADMIN_API_KEY` | string | *(none)* | Protects `/admin` (Basic auth). Unset ⇒ admin area off. |
| `gallery_page_size` | `YANUGET_GALLERY_PAGE_SIZE` | int | `20` | Packages per gallery page (`?take=` overrides, up to 100 or this size, whichever is larger). |
| `max_package_size_bytes` | `YANUGET_MAX_PACKAGE_SIZE_BYTES` | int | *(unlimited)* | Upload cap; streamed either way. A push whose `Content-Length` is over it (allowing 64 KiB for multipart boundaries) is refused with `413` before anything is written or reserved. |
| `upload_idle_timeout_secs` | `YANUGET_UPLOAD_IDLE_TIMEOUT_SECS` | int | `300` | Abort an upload after this long without a byte arriving (`408`). Only silence counts; a slow transfer is never cut off. `0` waits forever. |
| `min_free_disk_bytes` | `YANUGET_MIN_FREE_DISK_BYTES` | int | `2147483648` (2 GiB) | Refuse an upload (`507`) that would leave less than this free on the storage volume. Checked against the declared size when there is one, counting the space promised to the uploads still in progress (what they declared and have not written yet, resumable ones included) as used, and again every 64 MiB while a body streams in, so an upload without a `Content-Length` is held to it too; a resumable upload is checked again on every `PATCH`. Mirror fetches and inbox imports are admitted the same way, against the upstream's `Content-Length` or the file's size: they reserve that space too, and see what uploads were promised. `yanuget migrate` admits its downloads the same way, through one guard for the whole run, which also counts what the resumable uploads of a server running beside it hold. `0` turns the check off. |
| `max_connections` | `YANUGET_MAX_CONNECTIONS` | int | `4096` | Concurrent connections accepted; one over the cap is closed at once. `0` is unlimited. |
| `allow_overwrite` | `YANUGET_ALLOW_OVERWRITE` | bool \| string | `false` | Re-push an existing version: `false`, `true`, `"prerelease-only"` (overwrite pre-releases only), or `"pending-only"` (replace a version only while it is pending in every feed that holds it; see below). |
| `hard_delete_enabled` | `YANUGET_HARD_DELETE_ENABLED` | bool | `false` | DELETE removes vs. unlists. |
| `tls_enabled` | `YANUGET_TLS_ENABLED` | bool | `true` | Serve HTTPS (self-signed fallback). |
| `tls_cert_path` | `YANUGET_TLS_CERT_PATH` | path | *(self-signed)* | PEM certificate (chain). |
| `tls_key_path` | `YANUGET_TLS_KEY_PATH` | path | *(self-signed)* | PEM private key. |
| `enable_symbol_server` | `YANUGET_ENABLE_SYMBOL_SERVER` | bool | `true` | Accept `.snupkg` and serve PDBs. |
| `enable_web_ui` | `YANUGET_ENABLE_WEB_UI` | bool | `true` | Serve the HTML gallery and the embedded `/docs` site. The admin area stays either way. |
| `primary_client` | `YANUGET_PRIMARY_CLIENT` | string | `choco` | Install command shown first (`choco`/`dotnet`/`nuget`). |

Environment variables are parsed as strictly as the TOML file, and a value that
does not parse stops the server at startup with the variable's name in the
error — it is never skipped or read as "off":

- Booleans accept `1`/`true`/`yes`/`on` and `0`/`false`/`no`/`off`
  (case-insensitive), and nothing else.
- Numbers are plain decimal integers: `10G`, `1e9`, `+5` and `-1` are errors.
  For a setting that is unset by default (`YANUGET_MAX_PACKAGE_SIZE_BYTES`,
  the retention limits), the empty string means unset.
- `YANUGET_HOST` is an IP address or `localhost` (the IPv4 loopback).
- `YANUGET_ALLOW_OVERWRITE` is `true`, `false`, `prerelease-only` or
  `pending-only` (or a boolean spelling).

A `tls_cert_path` without `tls_key_path`, or the reverse, is also an error
while TLS is on, rather than a silent fall-back to the self-signed
certificate.

Check a configuration without starting the server with
[`yanuget config check`](admin-cli.md#checking-a-configuration): it loads the
file and the environment exactly as the server does, and also opens the TLS
certificate and key and the mirror CA bundles.

### Keys from the environment or a file

Every key can be kept out of the TOML file, so `yanuget.toml` can be
world-readable, managed by Puppet or committed, while the keys come from a
secret store:

- **Global keys** are `YANUGET_API_KEY`, `YANUGET_API_KEYS`,
  `YANUGET_ADMIN_API_KEY` (above) and `YANUGET_MONITORING_TOKEN`.
- **A feed's keys** are `YANUGET_FEED_{NAME}_API_KEY`, `..._API_KEYS`,
  `..._READ_API_KEY`, `..._PREVIEW_API_KEY`, `..._ADMIN_API_KEY`, and for its mirror
  `..._MIRROR_PASSWORD` and `..._MIRROR_TOKEN`. `{NAME}` is the feed's name
  upper-cased, with `-` and `.` written as `_`: feed `stage` is
  `YANUGET_FEED_STAGE_API_KEY`, feed `pre-prod` is
  `YANUGET_FEED_PRE_PROD_API_KEY`. They override a feed the TOML declares;
  they do not add feeds. Two feeds whose names share a spelling (`pre-prod`
  and `pre.prod`) cannot be set this way: the server refuses to start rather
  than guess which one was meant.
- **Any of these read from a file** when `_FILE` is appended to its name:
  `YANUGET_FEED_STAGE_API_KEY_FILE=/run/credentials/yanuget.service/stage-push`
  reads the key from that file (without its trailing newline). A file for a
  key list holds one key per line, or comma-separated keys. Setting both the
  variable and its `_FILE` is an error, and so is a file that is missing or
  empty: an empty push key would otherwise open the feed to anyone.
- **A blank variable is an error**, not a removal: Compose writes `${UNSET}`
  as an empty string, and a blank `..._READ_API_KEY` would otherwise make a
  read-gated feed public. To drop a key the TOML file sets, take it out of
  the file; unset the variable to keep the file's key.

With systemd, `LoadCredential=` puts the files where only the service can
read them:

```ini
[Service]
LoadCredential=stage-push:/etc/yanuget/keys/stage-push
LoadCredential=admin:/etc/yanuget/keys/admin
Environment=YANUGET_FEED_STAGE_API_KEY_FILE=%d/stage-push
Environment=YANUGET_ADMIN_API_KEY_FILE=%d/admin
```

## Rate limiting

Per-client-IP request throttling under the `[rate_limit]` table. A fixed window
of `window_secs` allows at most `max_requests` requests per client IP; exceeding
it returns `429 Too Many Requests` with a `Retry-After` header. It is **on by
default**. The limit has to clear a *large restore*, not a typical request
rate: a few hundred packages means roughly three requests each, mostly in
parallel, and behind corporate NAT or a CI egress gateway every developer shares
one bucket. NuGet also treats `429` as terminal — it neither retries nor honours
`Retry-After` — so being throttled mid-restore fails the build outright. The
default is far above anything legitimate while still bounding online API-key
guessing. The client IP is the connection's peer address, unless that peer is
a trusted proxy (see [Trusted proxies](#trusted-proxies)): then
`X-Forwarded-For` is read **from the right**, skipping every hop that is itself
a trusted proxy, and the first address nobody vouched for is the client. The
leftmost entry is whatever the client sent — nginx's usual
`$proxy_add_x_forwarded_for` keeps it — so it never chooses the bucket.
`X-Real-IP` is used only when there is no `X-Forwarded-For`. IPv6 clients are
counted per /64, since that is what one subscriber is routinely handed.
Requests with no determinable IP are not throttled. For very high read
volume, raise the limit or disable it and rely on a reverse proxy.

Failed authentication has a separate, much smaller budget: a `401` to a
request that carried a credential (`X-NuGet-ApiKey` or `Authorization`) counts
against `max_failed_auth`, and once that is spent the client's credentialed
requests are answered `429` until the window rolls over, with `Retry-After`
set to the time left and a reason that says a correct key is refused too (a
browser gets a page saying the same). The request that spends the budget logs
`client locked out after too many failed sign-ins` with the address, once per
lockout. A `403` to a file or
upload request that offered an admin key (Basic password or
`X-YANuget-Admin-Key`) that is no feed's counts as a failed authentication
too. Behind a reverse proxy that asks for a Basic login of its own and passes
`Authorization` on (nginx does by default), that password is such a key on
every file or upload request refused with `403`; list the proxy in
[`trusted_proxies`](#trusted-proxies), or all its clients share one budget,
and one retrying in a loop locks the others out with `429`. A `401` to a request *without* credentials is the challenge a NuGet client waits for before it
sends its key, and is not counted. YANuget also warns at startup about any
push, read or admin key shorter than 32 characters: the limiter bounds online
guessing, a long random key makes it pointless.

| TOML key | Env var | Type | Default | Description |
| --- | --- | --- | --- | --- |
| `rate_limit.enabled` | `YANUGET_RATELIMIT_ENABLED` | bool | `true` | Master switch. |
| `rate_limit.max_requests` | `YANUGET_RATELIMIT_MAX_REQUESTS` | int | `10000` | Max requests per IP per window (min 1). |
| `rate_limit.window_secs` | `YANUGET_RATELIMIT_WINDOW_SECS` | int | `60` | Window length in seconds (min 1; `0` is refused at startup, since it would never limit anything). |
| `rate_limit.max_failed_auth` | `YANUGET_RATELIMIT_MAX_FAILED_AUTH` | int | `30` | Failed authentications per IP per window before credentialed requests get `429`; `0` turns this budget off. |

## Monitoring

`GET /metrics` (Prometheus text format) and `GET /health/status` (JSON), under
the `[monitoring]` table. Both report whether the database answers, the
packages, versions and bytes each feed serves, the pushes, promotions and
downloads since startup, and for every mirrored feed whether its upstream
answers. They are **off by default**, because both name every feed (read-gated
ones included) and each mirror's upstream host. The probes `/health`,
`/health/live` and `/health/ready` are always served and unaffected; see
[Health](api.md#health) for what each endpoint returns.

| TOML key | Env var | Type | Default | Description |
| --- | --- | --- | --- | --- |
| `monitoring.enabled` | `YANUGET_MONITORING_ENABLED` | bool | `false` | Serve `/metrics` and `/health/status`. |
| `monitoring.token` | `YANUGET_MONITORING_TOKEN` | string | *(none)* | When set, both endpoints require `Authorization: Bearer <token>`. Unset, anyone who can reach the server can read them. Like the keys, it can come from `YANUGET_MONITORING_TOKEN_FILE`. A blank value, in the variable or as `token = ""` in the file, is an error, and `config check` warns about one shorter than 32 characters. |

Like the health probes, `/metrics` answers whatever the `Host`, so a scraper
can use the server's address. A Prometheus job:

```yaml
scrape_configs:
  - job_name: yanuget
    scheme: https
    authorization: { credentials: a-long-random-scrape-token }
    static_configs:
      - targets: ["nuget.example.com:443"]
```

### Mirror upstream reachability

Every request a mirror sends is recorded: an upstream that cannot be reached,
answers `5xx`, or refuses the credentials (`401`, `403`, `407`) or rate-limits
(`429`) counts as failing; any other answer, a `404` included, as reachable.
The first failure logs a warning (`mirror upstream unreachable`) and the first
success after it an info line (`mirror upstream reachable again`). Each mirror
also asks its upstream for the service index at startup and every
`probe_interval_secs` (default 300), and while the outage lasts each probe logs
`mirror upstream still unreachable`, so a feed whose clients only restore what
it already holds does not hide an outage until the next new package.

An unreachable upstream does **not** fail `/health` or `/health/ready`: the
feed still serves everything it holds, and restarting it would not bring the
upstream back. It turns `/health/status` to `"degraded"` and sets
`yanuget_mirror_upstream_up` to `0`, which is what to alert on:

```yaml
- alert: YanugetMirrorUpstreamDown
  expr: yanuget_mirror_upstream_up == 0
  for: 10m
```

## Trusted proxies

`X-Forwarded-Host`, `X-Forwarded-Proto`, `X-Forwarded-For`, `X-Real-IP` and
`Forwarded` are **request** headers — any client can send them. Two things
downstream depend on them:

* the externally visible base URL, and therefore every absolute
  `packageContent` / registration URL a NuGet client is told to fetch;
* the identity the rate limiter throttles.

So they are only honoured when the connection peer is a proxy you vouched for.
From anyone else they are **stripped before any handler sees them**. Without
that gate, a caller can point restoring clients at a host of their choosing —
directly, or by poisoning a shared HTTP cache in front of the server — and can
walk through the per-IP throttle by rotating `X-Forwarded-For`.

| TOML key | Env var | Type | Default | Description |
| --- | --- | --- | --- | --- |
| `trusted_proxies` | `YANUGET_TRUSTED_PROXIES` | list | `[]` | Peers allowed to set forwarding headers. Empty trusts nobody. |

Each entry is one of:

| Entry | Meaning |
| --- | --- |
| `private` | Loopback, link-local and RFC1918/ULA ranges — where reverse proxies actually live. |
| `10.0.0.0/8`, `2001:db8::/32` | An explicit CIDR block. |
| `10.1.2.3` | A single address. |
| `*` | Trust every peer (the old, unguarded behaviour). |

**The default is an empty list — nobody is trusted.** Trusting private ranges
out of the box reads as convenient, since that is where proxies live, but the
most common deployment is an internal feed on a LAN with *no* proxy, and there
every client machine sits inside those ranges. Any of them could then send a
fresh `X-Forwarded-For` per request and land in a fresh rate-limit bucket,
defeating the throttle that is supposed to bound API-key guessing.

Behind a proxy, set this to that proxy's address (or `private` if it is on the
same host or network). The environment variable is comma-separated and replaces
the list wholesale.

Setting `base_url` pins generated URLs regardless of any header, and is the
most robust option when you know the public address.

Responses carry `Vary: Host, X-Forwarded-Host, X-Forwarded-Proto` so a shared
cache keys on the inputs that determine those URLs.

## Host validation

With `base_url` set, the server answers only requests whose `Host` names the
host of `base_url`, or one of `allowed_hosts`; anything else gets
`421 Misdirected Request`. From a trusted proxy, `X-Forwarded-Host` is checked
instead of `Host` — its rightmost entry, the one the proxy itself wrote. The
comparison ignores case, the port and a trailing dot. With neither `base_url`
nor `allowed_hosts` set, any host is accepted, as before;
`allowed_hosts = ["*"]` accepts any host explicitly even with `base_url` set.

This is what stops **DNS rebinding**: a hostile web page can point a name it
controls at your feed's internal address and make a visitor's browser talk to
it, but the browser still sends the hostile name as `Host`. Without the check
such a page could read an intranet-only feed, and — on a feed without an API
key — push or delete.

Behind a proxy, the proxy must **set** `X-Forwarded-Host` to the host it was
asked for (`proxy_set_header X-Forwarded-Host $host;` in nginx), or append to
it (Apache's `mod_proxy`). nginx passes a client's own `X-Forwarded-Host`
through unless told otherwise, and that value would then be what is checked:
with `proxy_set_header Host $host;` alone, a rebinding page can send
`X-Forwarded-Host: feed.example.com` and pass. Alternatively, forward the
original `Host` and have the proxy drop `X-Forwarded-Host`
(`proxy_set_header X-Forwarded-Host "";`).

`Host` is not checked as well when `X-Forwarded-Host` is present, because
proxies that rewrite `Host` to the upstream's name (nginx's and Apache's
default) would then be refused everything. To reach the server by another
name as well (`localhost` on the box itself, say), list it in
`allowed_hosts`. `/health` and the paths under `/health/` answer whatever the
host, since container and Kubernetes probes use an address; a feed whose name
merely starts with `health` is checked like any other.

Two related guards apply whatever the host settings:

- Cross-origin access (`cors_allowed_origins`, including `*`) allows only
  `GET`, `HEAD` and `OPTIONS`. A browser page has no business pushing or
  deleting packages.
- A `POST`, `PUT`, `PATCH` or `DELETE` that a browser labels
  `Sec-Fetch-Site: cross-site` is refused with `403`. The relist `POST` needs no
  CORS preflight, so this is what keeps a hostile page from using a visitor's
  browser against a feed without an API key. Clients other than browsers do not
  send the header.

## Retention

Automatic pruning of old versions, under the `[retention]` table. Retention
**hard-deletes** versions (payload, sidecars and symbols), so it is opt-in. A
version is pruned when it is beyond the newest *N* of its release channel
(stable / pre-release) **or** older than `max_age_days`; the newest stable
version — or newest pre-release when no stable exists — is always kept, so a
package can never be pruned out of existence.

A version's age is how long it has been **in that feed**: since it was pushed,
mirrored, promoted, copied or moved there, or last overwritten. A version
published to `dev` a year ago and promoted into `prod` today is a day old in
`prod`, so `max_age_days` there counts from the promotion, not from the first
push. (Databases from before feeds existed start with the publish date.)

The rules count only what clients can download. **Pending** and **disabled**
versions are outside them: they are never deleted by retention, never use up
one of the "newest *N*", and are never the newest version that is kept — so
pushing builds into a gated feed cannot prune the approved ones, and disabling
a broken release does not make it the version retention protects. Unlisted
versions still count, because a client restoring that exact version still gets
it.

| TOML key | Env var | Type | Default | Description |
| --- | --- | --- | --- | --- |
| `retention.enabled` | `YANUGET_RETENTION_ENABLED` | bool | `false` | Master switch. |
| `retention.prune_on_push` | `YANUGET_RETENTION_PRUNE_ON_PUSH` | bool | `false` | Prune a package right after each push. This does not wait for the sweep: with `interval_hours = 0` it still deletes, so set it to `false` while previewing the rules. |
| `retention.interval_hours` | `YANUGET_RETENTION_INTERVAL_HOURS` | int | `24` | Background sweep interval; `0` disables the sweep. The first sweep runs 15 minutes after startup. |
| `retention.keep_latest_stable` | `YANUGET_RETENTION_KEEP_LATEST_STABLE` | int | *(unset)* | Keep newest N stable versions per id. Unset means no limit; `0` is not off: it keeps only the newest stable version, which retention always keeps, and deletes every older one (`config check` warns). |
| `retention.keep_latest_prerelease` | `YANUGET_RETENTION_KEEP_LATEST_PRERELEASE` | int | *(unset)* | Keep newest N pre-release versions per id. Unset means no limit; `0` is not off: it deletes every pre-release of a package that has a stable version, and all but the newest of one that has none (`config check` warns). |
| `retention.max_age_days` | `YANUGET_RETENTION_MAX_AGE_DAYS` | int | *(unset)* | Prune versions added to the feed more than N days ago. Unset means any age is kept; `0` is refused, since it would delete everything. |
| `retention.exclude_id_prefixes` | `YANUGET_RETENTION_EXCLUDE_ID_PREFIXES` | string[] (env: comma-separated) | `[]` | Package-id prefixes retention never prunes. |

With no limit set, the sweep does nothing even when `enabled` (`config check`
and the startup log warn).

`exclude_id_prefixes` takes an id out of retention entirely: every version of
it is kept, and the page lists none of them. Prefixes match like
`reserved_id_prefixes`, ignoring ASCII case, and one ending in `.` also covers
the bare id before it (`Contoso.` covers `Contoso` and `Contoso.Utils`). Use it
for a feed that should prune what it takes from upstream but keep every
release of its own packages.

An admin can **pin** a version in `/admin`; retention then keeps it whatever
the rules say, and it does not use up one of the "newest *N*" either — a pin is
kept in addition to what the rules keep. A pin survives an overwriting push and
moves with a version to another feed; it does not stop an explicit delete. A
cleanup re-checks each version just before deleting it, so a pin set while one
is running is honoured.

`/admin/retention` shows these rules, what the last cleanup did, and exactly
what the next one would delete and why, with a button that deletes that list
and nothing else (it is refused if the feed changed in the meantime). To clean
up only from that page, set `enabled = true`, `interval_hours = 0` and
`prune_on_push = false`.

## Attached files

Disk images and archives attached to package versions (see
[the HTTP API](api.md#attached-files)), under the `[files]` table. They go
wherever their version goes, retention included.

| TOML key | Env var | Type | Default | Description |
| --- | --- | --- | --- | --- |
| `files.enabled` | `YANUGET_FILES_ENABLED` | bool | `true` | Accept and serve attached files. |
| `files.max_file_size_bytes` | `YANUGET_FILES_MAX_FILE_SIZE_BYTES` | int | *(`max_package_size_bytes`)* | Largest file accepted; unset falls back to the package limit, and both unset is unlimited. |
| `files.allowed_extensions` | `YANUGET_FILES_ALLOWED_EXTENSIONS` | string[] | `wim, swm, esd, iso, vhd, vhdx, zip, 7z, cab` | Accepted file types (env: comma-separated). |
| `files.upload_expiry_hours` | `YANUGET_FILES_UPLOAD_EXPIRY_HOURS` | int | `72` | How long an unfinished resumable upload is kept. It holds the space it has still to receive against `min_free_disk_bytes` for an hour after it was created. After that, each `PATCH` renews the hold by as much of the hour as its bytes are of the upload's pace: its length divided by `upload_expiry_hours`, what it must bring each hour to arrive in time. An upload that keeps that pace holds its space throughout; one that sends nothing or trickles (a byte an hour) lets the hold run out, and its next `PATCH` is admitted again like a new upload of what is left (`507` when that no longer fits). |
| `files.max_open_uploads` | `YANUGET_FILES_MAX_OPEN_UPLOADS` | int | `32` | How many unfinished resumable uploads one feed may hold at once; another is refused with `429` until one finishes, is deleted or expires. `0` is no limit. |
| `files.max_upload_space_percent` | `YANUGET_FILES_MAX_UPLOAD_SPACE_PERCENT` | int | `80` | The most of the storage volume's free space (what is free above `min_free_disk_bytes`) that the feeds of one push key may promise together to uploads that have not arrived, in percent. Feeds count together when they accept a common push key, directly or through another feed; a feed without keys of its own takes the global ones, so with one global key all such feeds are one group, and feeds without any push key are one group too. Counted are the unfinished resumable uploads that still hold their space, the `PATCH` requests being written, and pushes and `PUT …/files` in progress with their declared `Content-Length`. A resumable upload's `POST` that would take the group past it is refused with `507`, and so is the `PATCH` of an upload whose hold has lapsed; an upload that still holds its space goes on. A push or `PUT` is refused when, beside what the group has promised already, it would take the group past the share; alone it is held to the volume only, so a single file larger than the share still goes in one `PUT`. A single resumable upload larger than the share is refused: with 120 GiB free, the 2 GiB reserve and nothing else open on the group, the default lets a resumable upload be at most 94.4 GiB (see [Free space](large-packages.md#free-space)). The rest stays for other push keys, mirror downloads and the inbox, so one push key cannot promise the whole volume to uploads that never arrive. Because the grouping is transitive, a push key valid only for feed `c` can, through a feed `d` that accepts it beside another key, use up the share that feed `e` is measured against too: every upload to `e` is then refused with `507` while the volume still has room for other groups. Give a feed that two teams share a key of its own if that matters. `0` or `100` is no cap, and none applies while `min_free_disk_bytes` is `0`. |
| `files.inbox_dir` | `YANUGET_FILES_INBOX_DIR` | path | *(off)* | The SSH inbox (below). |
| `files.inbox_scan_secs` | `YANUGET_FILES_INBOX_SCAN_SECS` | int | `30` | How often the inbox is scanned (at least 5). |

Uploading over HTTP needs the feed's push key, and a feed without one refuses
files even when it accepts package pushes. Whatever a file contains, it is
served as a download, never as a page.

The default list leaves out executables (`exe`, `msi`) on purpose. A feed that
should take them, an internal Chocolatey feed for example, sets its own list
in `[feeds.files]`; every other feed keeps the global one:

```toml
[[feeds]]
name = "choco-intake"
requires_approval = true
promotes_to = "choco"

  [feeds.files]
  allowed_extensions = ["exe", "msi", "msix", "msu", "zip"]
```

The list is checked when a file is attached, in the feed it is attached
through (over HTTP or the inbox). A file goes wherever its version goes, so
once promoted or copied it is served from the other feed too, whatever that
feed's own list says.

### The SSH inbox

YANuget runs no SSH server. With `files.inbox_dir` set, the host's `sshd`
receives the files and YANuget imports them from that directory:

```text
{inbox_dir}/{feed}/{id}/{version}/{name}          the file
{inbox_dir}/{feed}/{id}/{version}/{name}.sha256   its checksum, as sha256sum writes it
```

The feed directories are created on startup (`default` without `[[feeds]]`).
A file is imported once its `.sha256` file is there, so upload the file first
and the checksum last; `rsync --partial --append-verify` resumes a broken
transfer. The importer copies the file into the server's own staging area
while it checks it, so what is verified is what is stored, then attaches it to
the version, which the feed must already hold, and removes both files. The
copy needs as much free space again on the store's volume while it runs, and
is admitted like a push: refused when it would leave less than
`min_free_disk_bytes` free, counting the space promised to uploads in
progress, and reserving its own size until the copy is done. When
a file cannot be imported, a `{name}.error` next to it says why; the file
stays, and removing the `.error` retries it.

Nothing in the inbox is reached through a symbolic link: a linked directory or
file is ignored, a file with other hard links is refused, and anything at a
`.error` name that is not a report is replaced rather than written through.

```bash
sha256sum base.wim > base.wim.sha256
rsync --partial --append-verify base.wim        upload@nuget:inbox/default/Contoso.Images/1.2.0/
rsync                           base.wim.sha256 upload@nuget:inbox/default/Contoso.Images/1.2.0/
```

An upload-only account that can reach nothing but the inbox, in
`/etc/ssh/sshd_config`:

```text
Match User upload
    ChrootDirectory /srv/yanuget-chroot     # owned by root; holds inbox/
    ForceCommand internal-sftp
    AllowTcpForwarding no
    X11Forwarding no
```

`internal-sftp` serves `scp` and `sftp`. `rsync` needs an `rsync` binary
inside the chroot or a restricted shell instead of the jail. The inbox must be
writable by that account and by YANuget, and must not be inside the package
store (checked on startup; the inbox is then disabled).

## Feeds

By default YANuget serves a single feed at the root (the implicit `default`
feed, using the global settings above). Add `[[feeds]]` blocks to host several
feeds; each is mounted under `/{name}` (e.g. `/stable/v3/index.json`) and the
root serves a feed index. **Feeds are declared in TOML only:** no environment
variable adds a feed or changes its settings. Their keys and mirror
credentials can also come from `YANUGET_FEED_{NAME}_*` variables (see
[Keys from the environment or a file](#keys-from-the-environment-or-a-file)),
which override a feed the TOML declares.

A package version can belong to **many feeds at once**. The payload and metadata
are stored **once** (keyed by id/version); each feed holds only a *membership*
with its own mutable state (listed / enabled / pending / flagged / downloads).
Removing a version from a feed drops that membership; the shared payload is
deleted only when the **last** feed referencing it lets go.

That makes an id and version **one namespace across every feed**. Whoever
stores a version first owns it everywhere: pushing different bytes under the
same id and version is refused (`409`, logged as a failure) in every feed,
and a mirror fetch of it fails the same way. Package metadata, readmes,
icons and attached files are shared too, so detaching a file in one feed
detaches it in all of them (which an approval in another feed stops; see
[Attached files of an approved version](#attached-files-of-an-approved-version)).
A push key on a low-trust feed, or an anonymous
read that fills a mirror feed, can therefore claim a version another feed
meant to publish. `reserved_id_prefixes` closes that for your own ids: a feed
that reserves `Contoso.` is the only one that may push, mirror or migrate
`Contoso` or any `Contoso.*` id (matched ignoring case); every other feed
answers `403`. Reservations of different feeds may not overlap. Copying or
promoting an existing version into another feed is an admin action and is not
affected.

| TOML key | Type | Default | Description |
| --- | --- | --- | --- |
| `feeds[].name` | string | *(required)* | URL slug + DB key; `[A-Za-z0-9._-]+`, unique. |
| `feeds[].api_key` | string | *(global `api_key`)* | Push (put) credential. |
| `feeds[].api_keys` | string[] | *(global)* | Additional push keys. A feed that sets any push key uses only its own. |
| `feeds[].read_api_key` | string | *(open)* | Download/restore (get) credential. See below. |
| `feeds[].preview_api_key` | string | *(none)* | Downloads pending versions and their files too, and nothing else. See [Previewing pending versions](#previewing-pending-versions). |
| `feeds[].admin_api_key` | string | *(global `admin_api_key`)* | Moderation/promotion (delete) credential. |
| `feeds[].allow_overwrite` | bool \| string | *(global)* | Re-push policy (`false`/`true`/`"prerelease-only"`/`"pending-only"`). |
| `feeds[].hard_delete_enabled` | bool | *(global)* | DELETE removes vs. unlists. |
| `feeds[].requires_approval` | bool | `false` | Incoming versions are pending until approved. |
| `feeds[].promotes_to` | string | *(none)* | Next release ring (must name another feed). |
| `feeds[].reserved_id_prefixes` | string[] | `[]` | Id prefixes (e.g. `"Contoso."`) only this feed may bring in; every other feed refuses them. See below. |
| `feeds[].files.allowed_extensions` | string[] | *(global `files.allowed_extensions`)* | File types attached files may have in this feed, over HTTP and through the inbox. Replaces the global list rather than adding to it. See [Attached files](#attached-files). |
| `feeds[].mirror.enabled` | bool | `false` | Read-through cache of an upstream V3 feed. |
| `feeds[].mirror.upstream` | string | `https://api.nuget.org/v3/index.json` | Upstream service index, an `http://` or `https://` URL. |
| `feeds[].mirror.timeout_secs` | int | `30` | Connect timeout, the longest the upstream may go silent, and the deadline for one metadata request. |
| `feeds[].mirror.download_timeout_secs` | int | `3600` | Deadline for one whole `.nupkg` download; `0` removes it. |
| `feeds[].mirror.refresh_secs` | int | `600` | How long a package's upstream version list is trusted before a read lists it again — and how long an id the upstream lacks is not asked for again. |
| `feeds[].mirror.auth.username` / `.password` | string | *(none)* | HTTP Basic credentials for the upstream. |
| `feeds[].mirror.auth.token` | string | *(none)* | Bearer token for the upstream (`Authorization: Bearer …`). Set this *or* `username`, not both. |
| `feeds[].mirror.auth.headers` | table | `{}` | Arbitrary extra request headers (e.g. a private-feed API key). |

| `feeds[].mirror.max_versions_per_package` | int | `50` | Newest-first cap on how many versions one read-through miss fetches. |
| `feeds[].mirror.max_package_size_bytes` | int | *(server-wide cap, else 2 GiB)* | Cap on a single mirrored `.nupkg`. |
| `feeds[].mirror.allow_private_upstream` | bool | `false` | Permit an upstream on a private/loopback address. |
| `feeds[].mirror.proxy` | string | *(none)* | Outbound proxy for upstream requests, an `http://` or `https://` URL. Unset, the mirror connects directly and ignores `HTTP(S)_PROXY`. Each host is still resolved locally and refused when private, unless `allow_private_upstream` is set. |
| `feeds[].mirror.ca_cert_path` | path | *(none)* | PEM file of extra CA certificates to trust for the upstream, on top of the system store and the bundled Mozilla roots. |
| `feeds[].mirror.probe_interval_secs` | int | `300` | Ask the upstream for its service index at startup and then every N seconds, so an outage is logged (and shown in [`/health/status`](#monitoring)) before a client needs the upstream. `0` turns the probe off. |
| `feeds[].license_policy.enabled` | bool | `false` | Evaluate the offline license policy. |
| `feeds[].license_policy.allowed` | string[] | `[]` | If non-empty, license must match one. |
| `feeds[].license_policy.blocked` | string[] | `[]` | Always rejected (even if also allowed). |
| `feeds[].license_policy.allow_unlicensed` | bool | `true` | Allow packages with no declared license. |
| `feeds[].license_policy.action` | string | `warn` | `warn` (accept + flag) or `block` (reject). |
| `feeds[].retention` | table | *(global `[retention]`)* | Per-feed retention overrides. |

Upstream credentials are sent only to the service index's own scheme, host and
port. The resource URLs inside the service index are the upstream's choice, so
a `PackageBaseAddress`, search or catalog URL on another host — or a redirect
to one, such as a download handed off to a CDN — is fetched without them. A
redirect from `https` to `http` is refused. Setting both `username` and `token`,
or a header that cannot be sent, is a startup error.

Three things bound a read-through miss, because it is started by an
*unauthenticated read* and writes what it fetches to your disk:

* **`max_versions_per_package`** caps how many versions are fetched, newest
  first. The default of 50 means a package with a long history is mirrored
  only in part — which is usually what you want from a cache, but is worth
  knowing before you conclude the upstream is missing versions.
* **`max_package_size_bytes`** caps each `.nupkg`. It inherits the server-wide
  `max_package_size_bytes` and, if that is unset too, falls back to 2 GiB
  rather than to "unlimited".
* A **60-second budget** per miss. When it runs out the request answers with
  what has been mirrored so far and the remaining versions are fetched on a
  later request. Nothing is lost — a mirror is a cache, and it warms up
  incrementally rather than holding one connection open for the whole job.
  A single download is bounded by `download_timeout_secs` instead, and by
  `timeout_secs` of silence.

How the mirror keeps up, and what it does not repeat:

* **New upstream releases appear.** A package's version list is fetched again
  once it is older than `refresh_secs` — in the background when the feed
  already has versions of it, so the read that noticed is not held up.
* **The upstream's listing is followed.** Each time the list is fetched, the
  upstream's registration says which versions it lists, and a version unlisted
  there (or listed again) is unlisted (or listed) here too. Not one whose
  listing was set on this feed by hand, with `dotnet nuget delete` or a
  relist: that stays as set. Versions already unlisted when the database is
  migrated to schema version 9 count as set by hand. This applies to every
  version the feed holds, not only to the ones the mirror fetched: one pushed,
  imported or promoted into the feed follows the upstream's listing too
  whenever the upstream has the same id and version, unless its listing was
  set here by hand. Unlisting it (or relisting it) once is how to keep a local
  build's listing apart from the upstream's.
* **The version a client asks for is fetched first**, even when it is older
  than the newest `max_versions_per_package`, so a project pinned to an old
  version restores.
* **Misses are not repeated.** An id the upstream does not have is not asked
  for again within `refresh_secs`; a version that failed (absent, over the size
  cap, the wrong identity, refused by policy) not for 15 minutes; and an
  upstream that fails is backed off, from 30 seconds doubling up to 30
  minutes. A download that failed for a moment (a timeout, a dropped
  connection, a `5xx`) only backs off the upstream; it does not block the
  version. A feed with `requires_approval` does not re-list on every read
  while its mirrored versions wait for approval.
* **Concurrent requests share one fetch.** A request for a package another
  request is fetching waits for it (up to a minute) rather than answering
  `404`, per feed and id.

A version removed from a mirror feed stays removed. Deleting it (from `/admin`,
a hard `DELETE`, or a retention sweep) or moving it to another feed records a
tombstone for that feed, id and version, and the mirror never fetches a
tombstoned version again — so a package pulled as malicious does not come back
on the next read, and retention and the mirror do not fight over old versions.
Pushing the version to the feed again clears its tombstone.

The license policy reads SPDX expressions the way SPDX means them. Case, the
`+` suffix and the deprecated ids are normalised on both sides, so a rule for
`GPL-2.0` matches `GPL-2.0+`, `GPL-2.0-only` and `GPL-2.0-or-later` alike.
Against an allow list, `A OR B` needs one side allowed and `A AND B` both;
`X WITH exception` passes a rule allowing `X` only when the exception is one
the SPDX list defines (name the whole pair in a rule to accept any other).
**A deny list on its own is advisory**: a package that declares its license as
a file, or as a `licenseUrl` the list does not name, passes it. To control
what comes in, set `allowed`.

### Read authentication

When a feed sets `read_api_key`, downloads/restore **and** the HTML gallery
require a credential, supplied either as an `X-NuGet-ApiKey` header or as the
password of HTTP Basic credentials (what `dotnet`/`nuget` send). The
`/v3/index.json` service index stays open so clients can discover the feed.

`read_api_key` exists only on a `[[feeds]]` entry. **The implicit single feed
served at the root has no read key: with no `[[feeds]]` configured, anyone who
can reach the server can restore from it.** To require a key for reads,
configure the feed explicitly — which mounts it at `/{name}/v3/index.json`
rather than at the root — or keep the server off networks whose clients should
not read it.

A read-gated feed is left off the feed index at the server root, which anyone
can read: its name can say as much as its contents, and its users already have
its address. The index says that such feeds exist, without naming or counting
them.

### Release rings & approval

`requires_approval = true` makes every version entering a feed (by push,
promotion or mirror) **pending** — withheld from clients until an operator
approves it in `/admin`. Combined with `promotes_to`, feeds form an ordered
promotion chain (e.g. `dev → stable`): an admin promotes a version into the next
ring, where it waits for approval if that ring gates. The source feed's admin
page then says so and links to the target's admin page, where the version is
approved; its row shows `pending in stable` until then. A promoted (or copied)
version keeps the state it had: one that is unlisted, disabled or still
pending in the source arrives unlisted, disabled or pending in the target. A
listing set there by hand stays set by hand, so a mirror in the target does not
relist a version that was unlisted on purpose. Feeds without
`promotes_to` are simply independent sets a version can be added to.

#### Attached files of an approved version

[Attached files](#attached-files) belong to the version, not to a feed, and
the package hash does not cover them. A source feed keeps its copy after a
promotion, so without a rule its push key could replace `setup.exe` of a
version production approved. Once a feed that reviews what it serves
(`requires_approval`, or `allow_overwrite = "pending-only"`) has approved a
version, its files stay as they were approved, whatever the requesting
feed's own `allow_overwrite`:

- Attaching or deleting a file of it, from any feed holding the version, is
  `403` with the push key alone, and the message names the feeds where it is
  approved.
- The admin key of **every** feed that approved it sets this aside: send it as
  HTTP Basic credentials along with the push key, or delete from that feed's
  admin page. The admin key of the feed the request comes in on is not
  enough when another feed approved the version. Such a change is logged as
  a warning that names those feeds.
- A request may carry several admin keys: one as the password of its Basic
  credentials, each further one in an `X-YANuget-Admin-Key` header (repeat
  the header, one key per header). The header is read by the file and upload
  endpoints only; it is no login to `/admin`. So when two feeds that review
  have both approved a version and have different admin keys, a request with
  both keys changes its files, for example `curl -u admin:$INTAKE_ADMIN -H
  "X-YANuget-Admin-Key: $PROD_ADMIN" -H "X-NuGet-ApiKey: $PUSH_KEY" -X DELETE
  …/api/v2/files/…`. Neither feed's admin page can, since a browser sends one
  password; there the `403` names the other feed. `Send-YanugetFile.ps1
  -AdminKey` sends one key.
- Each admin key offered here that is no feed's counts against
  [`rate_limit.max_failed_auth`](#rate-limiting) like a `401`, though the
  answer is `403`. A request may offer at most eight admin keys, or one per
  feed that reviews what it serves and one more where that is larger; more
  is `400` before any is compared. When a wrong key was offered, the `403`
  does not say which feeds' keys are still missing.
- While the version is still pending everywhere that reviews, and in feeds
  that approve on arrival, the push key attaches and deletes as before.
- The file inbox holds no credentials: for a feed with `requires_approval` or
  `pending-only`, a file dropped for a version approved anywhere is refused.

#### Previewing pending versions

A pending version is withheld from every client. To test one before
approving it (by hand, or from a validation run that installs it), give the
feed a `preview_api_key` (or `YANUGET_FEED_{NAME}_PREVIEW_API_KEY`, also with
`_FILE`). Sent like the read key, as `X-NuGet-ApiKey` or the password of HTTP
Basic credentials, it downloads:

- the `.nupkg` and `.nuspec` of a pending or approved version from the flat
  container (`/{feed}/v3/package/{id}/{version}/…`), and
- its attached files and their `index.json` (`/{feed}/files/{id}/{version}/…`).

That is all it does. It does not list or search pending versions, push,
approve or reach `/admin`, and on a read-gated feed it stands in for the read
key on those download URLs only. A disabled version stays withheld. Responses
to it are `Cache-Control: private` and never `immutable`, with `Vary` on the
credential headers, and they are not counted as downloads.

On a feed with open reads, a download that finds nothing to serve is `401`
rather than `404` when the request offers a key where the preview key goes
(`X-NuGet-ApiKey`, or the password of HTTP Basic credentials) that is none of
the feed's keys, so guesses at the preview key count against
[`max_failed_auth`](#rate-limiting). The feed's push or admin key, a blank
password and other schemes such as a gateway's `Bearer` token get the `404`.

`yanuget config check` and the startup log warn when the preview key is also
another key of the feed, and say what that gives away: the admin key as preview
key gives everyone who may preview the admin area.

#### Replacing a pending version

With overwrite off, a second push of a version is `409` even while the first
is pending and has never been served. A gated feed that a tool pushes into,
and re-runs against, can set `allow_overwrite = "pending-only"`:

- A push may replace a version that is pending in **every** feed holding it.
  The new build replaces the old one in all of them, still pending, and the
  old build's attached files are deleted with it (they belong to the build
  they were made for). Pushing the same build again changes nothing and keeps
  the files, so a re-run can finish attaching what an earlier one missed.
- Once any feed has approved the version, it is immutable: the push is `409`
  and says where it is approved. The check runs in the same database
  transaction as the replacement, so an approval that races a push either
  wins (the push is refused and the approved build stays, files included) or
  waits until the replacement is recorded.
- Its attached files stay as they are too. Attaching or deleting a file of a
  version approved anywhere, even in a feed that approves on arrival, over
  HTTP or through the inbox, is `403` with the push key alone; see
  [Attached files of an approved version](#attached-files-of-an-approved-version)
  for which admin keys may still change them.
- The admin page approves what it showed: a build replaced, or files attached
  or deleted, after the page was loaded make the approval `409`, and a reload
  shows what is there now.

`yanuget config check` warns when a feed sets it without
`requires_approval`, since versions pushed there are approved on arrival.

## Logging

Logging uses `tracing`. Control verbosity with `RUST_LOG`, e.g.:

```bash
RUST_LOG=info,yanuget=debug,tower_http=debug ./yanuget
```

The default is `info`. The log is coloured only on a terminal, and not when
`NO_COLOR` is set; written to a file, a pipe or the journal it is plain text.

At the connection limit (`max_connections`), the first refused connection
logs a warning with the client's address; further refusals are summed up in
one line a minute while they last. Errors of the listening socket itself, such
as running out of file descriptors (`ulimit -n`), are logged the same way.

## TLS

YANuget serves **HTTPS by default**. Behaviour:

- If `tls_cert_path` **and** `tls_key_path` are set, those PEM files are used.
- Otherwise a self-signed certificate is generated once and cached under
  `{data_dir}/tls/` (`cert.pem` + `key.pem`, the key written `0600`) and reused
  across restarts. Self-signed certificates are fine for getting started and for
  internal networks, but **clients must be told to trust them** (`dotnet`/`choco`
  reject untrusted certificates). For a public feed, supply a real certificate.
- Set `tls_enabled = false` to serve plain HTTP — appropriate when a reverse
  proxy (nginx, Caddy, Traefik) terminates TLS in front of YANuget. In that
  case set `base_url` to the public address, or forward
  `X-Forwarded-Proto`/`X-Forwarded-Host` and list the proxy in
  [`trusted_proxies`](#trusted-proxies) so they are honoured.

Clients check the certificate against the name they connect with, so it must
name every one they use (the FQDN, a short name, an IP address) as a subject
alternative name. `yanuget config check` reports each name in `base_url` and
`allowed_hosts` that the configured certificate does not cover, and refuses a
key that does not belong to the certificate.

When TLS is on and no base URL is configured, generated URLs default to the
`https` scheme (still overridable by `X-Forwarded-Proto`). With TLS enabled,
responses also carry a `Strict-Transport-Security` header (one year).

## Security notes

- **Always set `api_key` in production.** Without it, push and delete are open
  to anyone who can reach the server; YANuget logs a warning at startup in
  that case, as `config check` does. The key is compared in constant time.
- The `/admin` area (set `admin_api_key`) and the gallery should only be exposed
  over HTTPS — keep TLS on, or terminate it at a proxy.
- Admin **state changes** additionally require a CSRF token (embedded in the
  admin forms) and reject a request a browser labels cross-site. HTTP Basic
  credentials are replayed automatically by the browser, so without this a
  signed-in operator merely visiting a hostile page would be enough to delete
  packages. The token is an HMAC, under a secret drawn at random when the
  server starts, over the feed's admin key and the time it was issued: it
  expires after 12 hours, and a restart revokes every token handed out (reload
  the admin page). Scripted callers can take the token from an admin page and
  send it as an `X-CSRF-Token` header instead of the `_csrf` form field.
- Every `/admin` response, the authentication challenge included, carries
  `Cache-Control: no-store`, so neither the pages nor the token they embed are
  kept by a browser or a shared cache.
- Keys are compared in constant time, and surrounding whitespace is dropped
  from push, read and admin keys alike.
- Every response carries `X-Content-Type-Options: nosniff`,
  `X-Frame-Options: DENY` and `Referrer-Policy: no-referrer`. Gallery pages also
  carry a `Content-Security-Policy` of `default-src 'none'` whose only permitted
  inline style and script are the two the server itself emits, pinned by
  SHA-256 — so an escaping bug could not become script execution.
- A client gets 30 seconds to send a request's headers, and a new connection
  as long for its first bytes (TLS handshake included), and at most
  `max_connections` connections are open at once, so clients that open
  sockets and send nothing, or trickle bytes, cannot hold them indefinitely.
  One HTTP/2 connection may have at most 32 requests open at once; further
  ones wait for one to end. An idle HTTP/2 connection is pinged every 60
  seconds and closed when a ping goes unanswered for 20; a client that
  answers pings keeps it open, and there is no limit per client, so a server
  reachable from an untrusted network belongs behind a reverse proxy that
  limits connections per client. (Request bodies are
  bounded by `upload_idle_timeout_secs` instead.) On shutdown, in-flight
  requests get 10 seconds, on plain HTTP as on HTTPS, and background work (a
  retention sweep, an inbox scan) is allowed to finish within the same
  period rather than being dropped mid-way.
- `5xx` responses return a generic message; the underlying I/O, SQL or upstream
  detail goes to the log only.
- Unknown keys in the TOML file are a **hard error**, so a mistyped security
  setting fails loudly instead of silently reverting to its default.
- A feed with `[feeds.mirror]` follows resource URLs chosen by the
  *upstream*. Non-HTTP schemes and private/loopback targets are refused unless
  `allow_private_upstream = true` — checked on the addresses a host name
  resolves to when each connection is made, so a name pointing at the local
  network, a redirect to one, or a DNS answer that changes between requests is
  refused too. Through a configured `proxy` (or, for `yanuget migrate`, one
  from `HTTP(S)_PROXY`) the proxy resolves the names itself, so the server
  also resolves each host of every request and redirect hop and refuses one
  with a private address, or one that does not resolve locally. The proxy
  resolves again, so a DNS answer that changes in between gets past that:
  have the proxy refuse private destinations as well (`yanuget config check`
  warns about this). Mirrored downloads are bounded by
  `max_package_size_bytes` and `max_versions_per_package`, and a mirrored
  package must declare the id/version that was actually requested — so a
  compromised upstream cannot substitute a different package under a name your
  clients already trust.

## Reverse proxy

When hosting large packages, configure the proxy not to buffer and not to impose
a small body limit. The snippet below passes plain HTTP to YANuget, so it needs
`tls_enabled = false` (see [TLS](#tls)): with the default, YANuget expects
HTTPS on its port and nginx answers every request with `502`. Example nginx
snippet:

```nginx
location / {
    proxy_pass http://127.0.0.1:5000;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header X-Forwarded-Host $host;
    # The client's address, for the rate limiter and the logs. Set, not
    # appended: `$proxy_add_x_forwarded_for` would pass on whatever the client
    # sent in its own X-Forwarded-For.
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $remote_addr;

    client_max_body_size 0;          # no upload size cap at the proxy
    proxy_request_buffering off;     # stream uploads through
    proxy_buffering off;             # stream downloads through
    proxy_read_timeout 3600s;        # allow slow, large transfers
}
```

The forwarding headers above are only honoured if this proxy's address is
covered by `trusted_proxies`, which is empty by default. List the proxy's
address (`127.0.0.1` for one on the same host), or `private` if it reaches
YANuget over a private network that no untrusted client shares. Setting
`base_url` as well pins the generated URLs regardless of any header. Until the
proxy is listed, the first request it forwards logs a warning, once, that
`X-Forwarded-*` headers from its address are ignored.
