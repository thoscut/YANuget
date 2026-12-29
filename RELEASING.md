# Releasing YANuget

Releases are cut by pushing a `vX.Y.Z` tag. Everything after that is automated by
[`.github/workflows/release.yml`](.github/workflows/release.yml).

## One-time repository setup

The workflow publishes from a protected `release` environment and to crates.io
through trusted publishing. Both are configured outside the repository, once:

1. **Create the `release` environment** (Settings → Environments → New
   environment, named exactly `release`).
   - *Deployment branches and tags*: **Selected branches and tags**, with one
     rule of type *Tag* and pattern `v*`. No branch rule. The `image`,
     `release` and `crates-io` jobs run in this environment, so they can only
     run for a `v*` tag — a `workflow_dispatch` from a branch, or a push to
     one, cannot reach the jobs that publish.
   - Optionally add *Required reviewers*, so a person approves each release
     before anything is published.
2. **Protect the tags** (Settings → Rules → Rulesets → New tag ruleset) so
   that only maintainers can create, move or delete `v*` tags. The environment
   rule trusts whoever can push such a tag.
3. **Delete the `CARGO_REGISTRY_TOKEN` repository secret** if it exists, and
   revoke the token on crates.io. Publishing no longer uses a stored token.
4. **Configure crates.io trusted publishing** (on crates.io: the `yanuget`
   crate → Settings → Trusted Publishing → Add): repository owner `thoscut`,
   repository `yanuget`, workflow filename `release.yml`, environment
   `release`. The `crates-io` job then trades its OIDC identity for a publish
   token that lasts minutes. Trusted publishing can only be set up for a crate
   that already exists; if `yanuget` has never been published, do the first
   `cargo publish` by hand with a personal token, then set it up. The same
   applies to `yanuget-pkg`, the package-handling crate the server depends on:
   it is published first, so it needs its own trusted publisher entry (and,
   while it does not exist on crates.io, a first publish by hand).
5. **Leave the repository variable `PUBLISH_TO_CRATES_IO` unset** until
   publishing to crates.io is wanted, then set it to `true` (Settings →
   Secrets and variables → Actions → Variables).
6. **Allow Actions to write packages**: the `image` job pushes to
   `ghcr.io/thoscut/yanuget` with the workflow's own token, so the package
   (once it exists) must grant this repository *Write* access under its
   *Manage Actions access* settings.

## Versioning

Semantic versioning. While the major version is `0`:

- **minor** (`0.1.0` → `0.2.0`) for breaking changes to the configuration file,
  the CLI, or the on-disk layout — anything that makes an existing deployment
  need attention before it starts again;
- **patch** (`0.1.0` → `0.1.1`) for everything else.

The NuGet v3 endpoints are a published protocol. They do not change
incompatibly at any version.

## Before tagging

1. **CI is green on `main`** — including the `Packaging` and
   `NuGet client compatibility` jobs. The first proves the crate still packages
   and the container image still builds and comes up healthy; the second proves
   the real `dotnet` client can still push and restore. The release workflow
   runs the whole CI workflow again against the tagged commit and publishes
   nothing unless it passes, so a red tag fails before anything goes out; this
   check is so it does not fail there. The macOS check is advisory
   (`continue-on-error`), but a macOS job the hosted runner never picked up
   may still mark the run red: re-run it. If that keeps happening on `main`,
   move the macOS check to a weekly schedule.

2. **Run the client check locally** if the release touches anything a NuGet
   client observes:

   ```bash
   cargo build --release && scripts/verify-with-dotnet.sh
   ```

3. **Update the changelog.** Rename `## [Unreleased]` to `## [X.Y.Z] — YYYY-MM-DD`,
   add a fresh empty `## [Unreleased]`, and update the two link definitions at
   the bottom of the file. This can be prepared in the branch before the
   release date is known, with the literal `YYYY-MM-DD`: set the date in the
   commit you tag. `guard` refuses a section whose heading has no date.

   Then make sure the section opens with an **Upgrading:** list: whether
   the schema changes (and so whether the previous release can still open the
   database), and everything under *Security*, *Changed* and *Fixed* that makes
   a working setup behave differently after the upgrade — a request refused
   that was admitted, a setting that now stops startup — with the setting
   that restores the old behaviour where there is one. Such changes are
   usually written up under *Security*, which is how 0.10.0's upgrade note
   first left two of them out. Put `yanuget config check`, with the full
   command for the systemd installation, first: it finds what the new
   release refuses, and the rest of the list is what only a person can judge.
   Bundle one-line changes that need no action, so the list stays at ten
   points or fewer.

   Merge entries that a later fix in the same cycle superseded. The section
   becomes the release notes word for word, and two entries on one mechanism
   read as two rules, the first of which never shipped. Write each entry
   against the previous release, not against the state in between: for an
   entry under *Fixed*, `git grep` the previous tag to see that the fault was
   released at all. Leave out what is not part of the release, such as the
   unreleased internalizer.

   List only the **breaking** changes to the library API of `yanuget` and
   `yanuget-pkg` (`git diff vPREV -- src/ crates/yanuget-pkg/src`): items
   removed or renamed, changed signatures, new required trait methods, new
   fields of structs a caller builds, new variants of enums a caller matches.
   Additions that break nothing are not listed; they are in the diff. Listing
   every new `pub` item made this block grow with each review until it was
   the longest part of the section. Aim at 150 lines for the whole section.

4. **Check what has already been released.**

   ```bash
   git fetch --tags && git tag --sort=-v:refname | head
   ```

   `git tag` without a `git fetch --tags` first lists only the tags your clone
   happens to have, which is not the same question. Getting this wrong once meant preparing an
   0.1.0 release of a project that had already shipped 0.4.0.

5. **Bump `version` in `Cargo.toml`** past the highest released tag, then
   `cargo build` so `Cargo.lock` records the new version too. Commit both, and
   update the supported-versions table in `SECURITY.md`.

   Decide the version of `yanuget-pkg` on purpose, too. If
   `git diff vPREV -- crates/yanuget-pkg` is not empty and the crate is on
   crates.io, bump `version` in `crates/yanuget-pkg/Cargo.toml` (the patch
   for fixes and additions, the minor for a break) and raise the
   `yanuget-pkg` requirement in `Cargo.toml` and in
   `crates/yanuget-internalize/Cargo.toml` to it: both call what the
   workspace copy has, and a lockfile still on the old `yanuget-pkg` would
   not build them. The `crates-io` job skips a version crates.io already
   has; `guard` refuses such a release while `PUBLISH_TO_CRATES_IO` is on,
   but raises nothing itself, and with publishing off nothing checks it. A
   crate never published yet can keep its version. `yanuget-internalize`
   has `publish = false` and `0.0.0` until its first release; once it has
   one, the same goes for it.

   The release workflow refuses to build if the tag does not equal
   `v` + the `Cargo.toml` version, or if the changelog has no section for it.

6. **Check the dependency audit.** `cargo audit` runs in CI; a release is a
   reasonable moment to also run `cargo update` on a branch and see whether
   anything wants upgrading.

   CI stays green for an advisory it ignores, so go through each ignore by
   hand: is the advisory still unfixable, and does the reason written next to
   it still hold? Look the fix up yourself rather than waiting for a
   Dependabot pull request: Dependabot ignores some releases on purpose (sqlx
   0.9, which needs a newer Rust than the MSRV), and a fix that arrives only
   there never shows up as one. Drop an ignore that is no longer needed, and
   bring the *Known advisories* table in [SECURITY.md](SECURITY.md#known-advisories)
   and the changelog's *Security* section in line with what is left.

7. **Bring `ROADMAP.md` up to the release.** Its sections, in order:
   - *Next release*: replace it with the next release's, or remove it when
     none is planned yet.
   - *Open items*: set the "As of" date and the latest release, and replace
     what still says *Unreleased* or *the next release* about work that ships
     now. Items targeted at this release that did not make it get a new
     target.
   - *Review of <date>*, the review in progress: it moves to
     `reviews/<date>.md` when the review is over (all its rounds done, its
     open findings indexed under *Open items*), whether or not its fixes are
     released; add the file to the *Archive* list.
   - [Target releases](ROADMAP.md#target-releases): mark the row *Released
     YYYY-MM-DD* with its schema version; rows of older releases can go, the
     changelog has them.

   Without this step the index was a release behind after both 0.9.0 and
   0.10.0.

## Tagging

```bash
git checkout main && git pull
git tag -a v0.1.0 -m "YANuget 0.1.0"
git push origin v0.1.0
```

If a macOS target of `build` fails because the hosted runner was not
acquired ("The job was not acquired by Runner of type hosted"), re-run the
failed jobs of the same run (the run's page → *Re-run failed jobs*). Nothing
is published before `build` has succeeded on all five targets, so a release
stuck there has published nothing yet.

To re-run a release by hand (Actions → Release → Run workflow), choose the tag
itself under *Use workflow from*, and enter the same tag. The workflow refuses
a run started from a branch, and never creates a tag: it builds the commit the
existing tag points at.

## What the workflow does

| Job | Result |
| --- | --- |
| `guard` | Refuses the release unless the tag exists, the run started from it, and the tag, `Cargo.toml` and `CHANGELOG.md` agree. Every later job builds the commit it resolved. |
| `ci` | Runs the whole CI workflow (`ci.yml`) on the commit `guard` resolved, with a read-only token, no secrets and no caches. `image`, `release` and `crates-io` wait for it. |
| `build` | Compiles for five targets (Linux x86-64/aarch64, macOS x86-64/aarch64, Windows x86-64) with the rendered docs embedded, and packages each with the README, licence, changelog, example config and `Send-YanugetFile.ps1`, plus the systemd unit and its `sysusers.d` file on Linux. Built with `cargo auditable`, so each binary embeds its dependency tree. Each binary has to print its version first (aarch64 Linux under QEMU, x86-64 macOS under Rosetta 2). Read-only token, no caches. |
| `sbom` | Writes the CycloneDX bill of materials `yanuget-vX.Y.Z.cdx.json` from `Cargo.lock` (every target), with a read-only token; `release` attaches and attests it with the archives. |
| `image` | Builds and starts the image on each platform, then publishes `ghcr.io/thoscut/yanuget` for `linux/amd64` and `linux/arm64`, tagged `X.Y.Z`, `X.Y` and `latest`; attests its build provenance, pushes a BuildKit SBOM attestation, and signs it with cosign (keyless). |
| `release` | Attests the provenance of every archive, the SBOM and `SHA256SUMS`, and attaches them to a GitHub Release whose notes are the changelog section for this version. |
| `crates-io` | Publishes `yanuget-pkg` (when crates.io answers `404` for its version; any answer but `200` or `404` stops the job), then `yanuget`, through trusted publishing — **only** when the repository variable `PUBLISH_TO_CRATES_IO` is `true`. Off by default: a crates.io version can be yanked but never replaced. |

Only `image`, `release` and `crates-io` hold a write scope or an OIDC token,
and they run in the `release` environment. Every action is pinned to a commit
SHA, and the docs toolchain is installed from a hashed lock.

Re-running a failed release is safe for everything except `crates-io`: a version
published to crates.io can be yanked but never replaced. If that job is the one
that failed, fix the cause and release a new patch version rather than retrying
the same one.

## After the release

- Check that the container image runs:
  `docker run --rm -e YANUGET_API_KEY=test -p 5000:5000 ghcr.io/thoscut/yanuget:X.Y.Z`
- Check that the provenance and signature verify, as a user would — the
  commands are in [SECURITY.md](SECURITY.md#verifying-a-release):
  `gh attestation verify` on one archive and on the image, and `cosign verify`
  on the image. Use cosign 3 or newer: older versions do not find the
  signature, which is stored as a Sigstore bundle, and report "no signatures
  found".
- Download one binary and confirm `/docs` serves the real documentation rather
  than the "documentation not bundled" placeholder — that placeholder appearing
  means the docs step did not run.

## A note on `cargo install`

The rendered documentation site is generated, so it is neither in the repository
nor part of a crates.io package. A binary from `cargo install` therefore serves a
placeholder at `/docs` that links to that version's Markdown sources on GitHub;
everything else is identical. The release binaries and the container image both ship the full
offline site.

Until the first crates.io publish (step 4 of [One-time repository setup](#one-time-repository-setup)), `cargo install yanuget`
finds nothing; the README and the deployment guide document installing from a
tag instead:
`cargo install --git https://github.com/thoscut/yanuget --tag vX.Y.Z --locked yanuget`.
Switch them to `cargo install yanuget` once the crate is published.
