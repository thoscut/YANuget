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

- [ ] **Owner:** decide `SEC-58` (a feed without a push key) before the tag:
  after it, the same change costs another minor release.
- [ ] **Owner:** tag `v0.11.0` and publish the advisories (see RELEASING.md).
- The changelog's *Unreleased* section, the version and the SECURITY table are
  prepared in the branch of the review of 2026-12-29.

## Open items

As of 2026-12-29 (0.10.0 is the latest release). Detail: the linked review.

**Owner decisions**

- `INT-37` the internalizer's course: an MVP without the sandbox, or freeze
  it. Two critics in a row recommend freezing; until then it gets no review
  work. ([2026-12-04](reviews/2026-12-04.md))
- `PROC-1` one review per release, and no new review before the last one's
  fixes are released (`K1-8`). `PROC-3` a pilot operator, `PROC-4` new
  settings only on an operator's request, `PROC-5` three ways to attach a
  file. ([2026-12-04](reviews/2026-12-04.md))
- `L1-8` Windows as a server platform: a *Windows service* section in
  `docs/deployment.md`, or a stated limit. ([below](#review-of-2026-12-29))
- The settings under [For the repository owner](#for-the-repository-owner),
  and the internalizer's [open questions](crates/yanuget-internalize/PLAN.md#open-questions),
  above all the Windows licence for the golden images.

**Server, 0.11.0 or later** ([2026-12-04](reviews/2026-12-04.md))

- `SEC-58` a feed without a push key, `UX-1` CLI errors without backtraces,
  `UX-2` a `401` that names the key, `UX-3` an incident id on `5xx`, `UX-4`
  attached files that are turned off, `UX-5` confirmations of a selection.
- `COR-55` the rest of a safer `restore --force`: move the live data aside
  instead of deleting it (listing and asking landed with `P1-7`).
- Pages: `UX-6` *unlisted* explained, `UX-7` the install method by package
  kind, `UX-8` a way back from `/docs`, `UX-9` next steps on an empty search,
  `UX-10` command breaks (partly done with `D1-10`), `UX-11` dark rules.
- Docs and CI: `DOC-36` to `DOC-42` (tutorial, glossary, troubleshooting by
  symptom, README order, CONTRIBUTING, one running example, offline example
  config), `CI-25` `choco` in CI, `CI-26` the plain-HTTP route with `dotnet`.

**Server, later** ([2026-11-16](reviews/2026-11-16.md))

- `SEC-44` open resumable uploads in the admin area, `SEC-45` a minimum rate
  for upload bodies, `SEC-46` entry names NuGet rewrites, `SEC-47` aliases
  that shadow the prelude's wrappers, `SEC-52` the self-signed certificate,
  `SEC-53` connection limits per client (with `T1-7`'s first-request
  timeout), `SEC-56` the upload share per push key, `SEC-57` race-free
  writes into the backup directory.
- `COR-49` the internalizer's sync, `COR-50` several admin keys on the admin
  page, `COR-51` one symbol row per version, `PERF-21` the package page,
  `MNT-35`, `MNT-36`, `MNT-37`, `MNT-39`.
- `TEST-19` one harness for integration tests, `TEST-20` the PowerShell
  upload script in CI, `TEST-32` migration tests behind a proxy, `CI-23`
  Windows and macOS tests, `CI-24` recordings, `DEP-22`, `DEP-23`, `DEP-25`.
- `INT-31` attached files on read-gated feeds (security review of the token
  design first), `INT-33` internalization requests.
- `DEP-26` rustls from ring to aws-lc-rs (needs a C toolchain in every build).

**Internalizer** ([plan](crates/yanuget-internalize/PLAN.md)), waiting on `INT-37`

- 0.1.0: `INT-13` to `INT-15`, `INT-22`. 0.2.0: `INT-24`, `INT-26`, `INT-28`.
  0.3.0: `INT-29`. Each release: `INT-34`.

**Not planned**

- `MNT-32` split the files above 1,000 lines: there are 17 now, not 4, and
  splitting them helps no user (`K1-11`). Files are split when a change needs
  it.

## Review of 2026-12-29

A review in three rounds by five reviewers, each round followed by its fixes:
a technical expert, a designer, a psychologist, a pedagogue and a critic. The
reports are in German, in the project's shared files
(`review-2026-12-29/runde-N/`). Ids are `T`, `D`, `P`, `L` and `K` with the
round number (`T1-3`: technical, round 1, finding 3).

### Round 1

Fixed (see the changelog's *Unreleased*):

- [x] `T1-1`, `P1-2`, `P1-3`, `T1-8` the lockout log line, its `429` reason
  phrase, the browser page, `Retry-After`, and tests that would have caught it.
- [x] `T1-2`, `P1-4` the banner's service index per feed; the root `404` names
  the feeds.
- [x] `T1-3`, `T1-4`, `T1-5`, `T1-9`, `P1-1`, `P1-9` configuration checks:
  keys in two roles, URLs, "configuration error", `prune_on_push` while
  previewing, `max_age_days = 0`, short global keys once.
- [x] `T1-6`, `T1-7`, `D1-7`, `D1-8`, `L1-6` logging: forwarded headers,
  refused connections, the bind error, colours.
- [x] `P1-5`, `P1-10`, `P1-11`, `D1-12` (part) messages that say what can be
  done.
- [x] `P1-7` (part of `COR-55`) `restore --force` lists and asks.
- [x] `P1-6`, `D1-1` to `D1-6`, `D1-9` to `D1-11` the retention page, narrow
  screens, admin feedback, relist, the disabled filter, push key wording.
- [x] `L1-1` to `L1-5`, `L1-7`, `L1-9` to `L1-12`, `P1-8`, `K1-9` quick starts,
  certificates, Windows, production variants, testing a backup, the status
  line.
- [x] `K1-2` macOS CI advisory, `K1-3` the changelog cut, `K1-4` (`PROC-2`)
  this file cut, `K1-7` targets for every item, `K1-10` the commit in the
  version, `K1-11` `MNT-32` not planned.

Left open:

- [ ] `K1-1` release 0.11.0: prepared in round 3, tagged by the owner.
- [ ] `K1-5` (`INT-37`), `K1-6` (`SEC-58`), `K1-8` (`PROC-1`), `L1-8`: owner
  decisions, above.
- [ ] `P1-1` (rest) the retention startup line could count what the next
  cleanup deletes. Later.
- [ ] `P1-12` approving a version can make older ones retention candidates;
  say so after the approval. Later.
- [ ] `D1-5` (rest) an id search in the admin area; `D1-12` (rest)
  `yanuget admin show`. Later.
- [ ] `K1-10` (rest) container builds of `main` show the plain version, since
  `.git` is not in the build context. Later.

## Target releases

A proposal on top of 0.7.0, in the order the items depend on each other.

| Release | Items | Notes |
| --- | --- | --- |
| YANuget 0.8.0 | `INT-01`–`INT-05`, `INT-30`, `INT-32` | Released 2026-10-20, together with the fixes from the review of 2026-10-19, some of which need attention when upgrading (see CHANGELOG.md). |
| YANuget 0.9.0 | review fixes of 2026-10-19 and 2026-10-27 | Released 2026-10-28, schema 9. |
| YANuget 0.10.0 | review fixes of 2026-11-03, `retention.exclude_id_prefixes` | Released 2026-11-04, schema 10. |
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

---

## Archive

Each review's detail, with its ids unchanged:
[2026-09-30](reviews/2026-09-30.md), [2026-10-19](reviews/2026-10-19.md),
[2026-10-27](reviews/2026-10-27.md), [2026-11-03](reviews/2026-11-03.md),
[2026-11-16](reviews/2026-11-16.md), [2026-12-04](reviews/2026-12-04.md).
The internalizer's plan: [PLAN.md](crates/yanuget-internalize/PLAN.md).
