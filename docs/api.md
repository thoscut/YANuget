# HTTP API reference

YANuget implements the [NuGet v3 protocol](https://learn.microsoft.com/en-us/nuget/api/overview).
All resource URLs are advertised by the **service index** so clients discover
them automatically; the paths below are the defaults YANuget serves.

Base URLs in responses are taken from `base_url` (`YANUGET_BASE_URL`) when it
is set, which is the recommended setup whenever the public address is known.
Otherwise they are derived per request from the `Host` header, and from
`X-Forwarded-Proto` / `X-Forwarded-Host` only when the connection comes from a
peer listed in [`trusted_proxies`](configuration.md#trusted-proxies); from
anyone else those headers are ignored.

## Feeds and path prefixes

With no `[[feeds]]` configured, a single feed is served at the root and every
path below is exactly as shown. When multiple feeds are configured, **each path
is prefixed with the feed name** — e.g. `/stable/v3/index.json`,
`/stable/api/v2/package`, `/stable/admin` — and the root `/` serves an HTML feed
index. The service index advertises feed-prefixed resource URLs, so a client
pointed at `/{feed}/v3/index.json` discovers the right paths automatically.

If a feed sets `read_api_key`, the read endpoints (flat container, registration,
download, search, autocomplete) and the HTML gallery require a credential —
sent as an `X-NuGet-ApiKey` header or HTTP Basic password — and return `401`
without it. The service index itself stays open for discovery.

## Service index

```
GET /v3/index.json
```

Returns `{ "version": "3.0.0", "resources": [...] }`. Advertised resource
`@type`s include `PackageBaseAddress/3.0.0`, `RegistrationsBaseUrl` (and the
SemVer2 aliases), `SearchQueryService`, `SearchAutocompleteService`,
`PackagePublish/2.0.0`, `SymbolPackagePublish/4.9.0`, and `SymbolServer/4.9.0`.

## Push a package

```
PUT /api/v2/package
X-NuGet-ApiKey: <key>
Content-Type: multipart/form-data        (raw body also accepted)
```

The `.nupkg` is streamed to disk, its `.nuspec` is read, and metadata is
indexed. Responses:

| Status | Meaning |
| --- | --- |
| `201 Created` | Package indexed. |
| `400 Bad Request` | Malformed package / nuspec / id / version. |
| `401 Unauthorized` | Missing or wrong API key. |
| `403 Forbidden` | Rejected by the feed's `license_policy` (`action = "block"`). |
| `409 Conflict` | Version already exists in this feed (unless `allow_overwrite`), or different content is already stored under this id and version (see below). |
| `413 Payload Too Large` | Exceeds `max_package_size_bytes`. |

The `<version>` must be one the NuGet client itself accepts: up to four numeric
components of at most `2147483647`, an optional pre-release label and build
metadata made of dot-separated `[0-9A-Za-z-]` identifiers, no leading zero on a
numeric pre-release identifier (`1.0.0-01` is refused), no leading `v`, and at
most 64 characters in all (as on nuget.org). Anything else is a `400`, and so
is the same from a mirrored upstream (that one version is skipped, not the
package). Versions an older YANuget release already stored under its laxer
rules stay readable, and stay addressable in URLs (a URL only looks a version
up); only a leading `v` in a URL is refused.

The archive itself is refused (`400`) when two readers could see different
contents in it: an entry name that appears twice, more than one `.nuspec` at the
root, or a central directory whose record counts, ZIP64 record or end record
disagree with each other or with the records actually present. More than 100,000
entries is refused too. Only the `.nuspec` (and a declared readme or icon) is
ever opened, so an entry the server cannot decompress elsewhere in the package
does not matter. An embedded readme or icon larger than 1 MiB (nuget.org's limit)
is refused with a `400` naming the entry, rather than stored cut short.

An id and version name **one** package across the whole server: the payload
and metadata are stored once and shared by every feed that holds the version.
Pushing *different* bytes under an id and version the server already stores —
in any feed — is refused with `409` and logged as a failure; the same bytes
simply join the feed. Whoever stores a version first therefore claims it
everywhere, so a low-trust feed (or a mirror feed filled by anonymous reads)
can take a name another feed expected to publish. `reserved_id_prefixes` on a
feed (see [Feeds](configuration.md#feeds)) keeps the ids under a prefix for
that feed alone.

An overwriting push (`allow_overwrite`) replaces the build, not what an admin
decided about the version: the version keeps its listed, enabled and pinned
state, its download count and its attached files. New content lands pending
again in a feed with `requires_approval`. The new payload is stored before the
old rows are replaced, and a failure part-way puts the previous build back.

In a feed with `requires_approval = true`, a pushed version is still accepted
(`201`) but lands **pending** — withheld from clients until an admin approves it.
Under `license_policy` with `action = "warn"`, a violating package is accepted
and **flagged** (shown in `/admin`) rather than rejected.

For a mirror-enabled feed, a read miss on the flat container, registration or
download triggers a best-effort read-through fetch from the upstream feed, which
is streamed to disk and indexed locally (honouring the feed's approval gate and
license policy); an upstream failure simply degrades to a normal `404`.

## Delete / unlist / relist

```
DELETE /api/v2/package/{id}/{version}     # unlist (default) or hard-delete
POST   /api/v2/package/{id}/{version}     # relist
```

`DELETE` returns `204 No Content`. By default it **unlists** (hides from search,
still restorable by exact version) — the same semantics as the NuGet client's
`delete`. With `hard_delete_enabled = true` it removes the package and files.
`POST` relists, returning `200 OK`. Both require the API key.

An unlisting `DELETE` says so in an `X-NuGet-Warning` header, which NuGet
clients print as a warning: the version is still there and downloadable, and
pushing the same version again is refused (`409`) while `allow_overwrite` is
off. To replace a build, push it as a new version (for Chocolatey, the package
fix version `1.2.3.20260930`), or remove the old one for good first — with
`hard_delete_enabled`, or from the admin area.

## Package content (flat container)

```
GET /v3/package/{id}/index.json
```

`{ "versions": ["1.0.0", "1.1.0", ...] }` — lower-cased, normalized versions,
ascending. `404` if the id is unknown.

**Unlisted versions are included.** This endpoint is how a client resolves a
version it is about to restore, so omitting them would make a project pinned to
an unlisted version fail with `NU1101` — which is precisely the difference
between unlisting and deleting. Unlisted versions are still hidden from
`/v3/search`, and registration reports them with `"listed": false`.

Admin-**disabled** and still-**pending** versions are excluded here, as they are
everywhere else: those are withheld from clients outright.

```
GET /v3/package/{id}/{version}/{id}.{version}.nupkg
```

Streams the `.nupkg`. Supports `Range: bytes=...` (responds `206 Partial
Content` with `Content-Range`); always sends `Accept-Ranges: bytes`. Each
transfer that sends bytes (`200`, or `206` from the first byte) increments the
download counter; a `HEAD`, a continuation range and a `304` do not.

The response carries a strong `ETag` (the package's SHA-512 — a content hash
of exactly the bytes served) and `Last-Modified`. Repeating the request with
`If-None-Match` returns `304 Not Modified` with an empty body, so a client that
already holds a multi-gigabyte package pays for a header exchange rather than
the payload. `Cache-Control` depends on the feed:

| Feed | `Cache-Control` |
| --- | --- |
| Overwrite off (the default) or `"pending-only"` | `public, max-age=31536000, immutable` — an id/version never serves other bytes, since only versions nobody was served can be replaced |
| Overwrite on (`true` or `"prerelease-only"`) | `public, no-cache` — every use revalidates, since a re-push changes the bytes |
| Read-gated (`read_api_key`) | `private, …` instead of `public, …`, plus `Vary: Authorization, X-NuGet-ApiKey` |

On a read-gated feed every other response (registration, search, the
gallery) is `Cache-Control: private` as well, so no shared cache or CDN in
front of the server can hand gated content to someone without the key. The
`.nuspec` and the gallery's icon endpoint carry `ETag`s derived from the
same hash and follow the same rules.

```
GET /v3/package/{id}/{version}/{id}.nuspec
```

Returns the package's `.nuspec` manifest as `application/xml`, streamed, as
an attachment, with the same validators and caching as the package.

## Registration

NuGet exposes **two registration hives** and a client picks one from the service
index:

| Hive | Path | `@type`s | Contents |
| --- | --- | --- | --- |
| SemVer1 | `/v3/registration/` | `RegistrationsBaseUrl`, `…/3.0.0-beta`, `…/3.0.0-rc`, `…/3.4.0` | Only versions a pre-SemVer2 client can parse |
| SemVer2 | `/v3/registration-semver2/` | `…/3.6.0`, `…/Versioned` | Every version |

A version is SemVer2 when it carries build metadata or more than one
dot-separated pre-release identifier (`2.0.0-alpha.1`, `3.0.0+build`), or when
either end of one of its dependency ranges does (`[2.0.0-beta.1, )`). Those are
withheld from the SemVer1 hive — advertising a single hive under both sets of
`@type`s would hand an older client versions it chokes on. Each hive's documents
keep their self-references inside that hive, and a SemVer2-only version returns
`404` from a SemVer1 leaf. `/v3/search` links results into the hive matching the
request's `semVerLevel`.


```
GET /v3/registration/{id}/index.json
```

A registration index containing every version (listed and unlisted, with a
`listed` flag) and full `catalogEntry` metadata, including `dependencyGroups`.
Unlisted versions additionally report `published` in the year 1900, per NuGet
convention. `dependencyGroups` is omitted when a version has no dependencies.
`404` if unknown.

`catalogEntry.version` is the version as published — the pre-release label in
its original casing and, in the SemVer2 hive, the build metadata — as on
nuget.org; every URL, and a page's `lower`/`upper`, use the normalized,
lower-cased form. A package with an embedded icon gets an `iconUrl` pointing at
this feed's `/packages/{id}/{version}/icon` (when the web UI, which serves it,
is enabled), in preference to a `<iconUrl>` in its nuspec. A license expression
without a `<licenseUrl>` gets `https://licenses.nuget.org/{expression}`, the URL
`dotnet pack` itself writes. Dependency-group `@id` fragments are
percent-encoded.

Packages with **fewer than 128 versions** get a single inlined page — the
whole registration in one response. At 128 versions or more the index instead
lists external pages of 64 versions each, without inline `items`, and the
client follows each page's `@id`:

```
GET /v3/registration/{id}/page/{lower}/{upper}.json
```

This matches how nuget.org pages large registrations, and is the reason a
client may issue page requests you did not expect for a heavily versioned
package. It has nothing to do with package *size*.

```
GET /v3/registration/{id}/{version}.json
```

A single registration leaf for one version, in the protocol's leaf shape:
`@id`, `catalogEntry`, `listed`, `published`, `packageContent` and
`registration` at the top level. `catalogEntry` is a URL rather than an inlined
object; YANuget has no catalog, so it names the leaf itself.

## Search

```
GET /v3/search?q=&skip=&take=&prerelease=&semVerLevel=&packageType=
```

| Param | Default | Notes |
| --- | --- | --- |
| `q` | *(empty = all)* | A case-insensitive substring of the id, title, a tag or the first 4000 characters of the description. Only the first 256 characters are used. |
| `skip` | `0` | Pagination offset (over package ids). |
| `take` | `20` | Clamped to `1000`. |
| `prerelease` | `false` | Include pre-release versions. |
| `semVerLevel` | `1` | `2.0.0` includes SemVer2 packages. |
| `packageType` | *(any)* | Filters the returned page by package type. |

Returns `{ "@context": {...}, "totalHits": N, "data": [...] }`. Each hit groups
all matching versions of one package id and is ranked by total downloads.
`totalDownloads` counts every version the feed serves, including those the
`prerelease`/`semVerLevel` filters left out of `versions`. Versions are
displayed as published, like `catalogEntry.version` above.

## Autocomplete & version enumeration

```
GET /v3/autocomplete?q=&take=&skip=          # id autocomplete
GET /v3/autocomplete?id={id}&prerelease=     # versions of one package
```

Both return `{ "@context": {...}, "totalHits": N, "data": [...] }` — a list of
package ids, or of versions when `id` is supplied. `prerelease` defaults to
`false`, as the protocol specifies (it used to default to `true` here).

## Symbol server

```
PUT /api/v2/symbol
X-NuGet-ApiKey: <key>
Content-Type: multipart/form-data        (raw body also accepted)
```

Streams a `.snupkg` to disk, reads its `.nuspec` to identify the owning package
(which **must already exist** — `404` otherwise), then extracts every **Portable
PDB** and indexes it by its SSQP key. Responses mirror package push (`201`,
`400`, `401`, `404`, `413`). Requires `enable_symbol_server` (on by default).
Native (Windows) PDBs are stored within the `.snupkg` but cannot be indexed.
Each PDB is extracted to disk rather than into memory; a PDB over 256 MiB, or
PDBs totalling over 512 MiB, or more than 512 of them, refuse the push with a
`400` (never a truncated PDB).

As on nuget.org, every Portable PDB must belong to an assembly of the owning
version's stored `.nupkg`: the `.dll` or `.exe` of the same name in the same
folder (`lib/net8.0/Foo.pdb` → `lib/net8.0/Foo.dll`) must carry a CodeView
debug entry with the PDB's id and a `PdbChecksum` entry matching the PDB's hash.
Any compiler since Visual Studio 15.9 / the .NET Core 2.1 SDK writes both, so
`dotnet pack --include-symbols -p:SymbolPackageFormat=snupkg` output passes
unchanged; symbols for older assemblies, or for assemblies the package does not
contain, are refused with a `400`. A symbol key is claimed once: the first
version to store it owns it, a re-push of the same bytes is a no-op, and a push
that would give the key to another package or replace its bytes is refused.
When the owning version is deleted or overwritten, the key passes to the newest
other version of the same package whose own symbol package holds the same PDB
(checked against that version's assemblies again); only without one is the
file deleted. The
push is all-or-nothing — one refused PDB stores none of them — and it holds the
owning version's lock, so it cannot interleave with a delete or overwrite of that
version.

```
GET /download/symbols/{file}/{key}/{file}
```

Serves an indexed PDB to a debugger (the Simple Symbol Query Protocol path).
`{key}` is the upper-case `{GUID}{age}` signature; for Portable PDBs the age is
`FFFFFFFF`. Streams with `Range` support. `404` for an unknown file/key so the
debugger falls through to the next symbol source.

## Attached files

Large files — disk images (`.wim`, `.swm`, `.esd`, `.iso`, `.vhd(x)`) and
archives — can be attached to a package version, for its install script to
fetch at install time. Not NuGet protocol. They are enabled by default and
configured under [`[files]`](configuration.md#attached-files).

A file belongs to one id/version and goes wherever the version goes: it is
visible in every feed that holds the version, and deleted with it — by an
admin, by a hard `DELETE`, or by retention. The bytes are stored once, under
their SHA-256, however many versions attach the same content.

### Download

```
GET|HEAD /files/{id}/{version}/{name}
GET      /files/{id}/{version}/index.json   # [{name, size, sha256, uploaded, url}]
```

Needs read access like any download, and a version the feed serves (not
disabled, not pending). The response is built for resumable clients:

- `Content-Length` on `HEAD` and `GET`, a fixed length rather than chunked
  encoding, and no compression.
- `Accept-Ranges: bytes`, single ranges answered with `206`, and `If-Range`
  honoured — a resume against changed content gets the whole file.
- A strong `ETag` (the SHA-256), `Last-Modified` (the upload time), and
  `Repr-Digest: sha-256=:…:` (RFC 9530). `Cache-Control: public, no-cache`
  (`private, no-cache` on a read-gated feed): a file of the same name cannot
  be replaced in place, but it can be deleted and attached again with other
  bytes, so a cached copy is revalidated — a cheap `304` — rather than trusted
  for a year.
- Always `Content-Type: application/octet-stream`, `Content-Disposition:
  attachment` and `Content-Security-Policy: default-src 'none'`, so no hosted
  file can render in a browser as this origin.

A download is counted once per transfer: a `GET` of the whole file, or of a
range from byte 0. BITS' `HEAD` and ranged continuations are not.

In a `chocolateyInstall.ps1` — the package page shows this with the real URL
and checksum, ready to copy:

```powershell
$file = Join-Path $env:TEMP 'base.wim'
Start-BitsTransfer -Source 'https://nuget.example.com/files/contoso.images/1.2.0/base.wim' -Destination $file
Get-ChecksumValid -File $file -Checksum '<sha256>' -ChecksumType sha256
```

`Invoke-WebRequest -Resume` (PowerShell 7) and `curl -C -` resume a partial file
the same way. On a feed with a `read_api_key`, BITS takes it as the password of
`-Credential` with `-Authentication Basic` (over HTTPS), or as
`-CustomHeaders 'X-NuGet-ApiKey: <key>'`.

### Upload in one request

```
PUT    /api/v2/files/{id}/{version}/{name}   # the body is the file
DELETE /api/v2/files/{id}/{version}/{name}
```

Both need the feed's push key in `X-NuGet-ApiKey`, **and** a push key must be
configured: a feed left open for package pushes answers `403` rather than take
multi-gigabyte files from anyone. The version must be in the feed (`404`).
Once a feed with `requires_approval` (or `allow_overwrite = "pending-only"`)
has approved the version, its files stay as they are (`403`) from every feed
holding it, unless the request also carries the admin key of each feed that
approved it: one as HTTP Basic credentials, any further ones in
`X-YANuget-Admin-Key` headers (one key each). Under `pending-only` that holds for an
approval in any feed. See
[Attached files of an approved version](configuration.md#attached-files-of-an-approved-version).

The name is 1–128 characters of `A-Z a-z 0-9 . _ -`, starts with a letter or
digit, and has one of the feed's allowed extensions (`[feeds.files]`, else
`[files].allowed_extensions`); anything else is `400`.
The body is streamed to disk and hashed on the way, and is limited by
`max_file_size_bytes` (`413`), `min_free_disk_bytes` (`507`) and
`upload_idle_timeout_secs` (`408`). An optional `X-Checksum-SHA256: <hex>` makes
a body with a different hash fail (`400`) and leave nothing behind.

The answer is `201` with `{name, size, sha256, url}`. The same file again is
`200` and changes nothing; different content under a name already attached is
`409` — delete it first.

### Resumable upload (tus)

```
OPTIONS /api/v2/uploads          # Tus-Version, Tus-Extension, Tus-Max-Size
POST    /api/v2/uploads          # start: 201 + Location
HEAD    /api/v2/uploads/{upload} # Upload-Offset: how much arrived
PATCH   /api/v2/uploads/{upload} # append at Upload-Offset
DELETE  /api/v2/uploads/{upload} # abandon
```

The [tus 1.0.0](https://tus.io/protocols/resumable-upload) protocol with the
creation, expiration and termination extensions, so stock clients work
(`tuspy`, `TusDotNetClient`, `tusc`). Every request carries `Tus-Resumable:
1.0.0` (`412` otherwise) and the push key, under the same rules as `PUT`: for
a version a feed has approved, `POST` and the `PATCH` that brings the last
byte also need the admin credentials described there.

`POST` takes `Upload-Length` and `Upload-Metadata` with `id`, `version`,
`filename` and optionally `sha256` (base64 values, as tus specifies). `PATCH`
sends `Content-Type: application/offset+octet-stream` and must start exactly at
the current offset (`409` with the right `Upload-Offset` otherwise); one request
at a time writes to an upload. Bytes that arrived before a connection dropped
count, so the client sends `HEAD`, then continues from there — also after a
server restart, when the first request re-reads what arrived to go on hashing.
The request that brings the last byte verifies the SHA-256 (discarding the
upload on a mismatch, `400`) and attaches the file.

Unfinished uploads expire after `[files].upload_expiry_hours` (`Upload-Expires`
says when) and are swept. Each counts against `min_free_disk_bytes` with what
it has still to receive, for an hour after it was created; each `PATCH`
renews that hold by as much of the hour as its bytes are of the upload's
pace (its length over `upload_expiry_hours`). An upload a client abandoned,
or one that trickles, does not keep other uploads out until it expires: past
its hold, its next `PATCH` is checked again like a new upload of what is
left. A feed holds at most `[files].max_open_uploads` of them (`429` for
another), and the feeds of one push key together, counting pushes and `PUT`s
in progress, hold at most `[files].max_upload_space_percent` of the free
space (`507` for more, and so for a single resumable upload larger than that
share; see [Free space](large-packages.md#free-space)).

`Send-YanugetFile.ps1` is a PowerShell 7 function that uploads resumably. It
ships in every release archive, next to the binary, so take the copy from the
archive of your server's version. The container image does not carry it: the
image is the server, and the script runs on the machine the file is uploaded
from. In the repository it is `scripts/Send-YanugetFile.ps1`; use the one at
your server's release tag (`…/blob/vX.Y.Z/scripts/…`), since `main` may
already speak to a newer server.

The script is not Authenticode-signed. On Windows, a copy unpacked from a
downloaded archive carries the mark of the web, and under the `RemoteSigned`
execution policy PowerShell refuses to load it. Check the archive against
`SHA256SUMS` or its attestation first (see
[Verifying a release](https://github.com/thoscut/yanuget/blob/main/SECURITY.md#verifying-a-release)),
then clear the mark on that one file with
`Unblock-File .\Send-YanugetFile.ps1` rather than reaching for
`-ExecutionPolicy Bypass`, which lifts the check for every script.

```powershell
. ./Send-YanugetFile.ps1
# The key comes from $env:YANUGET_API_KEY, from -ApiKey as a SecureString,
# or from a prompt.
Send-YanugetFile -Feed https://nuget.example.com `
    -Id Contoso.Images -Version 1.2.0 -Path .\base.wim
# after an interruption: the same call with -Resume <the URL it printed>
```

It sends the key only over https (`-AllowHttp` for a local test server) and
only to the scheme, host and port of `-Feed`: an upload URL anywhere else,
whether handed back by the server or passed as `-Resume`, is refused, and
redirects are not followed.

For a version a feed has already approved, the push key alone is `403` (see
[Upload in one request](#upload-in-one-request)). `-AdminKey` sends the admin
key along as HTTP Basic credentials on every request, under the same rules as
the push key:

```powershell
Send-YanugetFile -Feed https://nuget.example.com `
    -Id Contoso.Images -Version 1.2.0 -Path .\base.wim `
    -AdminKey (Read-Host -AsSecureString 'Admin key')
```

It is taken only from the parameter, as a `SecureString`, never from the
environment. A request carries one set of Basic credentials, so where several
feeds approved the version this works when they share an admin key (the
global `admin_api_key`, say).

### Over SSH

`scp`, `sftp` and `rsync` reach the server through its own SSH daemon and an
inbox directory YANuget scans; see
[the inbox](configuration.md#the-ssh-inbox).

## Web gallery (HTML)

```
GET /                                  # searchable package list
GET /packages?q=&skip=&take=&sort=&tag= # same, as a search page
GET /tags                              # every tag, sized by how many packages use it
GET /packages/{id}                     # detail for the newest version
GET /packages/{id}/{version}           # detail for a specific version
GET /packages/{id}/{version}/icon      # the package's embedded icon
GET /stats                             # feed-wide statistics
GET /settings                          # read-only policy overview
```

Human-facing HTML (not part of the NuGet protocol). The header has a search box
(submitting to `/packages?q=`). The list is sorted by `sort`: `downloads` (the
default, the same ranking `/v3/search` gives clients), `name` (A to Z) or
`updated` (the package whose newest version was published last comes first); an
unknown value falls back to the default. `tag` narrows the list (and a search)
to packages with that tag, case-insensitively; a value no tag could be — empty,
over 64 characters, or containing whitespace — is ignored. Paging, the page-size
form and a new search keep the chosen order and tag. Every tag shown links to
its filtered list, and the landing page offers the most used ones. The detail
page links the `.nupkg` itself (from the flat-container endpoint, so read auth,
ranges and caching apply as for a client) and shows versions, dependencies,
links, readme, symbol availability, and the install command for Chocolatey /
`dotnet` / `nuget.exe` (ordered by `primary_client`). `/stats` shows feed totals
(packages, versions, downloads, storage, symbol files) plus the most-downloaded
and most-recently-published lists. `/settings` summarises the feed's policy
(auth mode incl. download auth, size/overwrite/delete behaviour, approval &
promotion ring, upstream mirror, license policy, symbol server, retention) and
never exposes the API key or storage paths. All of these honour the feed's
`read_api_key` when one is set.

`/packages/{id}/{version}/icon` serves the icon embedded in the package. Those
bytes come from an uploaded `.nupkg`, so the content type is decided by
**sniffing the bytes** rather than by trusting any declared name, and only
raster formats (PNG, JPEG, GIF, WebP, BMP, ICO) are recognised — an "icon" that
is really an SVG, which is a script-bearing document, returns `404` instead. The
response also carries its own `Content-Security-Policy: default-src 'none'`.

Requires `enable_web_ui` (on by default); when disabled, `/` serves a minimal
info page and `/packages/*` return `404`.

```
GET /_assets/fonts/atkinson-hyperlegible-next-2.001-latin-wght.woff2
```

The gallery's one font, embedded in the binary and served from the root (not
per feed), with a one-year immutable cache. Its name carries the font's version,
so a different font arrives under a different URL. The gallery's policy allows
fonts from this origin only (`font-src 'self'`).

## Admin area (HTTP Basic auth)

Mounted only when `admin_api_key` is set; protected by HTTP Basic auth (any
username, the admin key as the password). Lets an operator moderate versions
from the browser.

```
GET  /admin[?filter=pending|flagged|disabled]      # dashboard, pending first, paged
GET  /admin/packages/{id}                          # versions + actions
POST /admin/packages/{id}                          # one action on several versions
POST /admin/packages/{id}/{version}/disable        # withhold a version
POST /admin/packages/{id}/{version}/enable         # restore a disabled version
POST /admin/packages/{id}/{version}/delete         # remove from this feed
POST /admin/packages/{id}/{version}/approve        # clear the pending gate
POST /admin/packages/{id}/{version}/promote        # add to the next ring
POST /admin/packages/{id}/{version}/pin            # keep it from retention
POST /admin/packages/{id}/{version}/unpin          # let retention decide again
POST /admin/packages/{id}/{version}/relist         # list an unlisted version again
POST /admin/packages/{id}/{version}/files/{name}/delete  # detach a file
GET  /admin/retention                              # rules, last run, next cleanup's plan
POST /admin/retention/run                          # delete exactly the plan shown
```

A **disabled** version is withheld from clients entirely — hidden from search,
registration and the flat container, **and** not downloadable (`404`) — until an
admin re-enables it. This is stronger than the NuGet client's *unlist* (which
keeps a version downloadable for restore). The admin page also surfaces
**pending** versions (awaiting approval) and **flagged** versions (license-policy
violations under `warn`).

`delete` removes the version from **this feed**; when no other feed references
it, the shared payload, sidecars and indexed symbols are hard-deleted too.
`approve` clears the pending gate on a version in a `requires_approval` feed.
`promote` adds the version to the feed named by this feed's `promotes_to`
(landing pending if that ring also gates) — the release-ring step; it requires
the version to be a member of the current feed. `relist` undoes a client's
unlist, like the push key's `POST /api/v2/package/{id}/{version}`. The POST
actions return `303 See Other` back to the package page (to the dashboard
after a delete of the last version); without credentials they return `401`
with a `WWW-Authenticate: Basic` challenge. The `Location` of a one-version
action names it, `?done={action}&v={version}`, with `&same=1` when the version
already was in that state and nothing changed; the page then says which.

After a `promote`, `copy` or `move` the package page says what happened in the
target: added, added but **pending** there (with a link to the target's admin
page, where it is approved), or already there and left unchanged. Each version
row also shows whether the `promotes_to` feed already holds it (`in stable`,
`pending in stable`); such a row has no Promote button, since promoting it again
would change nothing.

`POST /admin/packages/{id}` applies one action to every version it names — how a
whole package is disabled, deleted or moved. The form fields are `op` (`enable`,
`disable`, `approve`, `pin`, `unpin`, `delete`, `copy` or `move`), one `v` per
version, and for `copy`/`move` a `target` feed:

```
curl -u admin:$ADMIN_KEY -X POST -H "X-CSRF-Token: $TOKEN" \
     -d "op=move&target=stable&v=1.0.0&v=1.1.0" \
     https://host/dev/admin/packages/foo
```

Every named version is checked before anything changes, so one this feed does
not hold (`404`) or a target whose license policy refuses one (`403`) leaves the
feed as it was. `copy` adds the versions to the target, as `promote` does;
`move` also removes them from this feed and keeps each one's listed and enabled
state. The files are never touched by either, since the target holds them
afterwards. The target applies its own approval gate and license policy, as for
a push. With no version named, the request changes nothing and redirects back.

Copying or moving **into** a feed takes that feed's admin key: the request must
carry credentials that are valid for the target as well, unless the target is
this feed's `promotes_to`, which the configuration already trusts this feed's
admin to fill. Otherwise it returns `400`. Feeds that share one admin key (the
global `admin_api_key`) can therefore hand versions to each other; feeds with
keys of their own cannot, without both.

`pin` keeps a version from retention: it is never pruned, and it does not use
up one of the "newest *N*" the rules keep. It survives an overwriting push and
a move, and does not stop an explicit delete.

`/admin/retention` shows the feed's rules, the last cleanup since the server
started, and every version the next cleanup would delete, with the reason and
the space it frees. Its button posts `plan`, a fingerprint of that list, to
`/admin/retention/run`. The plan is recomputed and applied only if the
fingerprint still matches: otherwise nothing is deleted and the page shows the
new list (`?changed=1`), so a push between looking and clicking cannot widen
what the click deletes. A cleanup already running — the scheduled sweep, or
another admin — is not queued behind (`?busy=1`). The run is refused (`400`)
unless `retention.enabled` is on and a limit is set.

### CSRF

The POST actions additionally require a CSRF token. Browsers replay HTTP Basic
credentials automatically on any request to this origin, so authentication alone
does not distinguish a click in `/admin` from a form auto-submitted by a page on
someone else's site — without this, a signed-in operator merely visiting a
hostile page would be enough to delete packages.

The token is derived from the admin key, so producing it requires already
knowing that key. The admin page embeds it in every form as a hidden `_csrf`
field; a scripted caller may instead send it as an `X-CSRF-Token` header:

```
curl -u admin:$ADMIN_KEY -X POST \
     -H "X-CSRF-Token: $TOKEN" \
     https://host/admin/packages/foo/1.0.0/disable
```

A request without the token, or one a browser labels `Sec-Fetch-Site:
cross-site`, returns `400`. Admin POST bodies are capped at 64 KiB.

## Health

```
GET /health         → 200 "OK"   (readiness: also probes the database)
GET /health/ready   → same as /health
GET /health/live    → 200 "OK"   (liveness: this process only)
```

`/health` returns `503` with `database unavailable` when the store cannot be
reached — the case an orchestrator has to act on, and one a static `OK` would
hide. `/health/live` touches nothing else, so a slow dependency cannot trigger
a restart loop through it. A mirror's upstream being unreachable affects
neither: the feed keeps serving what it holds.

With [`[monitoring]`](configuration.md#monitoring) enabled, two more endpoints
report details (with `Authorization: Bearer <token>` when `monitoring.token` is
set, `404` when monitoring is off):

```
GET /health/status  → 200 JSON, "status": "ok" | "degraded"; 503 "unavailable"
GET /metrics        → 200 Prometheus text format
```

The database's numbers (the package, version, size and download totals, and
whether the database answers) are read at most once every 5 seconds and
shared by all callers in between; a push, promotion or mirrored version on
this server refreshes them at once. The counters since startup and the mirror
states are always current.

```json
{
  "status": "degraded",
  "version": "0.10.0",
  "uptime_seconds": 86400,
  "database": "ok",
  "feeds": [
    {
      "name": "production",
      "pushes": 0, "promotions": 0, "downloads": 1520,
      "packages": 812, "versions": 4410, "size_bytes": 55834574848,
      "mirror": {
        "upstream": "https://nuget.internal.example/production/v3/index.json",
        "status": "unreachable",
        "last_success": "2026-10-15T09:12:03Z",
        "last_failure": "2026-10-15T09:17:03Z",
        "last_error": "upstream service index https://nuget.internal.example/production/v3/index.json answered 503 Service Unavailable",
        "failing_since": "2026-10-15T09:14:41Z",
        "consecutive_failures": 3,
        "mirrored": 27
      }
    },
    { "name": "stage", "promotes_to": "production", "pushes": 14, "promotions": 6, "downloads": 88, "packages": 140, "versions": 802, "size_bytes": 9126805504 }
  ]
}
```

`status` is `degraded` while any mirror's upstream fails, and `unavailable`
(with `503`) when the database does not answer. A mirror's `status` is
`unknown` until its upstream was first asked for anything. Counters
(`pushes`, `promotions`, `downloads`, `mirrored`) start at zero with the
process; `packages`, `versions` and `size_bytes` come from the database and
leave out pending and disabled versions.

| Metric | Type | Labels | Meaning |
| --- | --- | --- | --- |
| `yanuget_build_info` | gauge | `version` | Always `1`. |
| `yanuget_uptime_seconds` | gauge | | Seconds since startup. |
| `yanuget_database_up` | gauge | | `1` while the database answers. |
| `yanuget_feed_packages` | gauge | `feed` | Distinct package ids. |
| `yanuget_feed_versions` | gauge | `feed` | Versions served. |
| `yanuget_feed_listed_versions` | gauge | `feed` | Versions that are listed. |
| `yanuget_feed_size_bytes` | gauge | `feed` | Bytes of `.nupkg` files served. |
| `yanuget_feed_package_downloads` | gauge | `feed` | Download counts stored in the database. |
| `yanuget_pushes_total` | counter | `feed` | Packages pushed. |
| `yanuget_downloads_total` | counter | `feed` | Package downloads served. |
| `yanuget_promotions_total` | counter | `feed`, `target` | Versions promoted into `promotes_to` (feeds with a target only). |
| `yanuget_mirror_upstream_info` | gauge | `feed`, `upstream` | Always `1`; the upstream each mirror reads through to. |
| `yanuget_mirror_upstream_up` | gauge | `feed` | `1` if the upstream answered its last request, `0` if not; absent until the first request. |
| `yanuget_mirror_upstream_consecutive_failures` | gauge | `feed` | Failed requests since the last success. |
| `yanuget_mirror_upstream_last_success_timestamp_seconds` | gauge | `feed` | Unix time of the last success. |
| `yanuget_mirror_upstream_requests_total` | counter | `feed` | Requests sent upstream. |
| `yanuget_mirror_upstream_failures_total` | counter | `feed` | Requests that failed. |
| `yanuget_mirror_packages_total` | counter | `feed` | Versions fetched into the feed. |
| `yanuget_mirror_package_failures_total` | counter | `feed` | Versions that failed to download or index. |

## Response headers

Every response carries `X-Content-Type-Options: nosniff`,
`X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` and
`Vary: Host, X-Forwarded-Host, X-Forwarded-Proto` — protocol documents embed
absolute URLs derived from those inputs, so a shared cache must key on them.
With TLS terminated by YANuget itself, responses also carry
`Strict-Transport-Security`.

Gallery pages carry a `Content-Security-Policy` of `default-src 'none'` whose
only permitted inline style and script are the two the server itself emits,
pinned by SHA-256. The embedded documentation site sets its own, looser policy
(mkdocs emits inline bootstrap code this crate does not control).

## Compression

JSON, HTML and text responses are compressed with gzip or brotli when the
request's `Accept-Encoding` asks for one. Package, symbol and attached-file
downloads, byte ranges and `application/octet-stream` never are: they are zips
already, and a range has to address the stored bytes. A compressed response
carries `Vary: Accept-Encoding` and its `ETag` turns weak (`W/"…"`). A request
that refuses every encoding the server has (`Accept-Encoding: identity;q=0`
without gzip or brotli) answers `406`.

## Error bodies

Errors return the appropriate status with a JSON body `{ "error": "<message>" }`.

`4xx` messages describe what the caller did wrong and are safe to act on, and
are also sent as the HTTP/1 reason phrase — the part of a failed request that
NuGet and Chocolatey print, e.g. `409 (Contoso.Utils 1.0.0 already exists in
this feed, and overwriting is off (allow_overwrite = false). Push it as a new
version, such as 1.0.1 (for Chocolatey, a package fix version such as
1.0.0.20260930).)`. `5xx`
responses return a generic `internal server error`: the underlying I/O,
SQL or upstream detail would otherwise disclose filesystem paths, queries and
upstream URLs, so it goes to the server log only.
