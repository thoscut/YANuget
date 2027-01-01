# YANuget

**Yet Another NuGet server** — a fast, streaming [NuGet v3](https://learn.microsoft.com/en-us/nuget/api/overview)
server written in Rust, built around one constraint: **handle very large packages
(25 GB and beyond) without ever loading them into memory.**

This documentation is served directly from the running server at `/docs` and is
fully self-contained — it loads no external fonts, scripts or styles, so it works
on an air-gapped network.

## Where to go next

**Guides**

- **[Connecting clients](clients.md)**: `dotnet`, `nuget.exe`, Chocolatey and
  Visual Studio, trusting the default certificate, read-gated feeds and symbols.
- **[Feeds and release rings](feeds.md)**: several feeds on one server,
  promotion and approval, mirroring nuget.org, license policies.
- **[Gallery and admin area](administration.md)**: browsing packages, version
  states, moderation, pinning and retention.
- **[Troubleshooting](troubleshooting.md)**: what each status code means and
  how to fix the common problems.

**Reference**

- **[HTTP API](api.md)**: every endpoint YANuget exposes (service index, push,
  download, registration, search, autocomplete, symbols, attached files, admin).
- **[Configuration](configuration.md)**: all settings and `YANUGET_*`
  environment variables, including TLS, rate limiting, several push keys,
  retention, and multi-feed / mirroring / license-policy options.
- **[Command line](cli.md)**: running the server and every sub-command.
- **[Admin command line](admin-cli.md)**: `yanuget admin`, promoting,
  approving or deleting a version from a script; `yanuget config check`.

**Operations and internals**

- **[Deployment](deployment.md)**: running it as a service: systemd, Docker
  Compose, Kubernetes probes, monitoring and upgrades.
- **[Backup and moving hosts](backup.md)**: `yanuget backup` and `restore`,
  testing a backup, and moving a server to a new host.
- **[Bulk migration](migrate.md)**: `yanuget migrate`, importing every
  package from another server in one pass.
- **[Architecture](architecture.md)**: the module map and trait boundaries.
- **[Large packages](large-packages.md)**: the bounded-memory streaming design.

## Quick start

Start the server, in a container or from a release archive:

```bash
docker run -d --name yanuget -p 127.0.0.1:5000:5000 -e YANUGET_API_KEY=change-me -v yanuget-data:/data ghcr.io/thoscut/yanuget:latest
# or, unpacked from a release: YANUGET_HOST=127.0.0.1 YANUGET_API_KEY=change-me ./yanuget
```

On Windows, in PowerShell:
`$env:YANUGET_HOST = "127.0.0.1"; $env:YANUGET_API_KEY = "change-me"; .\yanuget.exe`.

`127.0.0.1` keeps the try-out reachable from this machine only. Drop it when
others should connect, and give the server a long random push key then:
`change-me` is a placeholder anyone can read here. `openssl rand -hex 24` makes
one; Windows PowerShell has no `openssl`, but this does the same:

```powershell
$b = New-Object byte[] 24; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b); -join ($b | ForEach-Object { $_.ToString('x2') })
```

Before the first client command: the server speaks HTTPS with a self-signed
certificate (`/data/tls/cert.pem` in the container, copied out with
`docker cp yanuget:/data/tls/cert.pem .`; `data/tls/cert.pem` under the
directory you started the binary from), and NuGet clients refuse it until it
is trusted. How, per
system: [Trusting the default certificate](clients.md#trusting-the-default-certificate).
On a machine of your own you can skip that with
[plain HTTP](clients.md#plain-http-for-a-local-try-out).
For production, use a real certificate or a reverse proxy
([Configuration → TLS](configuration.md#tls)).

```bash
# A scratch directory whose own nuget.config gets the feed, not your user-wide one
mkdir yanuget-try
cd yanuget-try
dotnet new nugetconfig

# No package yet? Make one.
dotnet new classlib -n Contoso.Hello
dotnet pack Contoso.Hello -o . -p:Version=1.0.0

# Add the feed and push it
dotnet nuget add source https://localhost:5000/v3/index.json -n yanuget --configfile nuget.config
dotnet nuget push Contoso.Hello.1.0.0.nupkg --source yanuget --api-key change-me

# Use it from another project
dotnet new console -n UseIt
cd UseIt
dotnet add package Contoso.Hello --version 1.0.0 --source yanuget
```

`Contoso.Hello` is not on nuget.org, so a restore that finds it found it on
your feed; its page, `https://localhost:5000/packages/contoso.hello`, now
counts one download. If the feed requires approval, the push answers with a
warning that the version is pending, and it appears only once an admin
approves it.

Chocolatey works the same way with `choco push` and `choco install`; see
[Chocolatey](clients.md#chocolatey), which also shows how to make a first
package with `choco new`.

!!! note "Clean up"
    Nothing of the try-out needs to stay behind.

    First, if you trusted the certificate, take it out as
    [Removing the certificate](clients.md#removing-the-certificate) shows,
    while `cert.pem` still exists: the copy from the container, or
    `data/tls/cert.pem` next to the binary. A trusted certificate stays
    trusted after the server is gone.

    Then remove the server, its data and the try-out:

    ```bash
    docker rm -f yanuget            # the server (a binary: stop it, delete its data/)
    docker volume rm yanuget-data   # and its data
    cd ../..
    rm -rf yanuget-try ~/.nuget/packages/contoso.hello   # the projects, and the copy in NuGet's cache
    ```

    In PowerShell, the last line is:

    ```powershell
    Remove-Item -Recurse -Force yanuget-try, "$env:USERPROFILE\.nuget\packages\contoso.hello"
    ```

    and a binary's data, in the directory you started it from, goes with
    `Remove-Item -Recurse -Force data`.

    A source added without `--configfile` goes with
    `dotnet nuget remove source yanuget`.

## Highlights

- NuGet v3 push / restore / search / registration (paginated) / autocomplete.
- Streaming, bounded-memory handling of multi-gigabyte packages with resumable
  (HTTP Range) downloads.
- Symbol server (`.snupkg`, Portable PDB → SSQP).
- A dependency-free web gallery, statistics and admin moderation pages.
- Multiple feeds with a deduplicated store, release-ring promotion / approval
  gates, upstream mirroring (with optional authentication) and an offline
  license policy.
- Per-IP rate limiting, several push keys, and configurable overwrite policy.
