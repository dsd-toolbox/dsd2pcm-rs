[dsd2pcm-rs](../README.md) › [Documentation](README.md) › CI

# CI

The lab runs fast checks before each merge and the full release candidate gate before a tag. GitHub Actions runs two short checks and the Windows and macOS tests on a push to `main`, and heavier portable checks on schedule, by hand and on `v*` tags. FUSE mounts and performance timing stay on the lab.

## Job placement

| Job | Where | Trigger | Release check covering it |
|---|---|---|---|
| `private-names` | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR and push to `main`; GitHub: push to `main`, nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge) |
| `pipeline-selftest` (tests of the lab's pipeline scripts) | Lab (`ci.yml`) | PR and push to `main` | Not in the `needs` of `fast-ok`; the required `lint` job runs the same tests on a PR |
| `lint` (format, clippy, docs build, script syntax, unit tests, selftests) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: push to `main`, nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge); candidate gate `tests` |
| `filter-tables` (NumPy check) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR (checks only when the PR changes `tools/filters/`, the committed tables or the workflow itself); GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `tests` |
| `test-x86_64` (one job, three lanes at the same time, `.github/scripts/test-x86_64-lanes.sh`: every SIMD level; consumer release profile tests; short soak with the FLAC writer and the FLAC tests) | Lab (`ci.yml`) and GitHub (`ci.yml` `test-linux`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge); candidate gate `tests` and `soak` (1 h) |
| `test-linux` (`aarch64-linux`) | GitHub (`ci.yml`) and lab ARM chain (`candidate-gate.yml` `arm-test`, `arm-capi`, `arm-musl`; `nightly-arm.yml`) | GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags; Lab: `v*-rc*` tags and RC-tag dispatches only (advisory; skipped on nightly dispatches of `main`), `nightly-arm.yml` by hand only | Candidate gate `arm-report` (advisory) and `release.yml` Linux `aarch64` build |
| `test-i686` (32-bit x86) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `tests` |
| `test-other` (`x86_64-windows`) | GitHub (`ci.yml`) | Push to `main` (every merge), nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | `release.yml` Windows builds and byte-identity check |
| `macos` (tests on Apple silicon) | GitHub (`macos.yml`) | Nightly (05:47 UTC), `workflow_dispatch`, `v*` tags | None before a tag: no merge and no release waits for macOS. `release.yml` tests the macOS files before it adds them to the release |
| `profile-ab` (speed in a consumer's release profile) | GitHub (`ci.yml`) | `workflow_dispatch` only | Candidate gate `perf` |
| `capi` (C library, header, ASan/LSan/UBSan leak loop, no-claxon check) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge); candidate gate `capi` (1000 iterations) |
| `capi-src` (offline source archive, `unshare -rn`) | Lab (`ci.yml`) and GitHub (`ci.yml`) | Lab: PR; GitHub: nightly (05:23 UTC), `workflow_dispatch`, `v*` tags | `release.yml` offline source archive |
| `msrv` (minimum Rust version, 1.85 test build, offline archive) | Lab (`ci.yml`) and GitHub (`msrv.yml`) | Lab: PR; GitHub: nightly (05:41 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge) |
| `features` (4-job matrix: MSRV and stable, default off and all on; the minimum Rust leaves out `flac-encode`, which needs 1.85) | GitHub (`msrv.yml`) | Nightly (05:41 UTC), `workflow_dispatch`, `v*` tags | GitHub `msrv.yml` on `v*` tags and nightly |
| `deny` (`cargo-deny`: advisories, bans, licences, sources) | Lab (`ci.yml`) and GitHub (`deny.yml`) | Lab: PR; GitHub: nightly (05:37 UTC), `workflow_dispatch`, `v*` tags | Required on `main` (lab pre-merge) |
| `miri-short` (ID3 parser, decimator dispatch, the FLAC writer's argument checks and two short FLAC streams, 15 min limit) | Lab (`ci.yml`, not required) | PR (skipped on Markdown-only PRs; not on a push of `main`) | Candidate gate `miri` (28 shards) |
| `miri` (full, 19 shards, `max-parallel: 4`) | GitHub (`sanitizers.yml`) | Nightly (06:17 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `miri` (28 shards) |
| `tsan` (ThreadSanitizer, one job) | GitHub (`sanitizers.yml`) | Nightly (06:17 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `capi` (ThreadSanitizer step) |
| `fuzz-smoke` (10 s per target) | Lab (`ci.yml`, not required) | PR (skipped on Markdown-only PRs; not on a push of `main`) | Candidate gate `fuzz` (1800 s per target) |
| `fuzz` (cargo-fuzz: 600 s/target weekly, 60 s/target on dispatch/tags) | GitHub (`fuzz.yml`) | Weekly Tue (04:41 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `fuzz` (1800 s per target) |
| `ClusterFuzzLite` (`nightly` 3600 s, `short` 300 s) | GitHub (`clusterfuzzlite.yml`) | Nightly (07:11 UTC), `workflow_dispatch` (the short job; with the input `long` the nightly one), `v*` tags | Candidate gate `fuzz` (1800 s per target) |
| `codeql` (`rust`, `actions`) | GitHub (`codeql.yml`) | Nightly (04:23 UTC), `workflow_dispatch`, `v*` tags | GitHub `codeql.yml` on `v*` tags and nightly |
| `zizmor` (workflow security lint) | GitHub (`zizmor.yml`) | Nightly (05:19 UTC), `workflow_dispatch`, `v*` tags | GitHub `zizmor.yml` on `v*` tags and nightly |
| `scorecard` (OpenSSF Scorecard) | GitHub (`scorecard.yml`) | Weekly Mon (06:29 UTC), `workflow_dispatch`; not on tags, the tool accepts only the default branch | Informational (supply-chain score) |
| `docs` (versions, Quick start, offline links) | Lab (`ci.yml`) and GitHub (`docs.yml`: also shared lint, facts, external links, weekly `commands` and `facts-update`) | Lab: PR; GitHub: weekly Wed (06:17 UTC), `workflow_dispatch`, `v*` tags | Candidate gate `docs` and `quickstart` |
| `docs-audit` (shared audit, command blocks, facts update) | GitHub (`docs-audit.yml`) | Monthly 4th (06:41 UTC), `workflow_dispatch` | Post-release audit |
| `bench` (speed vs `scarletbook-pcm`) | GitHub (`bench.yml`) | `workflow_dispatch` only | Candidate gate `perf` |
| `differential-readers` (the DSF and DFF readers against ffmpeg, with planted differences that must fail) | Lab (`ci.yml`) | PR (skipped on Markdown-only PRs) | None for the readers. The conversion is compared with audioproof's reference decoder in the candidate gate's `quality` job; see [differential tests](../tools/differential/README.md) |
| `release` (cross-platform builds, byte identity, signing, crates.io, GitHub release) | GitHub (`release.yml`) | `v*` tags except release candidates (`v*-rc*`), `workflow_dispatch` (dry run) | Is the release gate for publishing. Signing and crates.io start by themselves after a 10-minute wait, without an approval; cancel the run to stop a release ([release process](release.md)) |
| `candidate-gate` (`tests`, `fuzz`, `soak`, `miri`, `miri-shards` (lists the Miri tests, runs none; checks each runs once in the shards and the matrix), `capi`, `quickstart`, `docs`, `safety`, `quality`, `perf`, `arm-*` (RC tags only), `verdict`) | Lab (`candidate-gate.yml`) | `v*-rc*` tags, `workflow_dispatch` (input `only`: just the named jobs, no verdict), nightly via `nightly-gate.yml` (04:07 UTC; skips `arm-*`) | Required `candidate-gate / verdict` before any final tag |
| `security-approvals`, `published-text`, `try`, `tag`, `release-major` | Lab | PRs / reviews / `workflow_dispatch` / push to `main` and `v*-rc*` tags | Required `security-approvals` on `main` |

Release candidates: the candidate gate (full Miri shards, fuzz, soak, C interface, ARM) takes about 450 runner-minutes. Until 23 Dec 2026 every merge to `main` tagged a new candidate: 7 candidates in 36 hours (four full gates, 1683 runner-minutes, 17 % of this repository's container-runner time in 49 hours), most of them for CI-only and documentation merges. The product now has `"release_owner": true` in `.forgejo/pipeline.json`: a candidate is tagged only while the release owner's freeze is on (an open `Release X.Y.Z` issue labelled `release-freeze`), at most three per version. Between candidates `nightly-gate` and the pull-request checks cover `main`; no job of the gate is skipped or shortened.

`dependency-review.yml` was removed because GitHub never runs pull requests; dependency advisories, bans, licences and sources are checked by `cargo-deny` (lab pre-merge and GitHub nightly/tags), and GitHub Actions are SHA-pinned with Dependabot updates (`.github/dependabot.yml`).

On the lab, a pull request whose every changed file is Markdown does not compile. The required code jobs still report success, because those check names are required to merge. The docs jobs and the private-names scan still run. Anything that is not Markdown, an empty diff, or a diff the job cannot read, compiles and tests. `cancel-in-progress` is on for pull requests on the lab and per workflow/event/ref on GitHub (except `release.yml`, which never cancels a publish).

No `.packit.yaml` exists in this repository, so Fedora/EPEL and `aarch64` builds stay in the workflows above.

ClusterFuzzLite builds from `.clusterfuzzlite/` (a Dockerfile, `build.sh`, and `project.yaml`). It fuzzes the cargo-fuzz targets. The seed helper is not a target.

## Why the split

On the lab, a completed code pull request that ran full Miri took 47 to 131 minutes of wall time (median 86 minutes, 7 runs). One that did not took 4 to 11 minutes (median 8 minutes, 13 runs). Full Miri was eight jobs with limits of 60 and 120 minutes, so pre-merge CI keeps only the fast checks, a short Miri job and a 10-second fuzz smoke.

On GitHub, the organisation shares one free pool of about 20 concurrent runner jobs (5 macOS). Previously, a single push to `main` triggered over 40 jobs across 10 workflows, and pull requests also declared GitHub triggers. A push to `main` now runs four jobs: `lint`, `private-names` and `test-other` on Windows and on macOS. The split also removed all `pull_request` triggers, moved schedules onto staggered odd minutes, and capped the 19-shard Miri matrix at `max-parallel: 4`.

GitHub's hosted runners measured, as one job each: the C interface 22 to 27 minutes, the library tests 39 to 40, the container tests 26 to 42, and FLAC and frames together 14 to 17. Those are split into 19 shards (C interface 3, library 8, containers 6, FLAC and frames 1 each) with a 45-minute timeout per shard. Until 2026-12-23 they were 14 (library 5, containers 4), and some nightly shards were cancelled at that limit ([measured times](testing.md#miri)). At `max-parallel: 4`, the full nightly Miri run should take 60 to 90 minutes without filling the shared pool. ThreadSanitizer stays one job: splitting it would rebuild the standard library once per piece, and it already fit in a 19-minute run.

## Rule for a new job

- Fast and blocking a merge (about 10 minutes or less): put it in the lab's pre-merge workflow with `cancel-in-progress` and the Markdown-only skip for required code jobs. Document it in the table above.
- Portable and slow (full Miri, ThreadSanitizer, feature matrix, macOS, Windows, ARM, CodeQL, long fuzz, coverage): put it in GitHub Actions on `schedule` (staggered odd minute), `workflow_dispatch`, and `tags: ["v*"]`. Never add `pull_request` to a GitHub workflow, and cap large matrices with `max-parallel`.
- Push to `main` on GitHub: keep to `lint`, `private-names` and `test-other` (Windows, so that a break shows on the merge that caused it). By the nightly times in the [table below](#time-limits-of-the-github-ciyml-main-jobs) `test-other` adds about 6 minutes of hosted runner time per merge. Add no other job there.
- Needs the lab (FUSE mount, performance timing, hardware ARM, or the release candidate gate): keep it in the lab, off the pre-merge workflow unless it is a fast check.
- Every GitHub workflow pins actions by commit SHA, sets `permissions: contents: read`, sets a timeout under 6 hours, sets `concurrency` with `cancel-in-progress: true` (except `release.yml` and `bench.yml`), and caches what it rebuilds. It sets no repository secret. `security-events: write` is only for a SARIF upload, and the workflow says why. Scripts shared by both sides live under `.github/scripts`. Nothing in a public file names a machine, an address, or a private repository.

## Time limits of the GitHub `ci.yml` main jobs

The jobs of the public `ci.yml` that run on a push of `main` have `timeout-minutes`: `private-names` 10, `lint` 45, `test-other` (Windows and macOS) 60. The limits are far above the measured times below, so a job that reaches one is stuck.

- `test-other` also runs on the nightly schedule, on manual dispatch and on tag runs, and the 60-minute limit applies there too.
- The macOS tests are in `macos.yml` since 0.3.4 and run on `macos-26`. Until 0.3.2 it ran on `macos-15`, for which GitHub often had no free machine on 22 and 23 Dec 2026: the job was cancelled after about 15 minutes with "not acquired by Runner of type hosted", before any step ran. If that happens again, re-run the failed job on the same commit; it is not a code fault. `macos-26` can run short too. `release.yml` builds, tests and checks the Apple silicon files on `macos-26` too, from 0.3.2 on; it signs them on `macos-15-intel` from 0.3.3 on. On Apple silicon nothing is tested on macOS 15 any more; the Intel files still are (`macos-15-intel`). All files are built for macOS 11 or later.
- Update the table when a limit is changed, so the change has a baseline. Raise a limit when a recorded duration passes about two thirds of it.

| Job | Limit | Last three `main` runs | Nightly |
| --- | --- | --- | --- |
| `private-names` | 10 min | 17 s, 18 s, 15 s (21 Dec 2026) | 17 s |
| `lint` | 45 min | 44 s, 42 s, 52 s (21 Dec 2026) | 41 s |
| `test-other`, Windows | 60 min | not on `main` pushes before 23 Dec 2026 | 5 min 43 s, 5 min 13 s |
| `test-other`, macOS | 60 min | not on `main` pushes before 23 Dec 2026 | on `macos-15`: 2 min 0 s; cancelled at 16 min 30 s on 22 Dec 2026 |

## Fast tier of a pull request

Every job of the lab `ci.yml` on a pull request is part of the fast tier. The job `fast-ok` sums them up and is meant to become the single required check; it needs all of them: `private-names`, `lint`, `filter-tables`, `test-x86_64`, `test-i686`, `capi`, `capi-src`, `msrv`, `deny`, `docs`, `differential-readers` and `cross-check` (`fuzz-smoke` and `miri-short` run on every code pull request but stay advisory, as before) (cargo check of `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`). A job added to `ci.yml` is gated by adding it to the `needs` of `fast-ok`. Jobs that usually take about 3 minutes or less run on `lab-fast`; the test legs and `msrv` run on `lab-container`. A pull request whose files are all Markdown skips the compile jobs (`doc-only.sh`); any other change, including `Cargo.lock`, toolchain files, workflows and build scripts, runs everything. `.github/scripts/ci-cache.sh` turns on sccache when the job image has it; the current image does not, so every job builds cold. The long tier (full Miri, fuzz, soak, perf, ARM, sanitizers) is the candidate gate and the nightly gate.

Known limits of the fast tier:

- There is no build cache, and none is planned: a trial saved about 25 seconds per job. Before an image with sccache is used, decide who may write the cache: with one cache directory per host, pull-request jobs would write entries that other jobs read.
- `cross-check` is a cold `cargo check --all-targets` for two extra targets with 4 GB of memory per job. An out-of-memory kill would turn `fast-ok` red. None of the 32 runs measured below had one.
- `fast-ok` is not a required check yet. On 23 Dec 2026 `main` requires `private-names`, `lint`, `test-x86_64`, `capi`, `deny`, `msrv` and `security-approvals`. Until `fast-ok` is added, a red `filter-tables`, `test-i686`, `capi-src`, `docs`, `differential-readers` or `cross-check` does not block a merge by itself.

### Time limits of the lab fast jobs

Measured on 23 Dec 2026 from the first to the last line of each job's log, over the 35 finished pull-request runs of that day from 12:28 to 16:34 UTC. Passed jobs only, without the ones that skipped their work on a Markdown-only change. All of them are cold builds, so there is no warm column. Waiting for a runner is not included.

A job on `lab-fast` may not have a limit above 10 minutes (the `fast-lane` check enforces it), so a job that outgrows the limit moves to `lab-container` or is split. `msrv` moved to `lab-container` with a 30-minute limit on 24 Dec 2026, after a run reached the 10 minutes; its times below were measured on `lab-fast`.

| Job | Limit | Runs | Median | Longest |
| --- | --- | --- | --- | --- |
| `changes` | 10 min | 35 | 12 s | 36 s |
| `private-names` | 10 min | 35 | 16 s | 55 s |
| `lint` | 10 min | 31 | 1 min 21 s | 3 min 7 s |
| `capi` | 10 min | 32 | 1 min 22 s | 3 min 31 s |
| `capi-src` | 10 min | 32 | 36 s | 1 min 35 s |
| `msrv` | 30 min | 32 | 3 min 0 s | 6 min 51 s |
| `deny` | 10 min | 32 | 17 s | 54 s |
| `docs` | 10 min | 35 | 14 s | 33 s |
| `cross-check` | 10 min | 32 | 35 s | 2 min 12 s |

## See also

- [Which checks a pull request runs](lab-ci.md)
- [Testing for long-lived processes](testing.md)
- [Fuzzing](fuzzing.md)
- [Development](development.md)

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
