# Command line

YANuget is a single binary, `yanuget`. Without a sub-command it runs the
server; the sub-commands import packages, back up and restore the data, act on
versions in a running server, check a configuration and probe health.

```text
yanuget [--config <path>] [<command>]

Commands:
  migrate      Copy every package from another NuGet server into a feed
  healthcheck  Exit 0 if the local server is ready, 1 if not
  backup       Back up database, packages and TLS pair while the server runs
  restore      Restore a backup into the data directory (server stopped)
  admin        Promote, approve, enable, disable, pin, unpin, relist or delete a version
  config       Work with the configuration (config check)
  feeds        Rename or remove what a feed no longer configured left behind
  help         Print help for the server or a command

Options:
  -c, --config <path>  TOML configuration file [env: YANUGET_CONFIG]
  -h, --help           Print help
  -V, --version        Print the version
```

`--config` applies to every command and goes before it
(`yanuget --config x.toml backup …`), so every command reads the same file,
and the same `YANUGET_*` overrides, as the server.

| Command | Reference |
| --- | --- |
| `migrate` | [Bulk migration](migrate.md) |
| `healthcheck` | [below](#yanuget-healthcheck) |
| `backup`, `restore` | [Backup, restore and moving hosts](backup.md) |
| `admin` | [Admin command line](admin-cli.md#acting-on-a-version) |
| `config check` | [Admin command line](admin-cli.md#checking-a-configuration) |
| `feeds rename`, `feeds remove` | [below](#yanuget-feeds), and [Renaming or removing a feed](feeds.md#renaming-or-removing-a-feed) |

## Running the server

```bash
yanuget --config /etc/yanuget/yanuget.toml
```

Settings come from the built-in defaults, then the file, then `YANUGET_*`
environment variables; see [Configuration](configuration.md). A value that does
not parse, or a contradictory combination, stops startup with an error that
names the setting.

Once the port is bound, the server prints where it can be reached:

```text
  YANuget 0.11.0

    Gallery        https://localhost:5000/
    Service index  https://localhost:5000/v3/index.json
    Documentation  https://localhost:5000/docs/
    Feeds          default
    Data           ./data
```

With `[[feeds]]` each feed has a service index line of its own, under its name
(`/dev/v3/index.json`); there is none at the root. An `Admin` line names the
admin area of each feed that has an admin key (`https://localhost:5000/admin`).
With `base_url` set, the URLs start with it. A warning follows if any feed
accepts pushes without a push key, naming the feeds when there are several.

A build that is not of a release tag shows the commit it was built from after
the version, here, in `yanuget --version` (`0.11.0+48e5910`), in
`/health/status` and `/metrics`, and in a backup's `backup.json`, so a bug
report says which build it is about. The web pages' footer and the user agent
of outgoing requests give the release alone.

Logging goes to standard output and is controlled with `RUST_LOG`
([Logging](configuration.md#logging)).

On first start against an existing database, the schema is migrated to the
current version before the port opens. Back up the data directory before
upgrading; see [Upgrading](deployment.md#upgrading).

### Stopping

`Ctrl-C` or `SIGTERM` stops the server gracefully: it stops accepting
connections, lets requests in progress and background work finish for up to ten
seconds, then exits. A transfer still running after that is cut off; an upload
cut off this way is discarded, never stored half-written.

### Offline commands and a running server

`restore`, `feeds rename` and `feeds remove` write to the database and the
package store behind a server's back, outside the locks it takes, so they
refuse while one uses the data. Two checks:

- A running server holds a lock on `<database_path>.lock` (`yanuget.db.lock`
  in `data_dir` by default) until it exits. The commands take the same lock
  for as long as they work, so a server started meanwhile refuses to start
  too, and so does a second server on the same data. It is an advisory lock
  (`flock` on Unix, `LockFileEx` on Windows) that the system releases when a
  process ends, so a crash leaves nothing to clean up. It covers a server in
  another container that mounts the same volume, or one that does not answer
  on loopback. On a file system that does not support locks, such as some
  network mounts, a warning says so and only the second check is left.
- The command asks the configured port on this machine (`/health/ready`
  through loopback) and refuses when anything answers. That also catches a
  server of a release before this lock.

A `--dry-run` of `feeds rename` or `feeds remove` takes neither: it opens the
database read-only, as `config check` does, and does not migrate it, so it can
look at the database of a server of another release.

## `yanuget migrate`

Copies every package from another NuGet v3 server into a local feed, with live
progress. It opens the same data directory and database as the server; run it
against a stopped server, or one nobody is pushing to at the time.

```bash
yanuget migrate --source https://old-server/v3/index.json --feed default
```

All options, authentication and resumption are described in
[Bulk migration](migrate.md).

## `yanuget healthcheck`

Requests the readiness endpoint (`/health/ready`) of the server on this machine, using
the port and scheme from the configuration, and exits `0` if it answers `200`
and `1` otherwise. It does not verify the certificate (it talks to its own
process over loopback) and ignores proxy settings. The container image uses it
as its `HEALTHCHECK`; elsewhere it fits any supervisor that runs a command:

```bash
yanuget --config /etc/yanuget/yanuget.toml healthcheck || echo "not ready"
```

For Kubernetes, probe the HTTP endpoints directly; see
[Kubernetes probes](deployment.md#kubernetes-probes). For a status with detail
(mirror upstreams, for one) and Prometheus metrics, see
[Monitoring](configuration.md#monitoring).

## `yanuget backup` and `yanuget restore`

`backup` copies the database, the package store and the self-signed TLS pair
into a directory while the server keeps running; run again into the same
directory, it copies only what changed. `restore` puts such a backup back into
the configured data directory, with the server stopped. Both, and moving a
server to a new host with them, are described in
[Backup, restore and moving hosts](backup.md).

## `yanuget admin`

Promotes, approves, enables, disables, pins, unpins, relists or deletes a version through
a running server's admin area, from a shell or a pipeline:

```bash
yanuget admin --feed stage promote Contoso.Utils 1.4.0
```

See [Admin command line](admin-cli.md).

## `yanuget config check`

Loads the configuration as the server would and checks what it points at (the
TLS certificate and key belong together and carry the configured host, mirror CA
bundles parse, promotion targets exist, the database holds no versions for a
feed the configuration lacks), then exits `1` on any error. Run it before
restarting with a changed configuration; see
[Checking a configuration](admin-cli.md#checking-a-configuration).

## `yanuget feeds`

Memberships are stored under the feed's name. A feed renamed or taken out of
the configuration leaves its versions behind under the old name, where nothing
serves them; the server warns about them at startup, and so does
`config check`. These commands deal with them:

```text
yanuget feeds rename <old> <new> [--dry-run] [--keep-approval | --hold-for-approval]
yanuget feeds remove <name> [--dry-run] [--yes]
```

- `rename` gives the versions recorded under `<old>` to `<new>`, with their
  state (listed, enabled, pending, pinned, downloads), the record of versions
  deleted from it, and resumable uploads in progress. `<new>` must be a
  configured feed and `<old>` must not be. It refuses when both hold the same
  version; delete it from one of them first.

  A rename is not a push or a promotion: `<new>`'s `requires_approval`,
  license policy and `reserved_id_prefixes` are not applied to the versions
  it moves, which keep the state they had. So that a slip (`staging` typed
  for `old-production`) cannot make what an ungated feed approved on arrival
  visible in a gated one, a rename into a feed with `requires_approval` that
  would carry approved versions needs `--keep-approval` (the feed was only
  renamed) or `--hold-for-approval` (every version moved arrives pending, to
  be approved again). `--dry-run` says how many are approved, pending and
  disabled.
- `remove` drops everything recorded under `<name>`, which must not be
  configured, and, as retention does, deletes the packages, attached files and
  symbols of versions no other feed holds. It cannot be undone and needs
  `--yes`.

With `--dry-run`, either command only prints what it would do. Otherwise both
refuse while a server uses the data: stop it first, run the command, then
start it again; see [Offline commands and a running server](#offline-commands-and-a-running-server).

```bash
systemctl stop yanuget
sudo -u yanuget yanuget --config /etc/yanuget/yanuget.toml feeds rename prod production
systemctl start yanuget
```

In a container, `docker compose exec` is refused because the server is
running in it. Stop the service and run the command in a one-off container on
the same volume, as for [restore](backup.md#in-a-container). Stop it first:
from 0.10.0 on the command refuses while a server holds the data lock on that
volume, but an older release's image only asks its own loopback address, and
in a one-off container there is no server to find:

```bash
docker compose stop yanuget
docker compose run --rm --no-deps yanuget feeds rename prod production
docker compose start yanuget
```
