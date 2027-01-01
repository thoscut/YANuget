# Connecting clients

YANuget speaks the NuGet v3 protocol, so every client that can use nuget.org can
use it: point the client at the feed's **service index** and the client
discovers everything else from it. This page shows the setup for the common
clients; the [HTTP API](api.md) describes what happens underneath.

## The feed URL

| Setup | Service index |
| --- | --- |
| Single feed (no `[[feeds]]` configured) | `https://host:5000/v3/index.json` |
| Several feeds | `https://host:5000/{feed}/v3/index.json`, e.g. `/stable/v3/index.json` |

The server prints the URL when it starts, and with several feeds the page at
`/` lists them. Use the public address the clients reach — the one in
`base_url` when it is set — rather than the address the server binds to.

Two keys matter to a client:

* the **push key** (`api_key`, or a feed's own `api_key`/`api_keys`) to push and
  delete, sent by every client as `X-NuGet-ApiKey`;
* the **read key** (a feed's `read_api_key`), only if the feed sets one, to
  restore, search and browse. Clients send it as the password of HTTP Basic
  credentials; the user name is ignored. See [Read-gated feeds](#read-gated-feeds).

## Trusting the default certificate

Out of the box YANuget serves HTTPS with a self-signed certificate it generates
on first start and keeps under `{data_dir}/tls/cert.pem`. NuGet clients refuse a
certificate they do not trust, so either give the server a real certificate
([TLS](configuration.md#tls)), put it behind a reverse proxy that has one, or
make the clients trust `cert.pem`. In the container it is at
`/data/tls/cert.pem`; `docker cp yanuget:/data/tls/cert.pem .` copies it out.

On **Windows**, as administrator, trust it machine-wide:

```powershell
certutil -addstore -f Root cert.pem
```

On **macOS**, trust it for the whole machine:

```bash
sudo security add-trusted-cert -d -r trustRoot \
  -k /Library/Keychains/System.keychain cert.pem
```

or, without `sudo`, for your own user only (macOS asks for your password):

```bash
security add-trusted-cert -r trustRoot \
  -k ~/Library/Keychains/login.keychain-db cert.pem
```

On **Debian or Ubuntu**:

```bash
sudo cp cert.pem /usr/local/share/ca-certificates/yanuget.crt
sudo update-ca-certificates
```

On **Fedora, RHEL and their relatives**:

```bash
sudo cp cert.pem /etc/pki/ca-trust/source/anchors/yanuget.crt
sudo update-ca-trust
```

On **Linux, for one shell only**, which changes nothing on the machine and is
the gentlest way to try a server out: .NET on Linux reads the OpenSSL bundle
`SSL_CERT_FILE` names, so a bundle of the system's roots plus `cert.pem` is
trusted by every `dotnet` started from this shell (the repository's end-to-end
test does the same). The system bundle is
`/etc/ssl/certs/ca-certificates.crt` on Debian and Ubuntu and
`/etc/pki/tls/certs/ca-bundle.crt` on Fedora and RHEL; the loop takes whichever
exists:

```bash
for f in /etc/ssl/certs/ca-certificates.crt /etc/pki/tls/certs/ca-bundle.crt; do
  [ -f "$f" ] && cat "$f"
done > bundle.pem
cat cert.pem >> bundle.pem
export SSL_CERT_FILE="$PWD/bundle.pem"
```

This does not work on macOS: .NET there checks certificates against the
keychain and ignores `SSL_CERT_FILE`. Use the per-user keychain above instead.

The generated certificate is valid for `localhost` and for the host name in
`base_url` *at the time it was generated*. If you set or change `base_url`
later, delete `{data_dir}/tls/` and restart so a certificate with the new name
is generated, then trust that one.

### Removing the certificate

A trusted root stays trusted after the server is gone, and the generated one is
valid for a very long time. When you are done with a server, take its
certificate out again; each command needs the same `cert.pem` you trusted.

On **Windows**, as administrator:

```powershell
Remove-Item "Cert:\LocalMachine\Root\$((Get-PfxCertificate cert.pem).Thumbprint)"
```

On **macOS** (the second pair for the per-user variant, without `sudo`):

```bash
hash=$(openssl x509 -in cert.pem -noout -fingerprint -sha1 | cut -d= -f2 | tr -d :)
sudo security remove-trusted-cert -d cert.pem
sudo security delete-certificate -Z "$hash" /Library/Keychains/System.keychain
# per user:
security remove-trusted-cert cert.pem
security delete-certificate -Z "$hash" ~/Library/Keychains/login.keychain-db
```

On **Debian or Ubuntu**:

```bash
sudo rm /usr/local/share/ca-certificates/yanuget.crt
sudo update-ca-certificates --fresh
```

On **Fedora or RHEL**:

```bash
sudo rm /etc/pki/ca-trust/source/anchors/yanuget.crt
sudo update-ca-trust
```

The one-shell variant needs nothing: close the shell, or `unset SSL_CERT_FILE`.

### Names on the certificate

NuGet clients check that the name they connect to is on the certificate, and
they check it strictly. Every name a client uses must be listed as a subject
alternative name (SAN): the fully qualified name (`nuget.example.com`), a short
name some machines use (`nuget`), and the IP address if anything connects by
address. A name that is missing fails the TLS handshake even when the
certificate is otherwise trusted.

The generated certificate only carries `localhost` and the `base_url` host.
When clients reach the server under other names, give it a certificate of your
own (`tls_cert_path`, `tls_key_path`) that lists them all, for example from your
internal CA, and check it before rolling it out:

```bash
openssl x509 -in cert.pem -noout -ext subjectAltName
# X509v3 Subject Alternative Name:
#     DNS:nuget.example.com, DNS:nuget, IP Address:10.0.0.15
```

Better still, give every client the same name, the one in `base_url`: the
URLs in the service index are built from it, so clients end up there anyway.

## Plain HTTP for a local try-out

Instead of trusting a certificate, a server only you use can run without TLS.
Never do this for a server anyone else uses: the push key and every package
then cross the network in the clear.

Follow the [quick start](index.md#quick-start) with two changes:

1. **Start the server without TLS.** If the HTTPS container of the quick start
   still runs, remove it first (`docker rm -f yanuget`), or the name is taken:

    ```bash
    docker run -d --name yanuget -p 127.0.0.1:5000:5000 -e YANUGET_API_KEY=change-me -e YANUGET_TLS_ENABLED=false -v yanuget-data:/data ghcr.io/thoscut/yanuget:latest
    # or, from a release archive:
    # YANUGET_HOST=127.0.0.1 YANUGET_TLS_ENABLED=false YANUGET_API_KEY=change-me ./yanuget
    ```

    From a release archive in PowerShell:

    ```powershell
    $env:YANUGET_HOST = "127.0.0.1"; $env:YANUGET_TLS_ENABLED = "false"; $env:YANUGET_API_KEY = "change-me"; .\yanuget.exe
    ```

    These variables stay set for the whole PowerShell window: run
    `Remove-Item Env:YANUGET_TLS_ENABLED` before you start the server with TLS
    again in the same window.

2. **Add the source with `http://`, marked as allowed.** NuGet warns about an
   `http://` source (`NU1803`), and recent .NET SDKs refuse it with `NU1302`
   unless the source carries `allowInsecureConnections="true"`. In place of
   the quick start's `dotnet nuget add source` line:

    ```bash
    dotnet nuget add source http://localhost:5000/v3/index.json -n yanuget --configfile nuget.config --allow-insecure-connections
    ```

Every other command stays as it is, with `--source yanuget`, and the
exception stays in the `nuget.config` of the try-out directory. If your SDK
does not know `--allow-insecure-connections`, write that `nuget.config` by
hand instead, in place of `dotnet new nugetconfig` and the `add source` line:

```xml
<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <packageSources>
    <clear />
    <add key="nuget" value="https://api.nuget.org/v3/index.json" />
    <add key="yanuget" value="http://localhost:5000/v3/index.json"
         allowInsecureConnections="true" />
  </packageSources>
</configuration>
```

`curl` needs no extra switch: `curl http://localhost:5000/health/ready`.

## dotnet CLI

```bash
# Register the feed once per machine (or commit a nuget.config, below).
dotnet nuget add source https://host:5000/v3/index.json -n yanuget

# Push a package. dotnet also pushes the matching .snupkg next to it.
dotnet nuget push MyLib.1.0.0.nupkg --source yanuget --api-key "$YANUGET_API_KEY"

# Unlist a version (or delete it, with hard_delete_enabled).
dotnet nuget delete MyLib 1.0.0 --source yanuget --api-key "$YANUGET_API_KEY" --non-interactive
```

A `nuget.config` next to the solution makes restore use the feed for everyone
who builds it:

```xml
<?xml version="1.0" encoding="utf-8"?>
<configuration>
  <packageSources>
    <clear />
    <add key="yanuget" value="https://host:5000/v3/index.json" />
  </packageSources>
</configuration>
```

`<clear />` makes YANuget the only source. Leave it out to keep nuget.org as
well, or, better, configure YANuget as a [mirror](feeds.md#mirroring-an-upstream-feed)
of nuget.org and keep `<clear />`, so every package a build uses comes through
one server.

## nuget.exe

```powershell
nuget sources add -Name yanuget -Source https://host:5000/v3/index.json
nuget push MyLib.1.0.0.nupkg -Source yanuget -ApiKey $env:YANUGET_API_KEY
nuget install MyLib -Version 1.0.0 -Source yanuget
```

## Chocolatey

YANuget is built first of all as a private Chocolatey feed. Chocolatey CLI v2
and later use the v3 protocol.

No package to push yet? `choco new` writes a package skeleton and `choco pack`
builds it. The generated install script downloads an installer that is not
named yet; for a first try, remove the scripts, and the package installs
without running anything:

```powershell
choco new contoso-hello --version=1.0.0
Remove-Item contoso-hello\tools\*.ps1
choco pack contoso-hello\contoso-hello.nuspec   # writes contoso-hello.1.0.0.nupkg
```

Then add the feed, push the package and install it:

```powershell
choco source add -n=yanuget -s="https://host:5000/v3/index.json"
choco push contoso-hello.1.0.0.nupkg -s="https://host:5000/v3/index.json" -k="$env:YANUGET_API_KEY"
choco install contoso-hello --source=yanuget
```

`choco install` and `choco source add` change the machine, so run them in an
elevated PowerShell (*Run as administrator*).

For a read-gated feed, add `-u=any -p="<read key>"` to `choco source add`.

The gallery's package page shows the install command for each version, with
Chocolatey first by default (`primary_client`). A package that needs a large
installer image can carry it as an [attached file](api.md#attached-files); the
package page then shows the `chocolateyInstall.ps1` lines that download and
verify it.

To replace a broken build without overwriting, push it under Chocolatey's
package fix version notation, e.g. `1.2.3.20261015`.

## Visual Studio

Under **Tools → Options → NuGet Package Manager → Package Sources**, add a
source with the service index URL. For a read-gated feed, Visual Studio asks
for credentials on first use: any user name, the read key as the password.

## Read-gated feeds

A feed with `read_api_key` answers `401` to restore, search and the gallery
without a credential; only the service index stays open. Store the credential
with the source:

```bash
dotnet nuget add source https://host:5000/internal/v3/index.json -n internal \
  --username any --password "$READ_KEY" --store-password-in-clear-text
```

or in `nuget.config`, with the password taken from an environment variable so
it never lands in the repository:

```xml
<packageSourceCredentials>
  <internal>
    <add key="Username" value="any" />
    <add key="ClearTextPassword" value="%YANUGET_READ_KEY%" />
  </internal>
</packageSourceCredentials>
```

The push key is separate: a feed's read key does not let anyone push, and the
push key does not let anyone read a gated feed.

## Debugging with symbols

When the symbol server is on (the default), pushing a package with
`dotnet nuget push` also uploads its `.snupkg`. Build packages with portable
symbols to produce one:

```xml
<PropertyGroup>
  <IncludeSymbols>true</IncludeSymbols>
  <SymbolPackageFormat>snupkg</SymbolPackageFormat>
</PropertyGroup>
```

Then add the server as a symbol location in the debugger:

* **Visual Studio**: **Tools → Options → Debugging → Symbols**, add
  `https://host:5000/download/symbols` (with several feeds,
  `https://host:5000/{feed}/download/symbols`), and turn off **Just My Code**
  to step into package code.
* **VS Code / C# Dev Kit**: add the same URL to `symbolOptions.searchPaths` in
  the launch configuration.

The package must be pushed before its symbols, and the PDBs must belong to the
assemblies in that package; see [Symbol server](api.md#symbol-server).

## Browsers and scripts

Everything a client does is plain HTTP, so `curl` and `Invoke-WebRequest` work
too. Downloads support ranges, so an interrupted transfer of a large package can
continue:

```bash
curl -fC - -O https://host:5000/v3/package/mylib/1.0.0/mylib.1.0.0.nupkg
```

Against the default self-signed certificate, add `--cacert cert.pem` (or `-k`
for a quick local test).

Ids and versions in these URLs are lower-case. For large files attached to a
package, `Send-YanugetFile.ps1` (in every release archive) uploads resumably
from PowerShell; see [Resumable upload](api.md#resumable-upload-tus).
