# Backup, restore and moving hosts

`yanuget backup` writes a consistent copy of everything the server keeps (the
database, the package store and the self-signed TLS pair) into a directory,
**while the server keeps running**. `yanuget restore` puts it back, and
[Testing a backup](#testing-a-backup) rehearses that before you need it. Moving
a server to a new host is a backup on the old one and a restore on the new one.

## Taking a backup

```bash
# As the user the service runs as, with the service's configuration.
sudo -u yanuget yanuget --config /etc/yanuget/yanuget.toml backup /srv/backup/yanuget
```

The command reads its data directory from that file, not from the service's
environment, so the file needs the absolute `data_dir` the server uses
(`data_dir = "/var/lib/yanuget"` under the systemd unit, see
[systemd](deployment.md#systemd)). A relative one is resolved against the
directory you run the command from; when no database is there, the backup
stops and says so. The summary names the directory it backed up.

The directory is created if needed, and must not be inside the data directory
(a backup on the same disk goes with it), nor inside the package store or
contain it when `storage_path` points elsewhere (the copy would recurse into
itself). It ends up holding:

```
/srv/backup/yanuget/
├── backup.json     manifest: when, what, how much; written last
├── yanuget.db      database snapshot, a single self-contained file
├── packages/       the package store, file for file
└── tls/            the self-signed certificate pair, if the server uses one
```

**Re-running into the same directory is incremental.** Stored files are never
rewritten in place, so a file that is already in the backup with the same size
and modification time is skipped; only new and replaced files are copied, and
files the server no longer has are removed. The first backup of a 50 GB store
copies 50 GB; the next one copies what was pushed since.

### Why it is consistent while the server runs

The database and the files must match: a database row whose `.nupkg` is not in
the backup is worse than either one missing. Copying `yanuget.db` with `cp` or
`rsync` while the server runs can capture a torn state (the database is in WAL
mode, and the latest commits live in `yanuget.db-wal`), and copying the files
at a different moment from the database can miss a package either way.

`yanuget backup` works in this order:

1. **Snapshot the database** with SQLite's `VACUUM INTO`, which reads one
   committed state and does not block the server's writes.
2. **Copy the package store.** Each file goes to a temp name, is synced, and is
   renamed into place, so the backup never holds a partial file. In-flight
   uploads (`.uploads/`) and a running migration's downloads (`.migrate/`) are
   skipped.
3. **Check every file the snapshot references** is in the backup with the size
   the database recorded, and every file this run copied with the hash it
   recorded. A push between steps 1 and 2 only leaves an extra file, which is
   harmless. A delete, an overwrite or a retention run in that window can take
   away or replace a file the snapshot still lists, and then the pass runs
   again: a fresh snapshot and an incremental copy, which takes seconds.
   (Only the copied files are hashed, so the next run stays incremental: a
   skipped file was already in the backup before the snapshot was taken. The
   first backup hashes everything it copies, which reads the store a second
   time.)
4. **Put the snapshot in place**, remove files the server no longer has, copy
   the TLS pair, and write `backup.json`. A file the snapshot references stays
   even when the live store has lost it: a repeated backup keeps the copy an
   earlier run made, counts it as backed up rather than missing, and logs a
   warning naming it.

A file still missing after three passes, and with no copy from an earlier
run in the backup, is missing from the live store too,
or its bytes there do not match the database. The backup completes, lists it
under `missing` in `backup.json`, and prints a warning: it is a faithful copy
of a server that has a problem, not a backup that hides one.

Resumable uploads that were unfinished at backup time are not included; a
client resuming one after a restore starts it over.

The backup directory should be writable only by the user `yanuget backup`
runs as: the backup does not follow links it finds there, and makes its
database snapshot in a private directory of its own, but it cannot guard
against someone else swapping directories in it while a run is under way.

### What it does not include

- The configuration file (`yanuget.toml`). Back it up with the rest of `/etc`;
  it holds the keys.
- A certificate and key configured with `tls_cert_path` / `tls_key_path`. Only
  the self-signed pair under `data_dir/tls` is included; the command reminds
  you when the server uses its own pair.
- The SSH inbox (`files.inbox_dir`): files only pass through it.

### An interrupted backup

`backup.json` is removed when a run starts and written when it ends, so a
directory without it is not a complete backup, and `yanuget restore` refuses
it. Run `yanuget backup` again: it picks up where the last run stopped. The
previous snapshot stays in place until the new one is complete, so even an
interrupted run leaves a database whose files are all there (plus some
newer ones).

Two runs into the same directory at once are refused; the second one exits
with an error.

### Scheduling and keeping several

A nightly systemd timer, running as the service user:

```ini
# /etc/systemd/system/yanuget-backup.service
[Unit]
Description=YANuget backup

[Service]
Type=oneshot
User=yanuget
Group=yanuget
ExecStart=/usr/local/bin/yanuget --config /etc/yanuget/yanuget.toml backup /srv/backup/yanuget
```

```ini
# /etc/systemd/system/yanuget-backup.timer
[Unit]
Description=Nightly YANuget backup

[Timer]
OnCalendar=*-*-* 02:30
Persistent=true

[Install]
WantedBy=timers.target
```

```bash
systemctl daemon-reload
systemctl enable --now yanuget-backup.timer
```

The command exits non-zero when the backup fails, so the unit's failure shows
up in `systemctl --failed` and whatever watches it.

One directory holds one backup. To keep several, take a hard-link copy of it
after each run: unchanged files then cost no space, and the next run cannot
change the copy, because it replaces files by renaming new ones over them
rather than writing into them.

```bash
cp -al /srv/backup/yanuget /srv/backup/yanuget.$(date +%F)
```

A filesystem snapshot (ZFS, btrfs, LVM) of the backup directory works the same
way. To get the backup off the machine, `rsync -a --delete` the directory
somewhere else once the command has finished.

## Restoring

The server must be stopped: the database file is replaced underneath it, and
`yanuget restore` refuses to run while a server holds the data lock or answers
on the configured port (see
[Offline commands and a running server](cli.md#offline-commands-and-a-running-server)).

```bash
systemctl stop yanuget
sudo -u yanuget yanuget --config /etc/yanuget/yanuget.toml restore /srv/backup/yanuget
systemctl start yanuget
```

It restores into the locations the configuration names (`data_dir`, or
`storage_path` and `database_path` if set), so a backup taken from one layout
restores into another, and prints them when it is done. They must be absolute
paths: a relative `data_dir` would be resolved against the directory the
command runs in, so `restore` refuses it and asks for an absolute `data_dir`
in the file it is given with `--config`. The package store is copied first and the database last,
and any `-wal`/`-shm` files left by the previous database are removed so they
cannot be replayed into the restored one. The database is then opened the way
the server opens it, which brings a backup taken by an older version up to the
current schema.

By default the target must be empty, and `restore` stops when it is not. To
replace existing data, run it again with `--force`: the database is replaced,
and the package store is made to match the backup exactly, which **deletes
versions the backup does not have**, such as those pushed after it was taken.
Before it changes anything, `--force` lists them:

```text
The target already holds data (/var/lib/yanuget/yanuget.db, /var/lib/yanuget/packages).
The backup is from 2026-12-29 13:21 UTC (2 h 5 min ago) and holds 3 package versions.
Everything done since then is undone: pushes, approvals, pins, disabled and promoted versions, attached files.
The data directory holds 4 package versions (5 feed entries); 2 feed entries are not in the backup and will be lost:
  Contoso.Utils 1.2.0 (dev)
  Contoso.Utils 1.1.0 (stable; the version stays in dev)
Replace it with the backup? [y/N]
```

A version in two feeds is one package version and two feed entries, as
`backup` counts them. An entry whose version the backup holds in another
feed, such as a promotion since the backup, loses only that entry. A backup
more than a week old is pointed out, and a live database that cannot be read
is said so: it does not stop the restore, since replacing it is what a
restore is for.

It asks on a terminal; without one (a script, `docker run` without `-it`) it
stops there, and `--yes` goes on without asking. Push a lost version again
afterwards, or take a fresh backup first if it should be kept. Every file is copied
from the backup, even one that already has the same size and modification
time, so a live file damaged in place is replaced too. A backup inside the
package store, or one containing it, is refused.

Run it as the service user, so the restored files belong to the server. If you
restore as root, `chown -R yanuget:yanuget` the data directory afterwards.

## Testing a backup

A backup that has never been restored is a hope, not a backup. Rehearse the
restore before you need it, after each upgrade and every few months: into a
throwaway directory on the same host, with the live server left running. How
long it takes is roughly how long a real restore will take.

As root, with the paths of your installation
([Taking a backup](#taking-a-backup) shows them):

```bash
T=/var/tmp/yanuget-restore-test          # must not exist yet
install -d -o yanuget -g yanuget "$T"

# The live configuration, but every place it writes moved into $T and the
# server on another port, reachable from this host only, by 127.0.0.1. Leave
# out YANUGET_FILES_INBOX_DIR when the configuration has no files.inbox_dir.
try() {
  sudo -u yanuget env \
    YANUGET_HOST=127.0.0.1 YANUGET_PORT=5099 YANUGET_ALLOWED_HOSTS=127.0.0.1 \
    YANUGET_DATA_DIR="$T/data" \
    YANUGET_STORAGE_PATH="$T/data/packages" \
    YANUGET_DATABASE_PATH="$T/data/yanuget.db" \
    YANUGET_FILES_INBOX_DIR="$T/inbox" \
    yanuget --config /etc/yanuget/yanuget.toml "$@"
}
sudo -u yanuget mkdir "$T/inbox"

time try restore /srv/backup/yanuget     # no --force: the target is empty
try &                                     # the restored copy, on port 5099
```

`restore` prints the locations it wrote to: all of them must be under `$T`. If
one is not, stop and check the configuration for another path setting.
`YANUGET_ALLOWED_HOSTS` lets the copy answer to `127.0.0.1`: with `base_url`
set it would answer `421` to any other name than the public one.

Then check that the copy serves what the live server does. Fetch the service
index, and one package from both servers and compare them. Set the two
addresses first: the copy speaks `http://` when the configuration has
`tls_enabled = false`, and with several feeds both URLs end in `/{feed}`:

```bash
LIVE=https://nuget.example.com      # the live server, as its clients reach it
COPY=https://127.0.0.1:5099         # the copy

curl -fsk "$COPY/v3/index.json" > /dev/null && echo "index ok"
p=v3/package/contoso.hello/1.0.0/contoso.hello.1.0.0.nupkg   # one of yours, lower case
curl -fsk "$COPY/$p" -o copy.nupkg && curl -fsk "$LIVE/$p" -o live.nupkg && sha256sum copy.nupkg live.nupkg
```

The two hashes must match. A download that fails stops the line with curl's
error and prints no hash, so an empty answer cannot pass for a match. A feed
with a `read_api_key` answers `401` to both downloads: add
`-u "any:$READ_KEY"` to each, with the feed's read key as the password (the
user name is not checked). Pick a version pushed shortly before the backup: it
shows that the backup is recent, not only that it opens. Finally, stop the copy and remove it:

```bash
kill %1
wait
rm -rf "$T" copy.nupkg live.nupkg
```

**In a container**, the copy gets a new, empty volume of its own and another
published port, with the image of the live version. Pass it the configuration
the live container uses: `--env-file live.env` below stands for the live
container's `-e` options, `--env-file` and `YANUGET_CONFIG` mount, and
`-e YANUGET_ALLOWED_HOSTS=127.0.0.1` lets the copy answer to `127.0.0.1`, as
above:

```bash
docker volume create yanuget-test
docker run --rm --env-file live.env -v yanuget-test:/data -v /srv/backup/yanuget:/backup:ro \
  ghcr.io/thoscut/yanuget:X.Y.Z restore /backup      # no --force: the volume is empty
docker run -d --name yanuget-test -p 127.0.0.1:5099:5000 -v yanuget-test:/data \
  --env-file live.env -e YANUGET_ALLOWED_HOSTS=127.0.0.1 ghcr.io/thoscut/yanuget:X.Y.Z
```

Compare it with the commands above (`COPY=https://127.0.0.1:5099`), then
remove it:

```bash
docker rm -f yanuget-test
docker volume rm yanuget-test
```

## In a container

The image's entrypoint is `yanuget`, and the server is the container's main
process, so the two commands run differently. The backup directory needs a
volume of its own, outside `/data`, writable by the image's user (uid 10001).
Add it to the service from [Docker Compose](deployment.md#docker-compose):

```yaml
services:
  yanuget:
    # ... as before ...
    volumes:
      - yanuget-data:/data
      - /srv/backup/yanuget:/backup   # chown 10001 on the host
```

**Backup** runs inside the running container, next to the server:

```bash
docker compose exec yanuget yanuget backup /backup
```

**Restore** cannot run there: the server would have to stop, and stopping it
stops the container. Stop the service and run the restore in a one-off
container of the same service, which gets the same volumes, environment and
configuration but publishes no ports:

```bash
docker compose stop yanuget
docker compose run --rm --no-deps yanuget restore /backup
docker compose start yanuget
```

Stop the service first. From 0.10.0 on the restore refuses while a server
holds the [data lock](cli.md#offline-commands-and-a-running-server) on the
volume, but an older release's image, the one you use to roll back an upgrade,
only looks for a server on its own loopback address, and in a one-off
container there is none to find. Into a volume that already holds data the
restore stops and says so; add `--force` then, read the versions it lists as
lost, and answer its question (`docker compose run` gives it a terminal).
Releases up to 0.10.0 neither list nor ask: `--force` replaces the data
straight away.

Without Compose, the same with `docker run`, passing the configuration the
server uses (its `-e`, `--env-file` and `YANUGET_CONFIG` mount) as well:

```bash
docker stop yanuget
docker run --rm -it -v yanuget-data:/data -v /srv/backup/yanuget:/backup \
  ghcr.io/thoscut/yanuget:X.Y.Z restore /backup
docker start yanuget
```

Use the image of the version that should serve the restored data: an older
release's image to roll back an upgrade (see
[Upgrading](deployment.md#upgrading)), the current one otherwise.

## Moving to a new host

With `yanuget backup` the move is short and safe at any size. The old server
keeps serving until the last minute:

```bash
# 1. Old host, server running: take a full backup. This is the long part.
sudo -u yanuget yanuget --config /etc/yanuget/yanuget.toml backup /srv/backup/move

# 2. Copy it to the new host. Repeat 1 and 2 as often as you like; each
#    round only moves what changed.
rsync -a --delete /srv/backup/move/ newhost:/srv/backup/move/

# 3. Old host: stop the server, take a final backup (seconds, since only the
#    last changes are copied) and copy it over.
systemctl stop yanuget
sudo -u yanuget yanuget --config /etc/yanuget/yanuget.toml backup /srv/backup/move
rsync -a --delete /srv/backup/move/ newhost:/srv/backup/move/

# 4. New host: install the binary and configuration (with an absolute
#    data_dir), restore and start.
sudo -u yanuget yanuget --config /etc/yanuget/yanuget.toml restore /srv/backup/move
systemctl start yanuget
```

Stopping the server for step 3 is what makes the move lossless: no push can
land on the old host after the final backup. Then point DNS (or the clients)
at the new host. Remember what the backup does not include: copy
`yanuget.toml`, and the certificate and key if they are configured, and make
sure the new host's certificate covers the names and addresses clients use
(see [TLS](configuration.md#tls)). **Mirror feeds on other hosts** that
read through this server need their `mirror.upstream` (and `mirror.ca_cert_path`, for an internal
CA) updated if the URL or the
certificate changes.

### Without `yanuget backup`

Older versions have no backup command. Copying the data directory with
`rsync` works, but only for a final copy taken with the server stopped:

```bash
# While running: moves the bulk of the packages, not consistent on its own.
rsync -a --delete /var/lib/yanuget/ newhost:/var/lib/yanuget/

# Stopped: the final pass, which also brings over yanuget.db-wal.
systemctl stop yanuget
rsync -a --delete /var/lib/yanuget/ newhost:/var/lib/yanuget/
```

Copy `yanuget.db` and its `-wal` and `-shm` files together, from a stopped
server. A database copied from a running server can be torn, and a database
without its `-wal` file is missing its latest commits.

## Moving from another NuGet server

To bring packages over from BaGet, BaGetter or any other NuGet V3 server, use
[`yanuget migrate`](migrate.md): it copies every package over HTTP into a
running YANuget. Once that is done, back the new server up as above.
