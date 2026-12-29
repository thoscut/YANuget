# Admin command line

`yanuget admin` acts on one version through a running server's admin area —
the same actions as the buttons in `/admin`, from a shell, a CI job or a
deployment script. `yanuget config check` checks a configuration before the
server is started with it.

## Acting on a version

```bash
yanuget admin --feed stage promote Contoso.Utils 1.4.0
yanuget admin --feed production approve Contoso.Utils 1.4.0
```

| Action | What it does |
| --- | --- |
| `promote ID VERSION` | Copy the version into the feed's `promotes_to` feed. |
| `approve ID VERSION` | Release a version that is pending in this feed. |
| `disable` / `enable ID VERSION` | Hide a version from clients, or show it again. |
| `pin` / `unpin ID VERSION` | Keep a version from retention, or let it go. |
| `relist ID VERSION` | List a version a client's `nuget delete` unlisted. |
| `delete ID VERSION --yes` | Remove the version from this feed. Cannot be undone. |

Each prints one line on success and exits `0`; on failure it prints the
server's reason (`feed dev has no promotes_to feed, so there is nothing to
promote to; …`, the target's license policy, …) and exits `1`. The line names the feed when there are several
(`approved Contoso.Utils 1.4.0 in feed production`), and says when nothing
changed because the version already was in that state
(`Contoso.Utils 1.4.0 was already approved in feed production; nothing
changed`, still exit `0`). `approve` in a feed without `requires_approval`
says so, and names the feed that has it when there is exactly one
(`feed dev does not require approval, …; nothing changed. Did you mean --feed
stable?`). A promotion into a feed with `requires_approval` says that the
version is pending there.

### Which server, which key

On the server's own machine, nothing else is needed when the configuration
holds the admin key: with no `--url`, the command reads the same
configuration the server does (`--config` or `YANUGET_CONFIG`, then the
`YANUGET_*` environment of the shell it runs in), connects to the configured
port on this machine, and takes the feed's admin key from it. It asks for the
server by its `base_url` host, so `allowed_hosts` still lets it in, and does
not check the certificate, since the connection never leaves the machine. A key the service gets from
its environment, such as `YANUGET_ADMIN_API_KEY` in the systemd unit's
`secrets.env`, is not in that shell: pass `--admin-key-file` or
`YANUGET_ADMIN_KEY`, or run the command in the unit's environment (see
[Commands you run by hand](deployment.md#commands-you-run-by-hand)).

From anywhere else, name the server and supply the key:

```bash
export YANUGET_ADMIN_KEY="$(cat ~/.config/yanuget/admin.key)"
yanuget admin --url https://nuget.example.com --ca-cert /etc/ssl/internal-ca.pem \
    --feed stage promote Contoso.Utils 1.4.0
```

- `--url` (or `YANUGET_ADMIN_URL`) is the address clients use, without the
  feed; `--feed` adds `/{feed}`. Without `--feed` the command acts on the root
  feed, which is right only for a server with no `[[feeds]]`; against one
  with several feeds it says so and lists those anyone can read.
- The key comes from `--admin-key-file`, else `YANUGET_ADMIN_KEY`, else the
  configuration. There is no flag for the key itself: a value on the command
  line is visible to every local user in `ps`. When the server refuses the
  key, the message says which of these it came from. Correct that one before
  trying again: every wrong key counts toward `rate_limit.max_failed_auth`,
  and once that is spent the address is locked out until the window ends,
  the right key included.
- `--ca-cert` adds a PEM bundle of CA certificates to the system's, for a
  server with a certificate from an internal CA.

The command reads the CSRF token from the package's admin page and sends it
with the action, as [the HTTP API](api.md#csrf) requires.

## Checking a configuration

```bash
yanuget --config /etc/yanuget/yanuget.toml config check
```

loads the configuration exactly as the server would (the file, then the
`YANUGET_*` environment, [key files](configuration.md#keys-from-the-environment-or-a-file)
included) and then opens what the server would only open later. It sees the
environment it runs in, not the server's: to check a systemd service whose
keys are in `secrets.env`, run it as shown in
[Commands you run by hand](deployment.md#commands-you-run-by-hand).

What it checks:

- every value parses, feed names are valid and unique, and every
  `promotes_to` names a configured feed;
- the TLS certificate and key files parse, and the key belongs to the
  certificate;
- the certificate names the `base_url` host and each of `allowed_hosts`
  (a warning for each it does not — clients connecting by that name refuse it);
- each mirror's `ca_cert_path` holds at least one certificate;
- a mirror with `proxy` and without `allow_private_upstream` is a warning:
  the proxy resolves the upstream's host names itself, so have it refuse
  private destinations too;
- feeds without a push key, and keys (and `monitoring.token`) shorter than 32
  characters, are reported as warnings;
- `YANUGET_*` variables that are not a setting (a typo such as
  `YANUGET_ADMIN_APIKEY` would otherwise be ignored without a word);
- `[monitoring]` enabled without a token, which leaves `/metrics` and
  `/health/status` open;
- a key in two roles (admin, push, read, preview), with what it gives away;
  a retention `keep_latest_*` of `0`, with what it keeps; retention enabled
  without a limit, which deletes nothing;
- `pending-only` without `requires_approval`, and a feed's file types that
  are empty or can never match;
- a relative `data_dir`, `storage_path` or `database_path` is a warning: the
  commands you run by hand (`backup`, `restore`, `feeds`) resolve it against
  the directory they run in, and `restore` refuses it;
- when the database can be read, versions it holds for a feed the
  configuration does not have (one renamed or taken out) are reported as a
  warning, with the [`yanuget feeds`](cli.md#yanuget-feeds) command that deals
  with them. The database is only read; when there is none yet, or it cannot be
  opened, a note says so.
- a feed with `prune_on_push` and retention limits gets a note: each push
  deletes older versions right away, even while you preview the rules with
  `interval_hours = 0`.

A warning that applies to several feeds alike is given once, naming them, and
the startup log gives the same warnings in the same words.

It prints `error:`, `warning:` and `note:` lines, then `configuration ok` (with
the number of warnings, if there were any: `configuration ok, with 3
warnings`), and
exits `1` if there was any error — so it can run as `ExecStartPre=` in a
systemd unit, or in the pipeline that deploys the file. A value that does not
parse or validate stops the check at that first error, and it says so; fix it
and run the check again until it ends with `configuration ok`.
