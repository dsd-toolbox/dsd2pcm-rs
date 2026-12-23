[dsd2pcm-rs](../README.md) › [Documentation](README.md) › CI

# CI

The lab runs fast checks before each merge and the full release candidate gate before a tag. GitHub Actions runs two short checks on a push to `main`, and heavier portable checks on schedule, by hand and on `v*` tags. FUSE mounts and performance timing stay on the lab.

## Job placement

| Job | Where | Trigger | Release check covering it |
|---|---|---|---|
| `private-names` | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR and push to `main`; GitHub: push to `main`, nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge) |
| `lint` (format, clippy, docs build, script syntax, unit tests, selftests) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: push to `main`, nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge); candidate gate `tests` |
| `filter-tables` (NumPy check) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `tests` |
| `test-x86_64` (aggregator of three jobs `test-x86_64-simd-generic-sse2`, `test-x86_64-simd-avx2`, `test-x86_64-soak-release-flac`: SIMD levels generic and sse2; avx2 and avx2fma; short soak with the FLAC writer, consumer release profile and FLAC tests) | Lab (`ci.yml`) and GitHub (`ci.yml` `test-linux`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge); candidate gate `tests` and `soak` (1 h) |
| `test-linux` (`aarch64-linux`) | GitHub (`ci.yml`) and lab ARM chain (`candidate-gate.yml` `arm-test`, `arm-capi`, `arm-musl`; `nightly-arm.yml`) | GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags; Lab: `v*-rc*` tags and RC-tag dispatches only (advisory; skipped on nightly dispatches of `main`), `nightly-arm.yml` by hand only | Candidate gate `arm-report` (advisory) and `release.yml` Linux `aarch64` build |
| `test-i686` (32-bit x86) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `tests` |
| `test-other` (`aarch64-macos`, `x86_64-windows`) | GitHub (`ci.yml`) | Push to `main` (every merge), nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | `release.yml` macOS and Windows builds and byte-identity check |
| `profile-ab` (speed in a consumer's release profile) | GitHub (`ci.yml`) | `workflow_dispatch` only | Candidate gate `perf` |
| `capi` (C library, header, ASan/LSan/UBSan leak loop, no-claxon check) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge); candidate gate `capi` (1000 iterations) |
| `capi-src` (offline source archive, `unshare -rn`) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | `release.yml` offline source archive |
| `msrv` (minimum Rust version, 1.85 test build, offline archive) | Lab (`ci.yml`) and GitHub (`msrv.yml`) | Lab: PR; GitHub: nightly (05:41 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge) |
| `features` (4-job matrix: MSRV and stable, default off and all on; only feature is `flac`) | GitHub (`msrv.yml`) | Nightly (05:41 UTC), `workflow_dispatch`, `v*` tags | GitHub `msrv.yml` on `v*` tags and nightly |
| `deny` (`cargo-deny`: advisories, bans, licences, sources) | Lab (`ci.yml`) and GitHub (`deny.yml`) | Lab: PR; GitHub: nightly (05:37 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge) |
| `miri-short` (ID3 parser, decimator dispatch and the FLAC writer's argument checks, 15 min limit; libFLAC is C and Miri cannot run it, so only the Rust wrapper's checks that stop before it are in) | Lab (`ci.yml`, not required) | PR (skipped on Markdown-only PRs; not on a push of `main`, devsys#2410) | Candidate gate `miri` (21 shards) |
| `miri` (full, 14 shards, `max-parallel: 4`) | GitHub (`sanitizers.yml`) | Nightly (06:17 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `miri` (21 shards) |
| `tsan` (ThreadSanitizer, one job) | GitHub (`sanitizers.yml`) | Nightly (06:17 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `capi` (ThreadSanitizer step) |
| `fuzz-smoke` (10 s per target) | Lab (`ci.yml`, not required) | PR (skipped on Markdown-only PRs; not on a push of `main`, devsys#2410) | Candidate gate `fuzz` (1800 s per target) |
| `fuzz` (cargo-fuzz: 600 s/target weekly, 60 s/target on dispatch/tags) | GitHub (`fuzz.yml`) | Weekly Tue (04:41 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `fuzz` (1800 s per target) |
| `ClusterFuzzLite` (`nightly` 3600 s, `short` 300 s) | GitHub (`clusterfuzzlite.yml`) | Nightly (07:11 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `fuzz` (1800 s per target) |
| `codeql` (`rust`, `actions`) | GitHub (`codeql.yml`) | Nightly (04:23 UTC), `workflow_dispatch`, `v*` tags | GitHub `codeql.yml` on `v*` tags and nightly |
| `zizmor` (workflow security lint) | GitHub (`zizmor.yml`) | Nightly (05:19 UTC), `workflow_dispatch`, `v*` tags | GitHub `zizmor.yml` on `v*` tags and nightly |
| `scorecard` (OpenSSF Scorecard) | GitHub (`scorecard.yml`) | Weekly Mon (06:29 UTC), `workflow_dispatch`, `v*` tags | Informational (supply-chain score) |
| `docs` (versions, Quick start, offline links) | Lab (`ci.yml`) and GitHub (`docs.yml`: also shared lint, facts, external links, weekly `commands` and `facts-update`) | Lab: PR; GitHub: weekly Wed (06:17 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `docs` and `quickstart` |
| `docs-audit` (shared audit, command blocks, facts update) | GitHub (`docs-audit.yml`) | Monthly 4th (06:41 UTC), `workflow_dispatch` | Post-release audit |
| `bench` (speed vs `scarletbook-pcm`) | GitHub (`bench.yml`) | `workflow_dispatch` only | Candidate gate `perf` |
| `release` (cross-platform builds, byte identity, signing, crates.io, GitHub release) | GitHub (`release.yml`) | `v*` tags, `workflow_dispatch` (dry run) | Is the release gate for publishing |
| `candidate-gate` (`tests`, `fuzz`, `soak`, `miri`, `miri-shards` (lists the Miri tests, runs none; checks each runs once in the shards and the matrix), `capi`, `quickstart`, `docs`, `safety`, `quality`, `perf`, `arm-*` (RC tags only), `verdict`) | Lab (`candidate-gate.yml`) | `v*-rc*` tags, `workflow_dispatch`, nightly via `nightly-gate.yml` (04:07 UTC; skips `arm-*`) | Required `candidate-gate / verdict` before any final tag |
| `security-approvals`, `published-text`, `try`, `tag`, `release-major` | Lab | PRs / reviews / `workflow_dispatch` / push to `main` and `v*-rc*` tags | Required `security-approvals` on `main` |

Release candidates: the candidate gate (full Miri shards, fuzz, soak, C interface, ARM) takes about 450 runner-minutes. Until 23 Dec 2026 every merge to `main` tagged a new candidate: 7 candidates in 36 hours (four full gates, 1683 runner-minutes, 17 % of this repository's container-runner time in 49 hours), most of them for CI-only and documentation merges. The product now has `"release_owner": true` in `.forgejo/pipeline.json` (devsys `docs/release-owner.md`): a candidate is tagged only while the release owner's freeze is on (an open `Release X.Y.Z` issue labelled `release-freeze`), at most three per version. Between candidates `nightly-gate` and the pull-request checks cover `main`; no job of the gate is skipped or shortened.

`dependency-review.yml` was removed because GitHub never runs pull requests; dependency advisories, bans, licences and sources are checked by `cargo-deny` (lab pre-merge and GitHub nightly/tags), and GitHub Actions are SHA-pinned with Dependabot updates (`.github/dependabot.yml`).

On the lab, a pull request whose every changed file is Markdown does not compile. The required code jobs still report success, because those check names are required to merge. The docs jobs and the private-names scan still run. Anything that is not Markdown, an empty diff, or a diff the job cannot read, compiles and tests. `cancel-in-progress` is on for pull requests on the lab and per workflow/event/ref on GitHub (except `release.yml`, which never cancels a publish).

No `.packit.yaml` exists in this repository, so Fedora/EPEL and `aarch64` builds stay in the workflows above.

ClusterFuzzLite builds from `.clusterfuzzlite/` (a Dockerfile, `build.sh`, and `project.yaml`). It fuzzes the cargo-fuzz targets. The seed helper is not a target.

## Why the split

On the lab, a completed code pull request that ran full Miri took 47 to 131 minutes of wall time (median 86 minutes, 7 runs). One that did not took 4 to 11 minutes (median 8 minutes, 13 runs). Full Miri was eight jobs with limits of 60 and 120 minutes, so pre-merge CI keeps only the fast checks, a short Miri job and a 10-second fuzz smoke.

On GitHub, the organisation shares one free pool of about 20 concurrent runner jobs (5 macOS). Previously, a single push to `main` triggered over 40 jobs across 10 workflows, and pull requests also declared GitHub triggers. Restricting push to `main` to `lint` and `private-names` keeps push runs to 2 short jobs, removes all `pull_request` triggers, staggers schedules onto odd minutes, and caps the 14-shard Miri matrix at `max-parallel: 4`.

GitHub's hosted runners measured, as one job each: the C interface 22 to 27 minutes, the library tests 39 to 40, the container tests 26 to 42, and FLAC and frames together 14 to 17. Those are split into 14 shards (C interface 3, library 5, containers 4, FLAC and frames 1 each) with a 45-minute timeout per shard. At `max-parallel: 4`, the full nightly Miri run completes in about an hour without filling the shared pool. ThreadSanitizer stays one job: splitting it would rebuild the standard library once per piece, and it already fit in a 19-minute run.

## Rule for a new job

- Fast and blocking a merge (about 10 minutes or less): put it in the lab's pre-merge workflow with `cancel-in-progress` and the Markdown-only skip for required code jobs. Document it in the table above.
- Portable and slow (full Miri, ThreadSanitizer, feature matrix, macOS, Windows, ARM, CodeQL, long fuzz, coverage): put it in GitHub Actions on `schedule` (staggered odd minute), `workflow_dispatch`, and `tags: ["v*"]`. Never add `pull_request` to a GitHub workflow, and cap large matrices with `max-parallel`.
- Push to `main` on GitHub: keep to at most two short cheap jobs (`lint` and `private-names`).
- Needs the lab (FUSE mount, performance timing, hardware ARM, or the release candidate gate): keep it in the lab, off the pre-merge workflow unless it is a fast check.
- Every GitHub workflow pins actions by commit SHA, sets `permissions: contents: read`, sets a timeout under 6 hours, sets `concurrency` with `cancel-in-progress: true` (except `release.yml` and `bench.yml`), and caches what it rebuilds. It sets no repository secret. `security-events: write` is only for a SARIF upload, and the workflow says why. Scripts shared by both sides live under `.github/scripts`. Nothing in a public file names a machine, an address, or a private repository.

## See also

- [Which checks a pull request runs](lab-ci.md)
- [Testing for long-lived processes](testing.md)
- [Fuzzing](fuzzing.md)
- [Development](development.md)

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).

## Time limits of the GitHub `ci.yml` main jobs

The jobs of the public `ci.yml` that run on a push of `main` have `timeout-minutes`: `private-names` 10, `lint` 45, `test-other` (Windows and macOS) 60. The limits were set above normal run time with margin, without measured durations (infrastructure review of #487).

- `test-other` is not only a main job: it also runs on the nightly schedule, on manual dispatch and on tag runs, and the 60-minute limit applies to those runs too. Check the nightly duration against it, not only the main push.
- Baseline: the durations of the last three `main` runs of each job are recorded in the table below, from the job times GitHub shows. Update the table when a limit is changed, so the change has a baseline.

| Job | Limit | Last three `main` runs (minutes) | Nightly (minutes) |
| --- | --- | --- | --- |
| `private-names` | 10 | not yet recorded | n/a |
| `lint` | 45 | not yet recorded | n/a |
| `test-other` | 60 | not yet recorded | not yet recorded |

The durations are not filled in yet: the first main run after #487 had not been read when this was written, and the GitHub run list could not be read from the internal repository's host. Raise a limit when a recorded duration passes about two thirds of it.

## Fast tier of a pull request

Every job of the lab `ci.yml` on a pull request is part of the fast tier; the single required check is `fast-ok` (job `fast-ok`), which needs all of them: `private-names`, `lint`, `filter-tables`, `test-x86_64`, `test-i686`, `capi`, `capi-src`, `msrv`, `deny`, `docs` and `cross-check` (`fuzz-smoke` and `miri-short` run on every code pull request but stay advisory, as before) (cargo check of `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`). A job added to `ci.yml` is gated by adding it to the `needs` of `fast-ok`. Jobs of 3 minutes or less run on `lab-fast`; the test legs stay on `lab-container`. A pull request whose files are all Markdown skips the compile jobs (`doc-only.sh`); any other change, including `Cargo.lock`, toolchain files, workflows and build scripts, runs everything. `.github/scripts/ci-cache.sh` turns on sccache when the image has it. The current job image (`ci-dsd2pcm:1`) has no sccache and the sccache image is not built yet, so `ci-cache.sh enable` prints "cold build" and the build cache is not live until a job image with sccache is built and the workflows point at it (the lab keeps the list of job images, `images.list`, outside this repository). The long tier (full Miri, fuzz, soak, perf, ARM, sanitizers) is the candidate gate and the nightly gate.

Known limits of the fast tier (infrastructure review of #454, #460):

- The build cache is inert today: the job image (`ci-dsd2pcm:1`) does not install sccache, so `ci-cache.sh enable` does nothing and every job builds cold until an image layer with sccache ships. The lab-fast runners mount one sccache directory per host, shared by all jobs; once the image has sccache, pull-request jobs write to the cache that `main` jobs read. Read devsys `docs/ci-cache.md` before that layer ships.
- The 10-minute limit on the `lab-fast` jobs was set without measured durations. Record a cold and a warm run per job here and raise the limit when the margin is thin.
- `cross-check` is a cold `cargo check --all-targets` for two extra targets with 4 GB per job. An out-of-memory kill turns `fast-ok` red.
- `fast-ok` is the single required check only after the branch protection change is made; until then the previous set of required checks applies.
