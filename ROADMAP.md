# Roadmap

The work list: what is open, and what comes next. The README's
[Roadmap](README.md#roadmap) section lists what is already implemented.

Items carry a stable id (`SEC-…`, `COR-…`, …) so commits and pull requests can
cite them. A review's detail lives in [`reviews/`](reviews/) once the review is
over, the internalizer's plan in
[`crates/yanuget-internalize/PLAN.md`](crates/yanuget-internalize/PLAN.md);
this file keeps the index and the review in progress. Every open item has one
of three targets: **0.11.0**, **later**, or **not planned**.

## Next release: 0.11.0

Everything since 0.10.0 is unreleased, security fixes included, though
[SECURITY.md](SECURITY.md) promises fixes in the next release. 0.11.0 ships
the fixes of the reviews of 2026-11-16, 2026-12-04 and 2026-12-29.

Prepared in the branch of the review of 2026-12-29 (pull request #119): the
version is 0.11.0, the changelog has its `[0.11.0] — YYYY-MM-DD` section (the
release workflow refuses the tag while the date is a placeholder), and
SECURITY.md supports 0.11.x. Left for the owner, in this order:

- [ ] Decide `SEC-58` (a feed without a push key), or set it to *later*
  explicitly; after the tag the same change costs another minor release.
  An open decision does not block the release (`K2-11`).
- [ ] Add the tag ruleset for `v*` (none exists, checked 2026-12-29) and
  look at the `release` environment and the protection of `main`, see
  [For the repository owner](#for-the-repository-owner) (`K2-10`, `K3-7`).
- [ ] Create the security advisories for `T-1`/`T-4`, `SEC-54`/`DEP-17` and
  `SEC-51` as private drafts and cite their ids in the changelog; drafts of
  the texts are in the project's shared files
  (`review-2026-12-29/advisories/`) (`K2-8`, `K3-3`, `K3-8`).
- [ ] Set the date in the changelog as the last commit of #119 (`K3-6`),
  merge it, wait for green CI on `main` (re-run the macOS job if its runner
  was not acquired), tag `v0.11.0` on that commit (RELEASING.md).
- [ ] After the release: publish the advisories, then merge Dependabot's #118
  and re-run its failed run of 2026-12-23 (`K3-10`).

## Open items

As of 2026-12-29 (0.10.0 is the latest release; 0.11.0 is prepared). Detail:
the linked review.

**Owner decisions**

- `INT-37` the internalizer's course: an MVP without the sandbox, or freeze
  it. Two critics in a row recommend freezing; until then it gets no review
  work. ([2026-12-04](reviews/2026-12-04.md))
- `PROC-1` one review per release, and no new review before the last one's
  fixes are released (`K1-8`). `PROC-3` a pilot operator, `PROC-4` new
  settings only on an operator's request, `PROC-5` three ways to attach a
  file. ([2026-12-04](reviews/2026-12-04.md))
- `L1-8` Windows as a server platform: a *Windows service* section in
  `docs/deployment.md`, or a stated limit. ([2026-12-29](reviews/2026-12-29.md))
- The settings under [For the repository owner](#for-the-repository-owner),
  and the internalizer's [open questions](crates/yanuget-internalize/PLAN.md#open-questions),
  above all the Windows licence for the golden images.

**Server, later** ([2026-12-04](reviews/2026-12-04.md))

- `SEC-58` a feed without a push key, `UX-1` CLI errors without backtraces,
  `UX-2` a `401` that names the key, `UX-3` an incident id on `5xx`, `UX-4`
  attached files that are turned off, `UX-5` confirmations of a selection
  (the admin area's notices landed with `D2-4`).
- `COR-55` the rest of a safer `restore --force`: move the live data aside
  instead of deleting it (listing and asking landed with `P1-7`).
- Pages: `UX-6` *unlisted* explained on the gallery's package page (the admin
  page has it since `D2-7`), `UX-7` the install method by package
  kind, `UX-8` a way back from `/docs`, `UX-9` next steps on an empty search,
  `UX-10` command breaks (partly done with `D1-10`), `UX-11` dark rules.
- Docs and CI: `DOC-36` tutorial and glossary, `DOC-37` troubleshooting by
  symptom, `DOC-38` README order (partly done with `L2-10`), `DOC-39`
  CONTRIBUTING (partly done with `L1-11`, `L2-9`), `DOC-40` one running
  example, `DOC-41` the example config offline; `CI-25` `choco` in CI,
  `CI-26` the plain-HTTP route with `dotnet` (it would settle whether
  `--allow-insecure-connections` exists, `L2-3`). `DOC-42` is done (`K1-3`).

**Server, later** ([2026-12-29](reviews/2026-12-29.md))

- Messages: `P1-1` (rest) count what the next cleanup deletes at startup,
  `P1-12` approving can make older versions retention candidates, `P3-11`
  name the versions `prune_on_push` removed, `P3-13` a `404` from `approve`
  names the feed where the version waits, `P3-14` the `403` of a blocking
  license policy, `P3-15` `config check --strict`, `K3-4` (rest) collect
  every configuration error.
- Pages and CLI: `D1-5`/`D3-11` an *Unlisted* filter and an id search in the
  admin area, `D1-12` `yanuget admin show`, `L3-8` (rest) the real
  certificate path on the first-run page.
- Build and tests: `K1-10` (rest) the commit in container builds of `main`,
  `T3-9` `PackageDatabase::close()` for the tests, `L3-11` CI runs the
  quick-start blocks and parses them with PowerShell 5.1.

**Server, later** ([2026-11-16](reviews/2026-11-16.md))

- `SEC-44` open resumable uploads in the admin area, `SEC-45` a minimum rate
  for upload bodies, `SEC-46` entry names NuGet rewrites, `SEC-47` aliases
  that shadow the prelude's wrappers, `SEC-52` the self-signed certificate,
  `SEC-53` connection limits per client (with `T1-7`'s first-request
  timeout and `T2-10`'s lighter `429` page), `SEC-56` the upload share per push key, `SEC-57` race-free
  writes into the backup directory.
- `COR-49` the internalizer's sync, `COR-50` several admin keys on the admin
  page, `COR-51` one symbol row per version, `PERF-21` the package page,
  `MNT-35`, `MNT-36`, `MNT-37`, `MNT-39`.
- `TEST-19` one harness for integration tests, `TEST-20` the PowerShell
  upload script in CI, `TEST-32` migration tests behind a proxy, `CI-23`
  Windows and macOS tests, `CI-24` recordings, `DEP-22`, `DEP-23`, `DEP-25`.
- `INT-31` attached files on read-gated feeds (security review of the token
  design first), `INT-33` internalization requests.
- `DEP-26` move rustls (server and reqwest) from the ring provider to
  aws-lc-rs. rustls 0.23.48 deprecates ring for offering no post-quantum key
  exchange; the two `install_default` calls allow the deprecation until then.
  aws-lc-rs needs a C toolchain (and CMake on some targets) in every build,
  the container's arm64 cross-compile included.

**Internalizer** ([plan](crates/yanuget-internalize/PLAN.md)), waiting on `INT-37`

- 0.1.0: `INT-13` to `INT-15`, `INT-22`. 0.2.0: `INT-24`, `INT-26`, `INT-28`.
  0.3.0: `INT-29`. Each release: `INT-34`.

**Not planned**

- `MNT-32` split the files above 1,000 lines: there are 17 now, not 4, and
  splitting them helps no user (`K1-11`). Files are split when a change needs
  it.
- `D2-11` the commit in the web footer: the footer keeps the release alone on
  purpose (`T2-3`).

## Review of 2026-12-29

Three rounds by five reviewers (technical, design, psychology, pedagogy,
critic), each followed by its fixes, ended on 2026-12-29: about 170 findings,
their fixes in pull request #119 and in 0.11.0. Round 1 fixed what the
reviewers found; round 2 checked round 1 and prepared the release; round 3
was a release check under a feature freeze. Every id has a line in
[reviews/2026-12-29.md](reviews/2026-12-29.md); what stays open is indexed
above.

## Target releases

In the order the items depend on each other. Released: 0.8.0 (2026-10-20),
0.9.0 (2026-10-28, schema 9), 0.10.0 (2026-11-04, schema 10); see
CHANGELOG.md.

| Release | Items | Notes |
| --- | --- | --- |
| YANuget 0.11.0 | the review fixes of 2026-11-16, 2026-12-04 and 2026-12-29 | No schema change. Blockers: see [Next release](#next-release-0110). |
| YANuget, after 0.11.0 | `INT-31`, the server side of `INT-21` | The rest of what the tool needs. `INT-31` waits on the security review of its token design. |
| internalizer 0.1.0 | `INT-10`–`INT-22` | KVM backend; needs YANuget 0.8.0, and the release with `INT-31` for read-gated feeds. |
| internalizer 0.2.0 | `INT-23`–`INT-28` | Needs nothing beyond YANuget 0.8.0. |
| internalizer 0.3.0 | `INT-29` | Optional. |
| YANuget, later | `INT-33` | Only if the open question is answered for it; needs a schema migration. |

`INT-34` is not a release of its own: each release ships the part of
`docs/internalizer.md` and SECURITY.md that covers it.

## For the repository owner


These need settings no commit can change; the release workflow expects them
(see [RELEASING.md](RELEASING.md)):

1. Create the `release` environment (Settings → Environments), restricted to
   the tag pattern `v*` and no branches; required reviewers are optional.
2. Add a tag ruleset protecting `v*`, so only maintainers can create, move or
   delete release tags.
3. On crates.io, set up trusted publishing for `yanuget` (owner `thoscut`,
   repository `yanuget`, workflow `release.yml`, environment `release`), then
   delete the `CARGO_REGISTRY_TOKEN` secret and revoke the token. A crate that
   was never published needs its first publish by hand.
4. Keep `PUBLISH_TO_CRATES_IO` unset until crates.io publishing should run.
5. Give this repository *Write* access to the `thoscut/yanuget` package on
   ghcr (package settings → Manage Actions access).

Exercised by the 0.7.0 release: build provenance for the archives and the
image, and the image's cosign signature (`cosign verify` from SECURITY.md
passes with cosign 3; see `DOC-09`). Exercised by the 0.10.0 release for the
first time: the CycloneDX SBOM attached to the release and attested with the
archives, the `cargo auditable` builds, the image's BuildKit SBOM
attestation, and the version check of every binary and image platform before
anything is published (`CI-04`, `CI-17`). Not yet exercised: crates.io trusted
publishing (`PUBLISH_TO_CRATES_IO` is unset), and
`scripts/Send-YanugetFile.ps1`, which was reviewed but not run.

---

## Features

Not yet implemented (contributions welcome):

- Additional storage backends (S3, Azure Blob). This needs a streaming
  `PackageContent` variant first; see `DOC-07`.
- Additional database backends (PostgreSQL, MySQL).
- Online vulnerability scanning.
- Native (Windows) PDB indexing.
- Reproducible builds (pinned toolchain, `--remap-path-prefix`, embedded
  timestamps).
- A Chocolatey internalizer, planned in detail under
  [its plan](crates/yanuget-internalize/PLAN.md) (`INT-…`).
- Markdown readmes on the package page. NuGet readmes are Markdown, and
  nuget.org renders them; descriptions are plain text and stay so, in the list
  and on the package page. Sketch: `pulldown-cmark` with a filter over its
  events that emits raw HTML as text and sends every link and image URL
  through `safe_href`; external images as links with their alt text (the CSP
  blocks them anyway); a cap on the HTML produced. This would be the first
  place package data becomes markup, so it needs a documented exception to the
  escaping rule of `MNT-01`, a `SEC-…` entry of its own and an XSS corpus in
  `tests/http_security.rs`. Assessed on 2026-10-02 at one to two days; not
  started.

---

## Archive

Each review's detail, with its ids unchanged:
[2026-09-30](reviews/2026-09-30.md), [2026-10-19](reviews/2026-10-19.md),
[2026-10-27](reviews/2026-10-27.md), [2026-11-03](reviews/2026-11-03.md),
[2026-11-16](reviews/2026-11-16.md), [2026-12-04](reviews/2026-12-04.md).
The internalizer's plan: [PLAN.md](crates/yanuget-internalize/PLAN.md).
