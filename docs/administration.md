# Gallery and admin area

YANuget has two sets of HTML pages: the **gallery**, which anyone who may read
the feed can browse, and the **admin area**, where an operator moderates
versions. Both are served by the binary itself and load nothing from outside
the server. The endpoints behind them are listed in the [HTTP API](api.md#web-gallery-html).

## The gallery

The gallery is the feed's home page (`/`, or `/{feed}/` with several feeds):

* **Package list** with a search box, sortable by downloads, name or last
  update, and paged (`gallery_page_size`, 20 by default).
* **Tags**: every tag links to the packages carrying it; `/tags` shows them all
  as a cloud.
* **Package page**: versions, dependencies, readme, links, whether symbols are
  available, a download link for the `.nupkg`, attached files, and the install
  command for Chocolatey, `dotnet` and `nuget.exe`, in the order
  `primary_client` sets.
* **Statistics** (`/stats`): totals, the most downloaded and the most recently
  published packages.
* **Settings** (`/settings`): the feed's policy in plain words (who may push and
  read, overwrite and delete behaviour, approval and promotion, mirror, license
  policy, retention) and the server version. It never shows keys or paths.

The gallery follows the feed's `read_api_key`. Turn it off, together with the
embedded documentation, with `enable_web_ui = false`; the NuGet endpoints and
the admin area keep working, so approvals and `yanuget admin` do too.

## Turning on the admin area

The admin area exists only when an admin key is configured:

```toml
admin_api_key = "a-long-random-secret"
```

or `YANUGET_ADMIN_API_KEY`, or a feed's own `admin_api_key`. Open `/admin`
(`/{feed}/admin`); the browser asks for credentials: any user name, the admin
key as the password. A package's gallery page links to its admin page
("Manage versions").

The dashboard at `/admin` lists the feed's packages with pending ones first.
Each row carries badges with the number of pending and flagged versions, the
filters **All**, **Pending** and **Flagged** narrow the list
(`/admin?filter=pending`), and long lists are paged.

## Version states

A version in a feed is in one or more of these states. The admin area shows
each one; clients see only what the last column says.

| State | How it gets there | What clients see |
| --- | --- | --- |
| **Listed** | Pushed, approved | In search and restore. |
| **Unlisted** | `dotnet nuget delete` while `hard_delete_enabled` is off | Hidden from search, still restorable by exact version. **List again** in the admin area (or `yanuget admin relist`) undoes it. |
| **Disabled** | **Disable** in the admin area | Nothing: hidden everywhere and not downloadable (`404`) until re-enabled. |
| **Pending** | Entered a feed with `requires_approval` | Nothing, until an admin approves it. |
| **Flagged** | Failed a `license_policy` with `action = "warn"` | Same as listed; the flag is for the operator. |
| **Pinned** | **Pin** in the admin area | No difference; retention keeps it. |

Disable is the tool for a broken or compromised release: unlisting leaves it
downloadable for anyone who asks for that exact version, disabling does not.

## Everyday tasks

Everything below is done on a package's admin page, either with the buttons
next to one version or by ticking several versions and choosing an operation
for all of them.

* **Disable / enable** a version to withdraw it from clients and bring it back.
* **Approve** a pending version in a gated feed. Approve answers `409` when
  a push replaced the build, or its attached files changed, since the page was
  loaded: reload it and review what is there now.
* **Promote** a version into the feed named by `promotes_to`, or **copy** or
  **move** versions to another feed. The page then says what happened in the
  target (added, pending there with a link to approve it, or already there),
  and each row shows whether the next feed holds the version (`in stable`,
  `pending in stable`). See [Feeds and release rings](feeds.md#release-rings).
* **Pin / unpin** a version to keep it from retention.
* **List again** a version a client unlisted with `dotnet nuget delete`.
* **Delete** a version from this feed. When no other feed holds it, its
  package, symbols and attached files are removed from disk. A delete cannot be
  undone; the confirmation says when a version is pinned. In a mirror feed the
  deleted version is not fetched again.
* **Detach** an attached file from a version.

To remove a whole package, tick all its versions and delete them.

After each action the page says what it did, or that the version already was
in that state. The dashboard marks packages with disabled or pinned versions,
and its **Disabled** filter finds every package with a disabled version.

## Internalizer reports

A package that the Chocolatey internalizer rewrote carries a report at
`internalizer/report.json`. When a pending version has one, its admin page
shows it under the version list: the status and its reasons, the upstream
source and hash, the Chocolatey version and image the scripts ran in, each
original download URL with the attached file that replaces it and whether the
script's checksum vouched for it (*verified*) or not (*trust on first use*),
the warnings, and the prelude the install scripts run first.

Before you approve, the page checks the report against the version. A file the
report lists that is not attached, an attached file whose size or SHA-256
differs from the report, a prelude the package lacks, or a report the server
cannot read is listed in a warning, and **Approve** asks for confirmation.
That is what an interrupted run leaves behind, and approving it publishes an
install that fails. Run it again, or attach the missing files, first. The
selection's **Approve** does not check reports.

Everything in a report comes from the package and is shown as text; no URL in
it is a link. A report is read only for the ten newest pending versions, up to
1 MiB, with a prelude of up to 256 KiB. Its schema is version 1, defined in
the `yanuget-pkg` crate (`report` module); fields the server does not know are
ignored, and a report of another schema version is shown as unreadable. A
version without a report looks as it always did.

Every admin action can be scripted: with [`yanuget admin`](admin-cli.md), or as
a `POST` with a CSRF token (see
[Scripting promotion and approval](feeds.md#scripting-promotion-and-approval)
and [Admin area](api.md#admin-area-http-basic-auth)).

## Retention

Retention removes old versions automatically. It is off until you enable it and
set at least one limit:

```toml
[retention]
enabled = true
keep_latest_stable = 10        # per package
keep_latest_prerelease = 5
max_age_days = 180
interval_hours = 0             # set 24 once /admin/retention lists what you expect
```

The newest stable version of a package (or the newest pre-release, if it has no
stable one) is always kept, and pending, disabled and pinned versions are never
deleted by retention. A feed can override the rules in its own
`[feeds.retention]` table.

Before trusting the rules with your packages, start with `interval_hours = 0`
and `prune_on_push = false` (push-time pruning does not wait for the sweep),
and open `/admin/retention`. It shows the rules, what the last cleanup did, and
every version the next cleanup would delete, with the reason and the space it
frees. Set the interval once the list is what you expect. With an interval set,
the first scheduled cleanup runs 15 minutes after startup, never at startup
itself, so a restart with new
rules leaves time to look first. The page says when the next one runs, and
warns above the list when that is less than an hour away. Its button deletes exactly that
list and nothing else; if a push changed the plan in the meantime, nothing is
deleted and the page shows the new plan. All keys are in
[Configuration → Retention](configuration.md#retention).

## Protecting the admin area

* Use a long random admin key, different from the push key.
* The admin area uses HTTP Basic auth, so only reach it over HTTPS.
* Requests a browser marks as cross-site and requests without the CSRF token are
  refused, so a hostile page cannot drive a signed-in browser.
* If the admin area should not be reachable from everywhere, restrict
  `/admin` and `/{feed}/admin` at the reverse proxy.

## Testing a backup

A backup that has never been restored is a hope, not a backup. Rehearse the
restore before you need it, after each upgrade and every few months: into a
throwaway directory on the same host, with the live server left running. How
long it takes is roughly how long a real restore will take.

As root, with the paths of your installation
([Taking a backup](backup.md#taking-a-backup) shows them):

```bash
T=/var/tmp/yanuget-restore-test          # must not exist yet
install -d -o yanuget -g yanuget "$T"

# The live configuration, but every place it writes moved into $T and the
# server on another port, reachable from this host only. Leave out
# YANUGET_FILES_INBOX_DIR when the configuration has no files.inbox_dir.
try() {
  sudo -u yanuget env \
    YANUGET_HOST=127.0.0.1 YANUGET_PORT=5099 \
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

Then check that the copy serves what the live server does. Fetch the service
index, and one package from both servers and compare them (with several feeds,
the URLs start with `/{feed}`):

```bash
curl -fsk https://127.0.0.1:5099/v3/index.json > /dev/null && echo "index ok"
p=v3/package/contoso.hello/1.0.0/contoso.hello.1.0.0.nupkg   # one of yours, lower case
curl -fsk "https://127.0.0.1:5099/$p" | sha256sum
curl -fsk "https://127.0.0.1:5000/$p" | sha256sum   # the live server: must match
```

Pick a version pushed shortly before the backup: it shows that the backup is
recent, not only that it opens. Finally, stop the copy and remove it:

```bash
kill %1 && wait
rm -rf "$T"
```

In a container, do the same with a second container on a new, empty volume and
another published port, as [In a container](backup.md#in-a-container) shows for
the real restore, but without `--force`.
