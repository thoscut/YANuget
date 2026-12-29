# Troubleshooting

When a client fails, the status code it prints says most of what went wrong.
YANuget sends the reason for every `4xx` as the HTTP reason phrase, which is the
part `dotnet`, `nuget` and `choco` print, so read the whole line. A `5xx` shows a
generic message to the client and the cause in the server log
([Logging](configuration.md#logging)).

## By status code

| Status | Usual cause | What to do |
| --- | --- | --- |
| `400` | The package, its `.nuspec`, the id or the version is malformed; or a symbol package's PDBs do not match the assemblies in its package. | The message names the problem. Versions must be ones NuGet itself accepts; see [Push a package](api.md#push-a-package). |
| `401` | No key or the wrong one; on a read-gated feed, no read credential. | Check which key the action needs: push key to push, read key to restore, admin key for `/admin`. See [Keys per feed](feeds.md#keys-per-feed). |
| `403` | A license policy with `action = "block"`; an id under another feed's `reserved_id_prefixes`; a browser request marked cross-site; attaching or removing a file of a version that is approved in a feed. | Push to the feed that reserves the prefix, or adjust the policy. Files of an approved version are changed with the admin key of every feed that approved it, sent along with the push key (one as Basic credentials, any further ones in `X-YANuget-Admin-Key`); see [Attached files of an approved version](configuration.md#attached-files-of-an-approved-version). |
| `404` on restore | The version is disabled or still pending in this feed, or not in this feed at all. | Look the package up in the feed's admin area. Approve or enable it, or promote it into this feed. |
| `404` on a symbol push | The package the symbols belong to has not been pushed. | Push the `.nupkg` first; `dotnet nuget push` does this in the right order. |
| `406` | The client refused every encoding the server can send (`Accept-Encoding: identity;q=0` and no gzip or brotli). | Let the client accept `gzip`, or drop `identity;q=0`. See [Compression](api.md#compression). |
| `408` | An upload sent nothing for `upload_idle_timeout_secs` (300 s by default). | Look for a stalled network or proxy; raise the timeout if the client pauses legitimately. |
| `409` | The version already exists and overwriting is off, or another feed already stores different content under the same id and version. | If the message says *with exactly this content*, the same build is already there and nothing needs fixing; `dotnet nuget push --skip-duplicate` treats that as success. Otherwise push a new version (for Chocolatey, a package fix version such as `1.2.3.20261015`). Deleting the old one for good and pushing again only helps if no client has it yet, since clients keep the old build in their cache; the message offers it only where it works: with `hard_delete_enabled` (`nuget delete`), or with the feed's admin key (the message gives the whole `yanuget admin --feed … delete … --yes` command), and only while no other feed holds the version and no admin approved it. From the admin page's Approve: the build or its attached files changed since the page was loaded; reload it and review again. |
| `413` | The package is larger than `max_package_size_bytes`, or a reverse proxy's own body limit. | Raise the limit; behind nginx set `client_max_body_size 0;`. See [Reverse proxy](configuration.md#reverse-proxy). |
| `421` | `base_url` is set and the request named another host. | Use the host in `base_url`, or add the name to `allowed_hosts`. Behind a proxy, forward the original `Host`. See [Host validation](configuration.md#host-validation). |
| `429` | The per-IP rate limit was exceeded (*too many requests from this address*). NuGet does not retry, so the restore fails. Or the feed already holds `files.max_open_uploads` unfinished resumable uploads. | Behind a proxy, list it in `trusted_proxies`, otherwise every client shares the proxy's bucket. Raise `rate_limit.max_requests` for large CI farms behind one address. For uploads: finish or delete the open ones, or let them expire. |
| `429` saying *too many failed sign-ins*, even with the right key | Some client at this address (often a CI job after a key change, or anyone behind the same NAT or proxy) keeps sending a wrong key, and `rate_limit.max_failed_auth` locked the address out. The server logs `client locked out after too many failed sign-ins` with the address, once, when the lockout starts; if it adds that `X-Forwarded-*` headers were ignored, the address is a proxy that `trusted_proxies` does not list. | Find and fix the client with the old key; the lockout ends when the window (`rate_limit.window_secs`) passes. Behind a proxy, list it in `trusted_proxies` so one client does not lock out the rest. |
| `507` | The upload would leave less than `min_free_disk_bytes` (2 GiB by default) free, counting the space promised to uploads, mirror downloads and inbox imports still in progress and to resumable uploads active in the last hour. Or the feeds of the push key would together hold more than `files.max_upload_space_percent` of the free space (unfinished resumable uploads, and pushes and `PUT`s in progress), which a single resumable upload larger than that share does on its own. The client sees only `507`. | The server log's `request failed` line says how much is free and how much is promised to what, and names `files.max_upload_space_percent` when the share was the cause. Free space on the storage volume, delete an abandoned resumable upload (`DELETE` on its location), or lower `min_free_disk_bytes`. For the share: raise `files.max_upload_space_percent` (`100` is no cap), or upload the file in one `PUT`. See [Free space](large-packages.md#free-space). |

## Common problems

### "The SSL connection could not be established"

The client does not trust the server's certificate. With the default
self-signed certificate, see [Trusting the default certificate](clients.md#trusting-the-default-certificate).
If the certificate is trusted but the name does not match, the name the client
used is not on the certificate; see
[Names on the certificate](clients.md#names-on-the-certificate). With the
generated certificate, it was probably created before `base_url` was set:
delete `{data_dir}/tls/` and restart.

### `NU1302` or `NU1803`: the source uses `http://`

NuGet warns about a source on plain HTTP (`NU1803`), and recent .NET SDKs
refuse it outright (`NU1302`). For a server only you use, mark the source with
`allowInsecureConnections="true"` in `nuget.config`, as
[Plain HTTP for a local try-out](clients.md#plain-http-for-a-local-try-out)
shows. For a server others use, turn TLS back on, or put it behind a reverse
proxy with a certificate ([TLS](configuration.md#tls)).

### Restore works, but URLs point at the wrong host or `http://`

The URLs the service index hands out come from `base_url`, or, without it, from
the request. Set `base_url` to the public address. Behind a TLS-terminating
proxy, also list the proxy in `trusted_proxies` so its `X-Forwarded-Proto` is
honoured; see [Reverse proxy](configuration.md#reverse-proxy).

### A pushed package does not show up

* In a feed with `requires_approval`, it is pending until approved in `/admin`.
* Search hides unlisted versions; restore by exact version still works.
* With several feeds, check that the client pushed to the feed it reads from:
  every feed has its own URL (`/{feed}/v3/index.json`).

### A promoted version does not appear in the next feed

Promotion adds the version to the feed named in `promotes_to`. The notice on
the package page after promoting says which: added, pending in the target, or
already there. If that feed has `requires_approval`, the version waits there as
pending; the notice links to the target's admin page, where it is approved. A version that was unlisted or disabled in the source feed
keeps that state. See [Release rings](feeds.md#release-rings).

### The mirror does not return a package

* Mirroring is best-effort: an upstream outage, a timeout or a version over
  `max_package_size_bytes` is a cache miss, logged on the server.
* A version deleted from the mirror feed is never fetched again; push it to
  the feed to bring it back.
* Only the newest `max_versions_per_package` versions (50) are fetched on a
  miss, plus the one the client asked for.
* An upstream on a private address needs `allow_private_upstream = true`.

See [Configuration → Feeds](configuration.md#feeds) for the limits.

### A renamed feed looks empty, or a push answers `409`

The versions belong to the feed's old name in the database. The server and
`yanuget config check` warn about versions of a feed the configuration no
longer declares; move them with `yanuget feeds rename`, or clear them with
`yanuget feeds remove`. See [`yanuget feeds`](cli.md#yanuget-feeds).

### The server refuses to start

The error names the setting. Typical causes: an environment variable that does
not parse (`YANUGET_PORT=5k`, `YANUGET_TLS_ENABLED=maybe`), only one of
`tls_cert_path` / `tls_key_path`, a `promotes_to` naming a feed that does not
exist, a feed named after one of the server's own paths, or a `[feeds.dev.mirror]`
table instead of `[feeds.mirror]`. A database written by a newer release is
refused by an older one; restore the backup taken before the upgrade. A key or
token variable that is set but blank (`YANUGET_API_KEY=`, often a Compose
`${UNSET}`) is an error too: unset it, or give it a value. So is a blank
`token = ""` under `[monitoring]` in the file, what a template writes for an
empty variable, even with `enabled = false`: remove the line, or give it a
token.

`cannot listen on 0.0.0.0:5000: the port is already in use` means another
program has the port, or another YANuget. On macOS 12 and later that is often
the AirPlay Receiver, which takes port 5000 (turn it off under System Settings,
General, AirDrop & Handoff). Or choose another port with `port` in the
configuration or `YANUGET_PORT`; with Docker, map another host port instead
(`-p 8080:5000`), and use that port in every URL. Ports below 1024 need root or
`CAP_NET_BIND_SERVICE`.

`… yanuget.db.lock is locked` means something else is using the same data:
another server, or a `restore`, `feeds rename` or `feeds remove` that has not
finished. Stop it first; with containers, look for another container that
mounts the same volume. The lock is released when its process exits, however
it exits, so there is no stale lock file to delete. See
[Offline commands and a running server](cli.md#offline-commands-and-a-running-server).

### Admin actions answer `400`

Admin `POST`s need the CSRF token the admin page embeds. Scripts must send it as
`X-CSRF-Token`; see [CSRF](api.md#csrf) and the
[`curl` example](feeds.md#scripting-promotion-and-approval). Copying or moving into a feed other
than this feed's `promotes_to` target also needs credentials valid for that
feed.

## Getting more detail

```bash
RUST_LOG=info,yanuget=debug,tower_http=debug yanuget --config yanuget.toml
```

logs each request with its status. The `/settings` page shows the policy each feed is actually running with.
