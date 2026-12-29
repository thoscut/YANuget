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
- [ ] Add the tag ruleset for `v*` (none exists, checked 2026-12-29), see
  [For the repository owner](#for-the-repository-owner) (`K2-10`).
- [ ] Merge #119, check the first CI run on `main` (re-run the macOS job if
  its runner was not acquired), set the date, tag `v0.11.0` (RELEASING.md).
- [ ] Publish the security advisories for `T-1`/`T-4`, `SEC-54`/`DEP-17` and
  `SEC-51`; drafts are in the project's shared files
  (`review-2026-12-29/advisories/`) (`K2-8`).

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

A review in three rounds by five reviewers, each round followed by its fixes:
a technical expert, a designer, a psychologist, a pedagogue and a critic. The
reports are in German, in the project's shared files
(`review-2026-12-29/runde-N/`); every id has an English line in
[reviews/2026-12-29.md](reviews/2026-12-29.md). Ids are `T`, `D`, `P`, `L`
and `K` with the round number (`T1-3`: technical, round 1, finding 3).

### Round 1

Fixed (see the changelog's *0.11.0*):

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

- [x] `K1-1` release 0.11.0: prepared in round 2 (`K2-1`); the owner's steps
  are under [Next release](#next-release-0110).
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

### Round 2

Round 2 checked round 1's changes first and what still blocked 0.11.0. It
found one regression (`T2-1`: `restore --force` stopped at a damaged live
database, the case a restore is for) and three messages that said something
untrue (`P2-1`, `P2-3`, `P2-4`). Fixed:

- [x] `T2-1`, `P2-3`, `P2-4`, `P2-12` `restore --force`: replaces a database
  it cannot read, names the backup's age and what is undone, counts like
  `backup`, and a "no" is no error.
- [x] `P2-1`, `P2-2`, `P2-11`, `T2-2`, `T2-6` configuration warnings that are
  true, given once, in the same words at startup and in `config check`.
- [x] `P2-5` to `P2-10`, `D2-9`, `D2-12`, `T2-7`, `T2-11` messages: identical
  re-push, version advice, approval in the wrong feed, the admin key's
  source, license flag, lockout.
- [x] `D2-1` to `D2-8`, `D2-10`, `L2-2` pages: narrow screens, notices read
  out and after every admin action, *List again* for a selection, the
  first-run page over HTTP, the multi-feed root, one wording for retention.
- [x] `T2-3`, `T2-4`, `T2-5`, `T2-8`, `T2-9`, `D2-14` version with commit in
  monitoring, one admin route list, test and packaging fixes, the banner's
  admin line.
- [x] `L2-1`, `L2-3` to `L2-11`, `D2-13` quick starts for PowerShell 5.1 and
  this machine only, plain HTTP, testing a backup in `backup.md`,
  CONTRIBUTING, "push key" in the docs, the id list in `reviews/`.
- [x] `K2-1` to `K2-6`, `K2-9` 0.11.0 prepared, changelog merged and cut,
  RELEASING.md for the new structure, this file's targets.

Left open: `K2-7` (merge, then a feature freeze for 0.11.0), `K2-8`,
`K2-10`, `K2-11` (the owner's steps above); `T2-10` with `SEC-53`;
`D2-11` not planned.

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
