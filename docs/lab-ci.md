[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Lab CI

# Lab CI: which check runs when

The lab's own runners run the Linux x86-64 checks of the GitHub workflows (`.forgejo/workflows/ci.yml`)
and the release candidate gate (`.forgejo/workflows/candidate-gate.yml`). Each job runs in the image built
from `.forgejo/dsd2pcm-gate.Containerfile`. aarch64 Linux, macOS and Windows stay on GitHub.

The long checks (Miri, four jobs of 60 to 90 minutes, and the 60-second fuzz smoke run) do not run on every
commit. A small first job, `changes`, runs `.github/scripts/needs-long-checks.sh` on the pull request's diff.

| Check | Pull request | Push to `main` | Nightly (on `main`) | Candidate gate |
|---|---|---|---|---|
| Format, lint, docs build, shell parse (`lint`) | every one | yes | no | yes (own jobs) |
| Private-names scan, filter tables, tests (x86_64, i686), C interface, C source archive, MSRV, deny, docs | every one | yes | no | yes (own jobs) |
| ThreadSanitizer (`tsan`) | no | yes | no | no |
| Miri (`miri`, four parts) | only if the change needs it | no | yes | yes, complete, every time |
| Fuzz smoke (`fuzz-smoke`) | only if the change needs it | no | yes | yes, every target for 1800 s, every time |

A pull request needs the long checks when it changes any of:

- `crates/dsd2pcm/src/` (parsers, decimator inner loops, dispatch) and `crates/dsd2pcm/tests/`,
- `crates/dsd2pcm-capi/` (the C interface: FFI, header, build script),
- `fuzz/`,
- `crates/dsd2pcm-cli/src/windows.rs`,
- manifests, lock files and toolchain pins,
- the scripts and workflows that run these checks (`miri-core.sh`, `fuzz-smoke.sh`, `release-test.sh`,
  `needs-long-checks.sh` and its test, `ci.yml`, `candidate-gate.yml`, the image's `Containerfile`),
- any other `.rs`, `.c` or `.h` file that contains `unsafe` (before or after the change).

When in doubt a path is in the list. The list lives in `.github/scripts/needs-long-checks.sh`; its test
(`needs-long-checks-test.sh`) runs in `lint`. The long checks are skipped only on a clear "no": an error in the
script or a failed `changes` job runs them. Script and workflow come from the pull request itself, so this is no
protection against a pull request that changes them; the candidate gate is.

Nothing is released without the long checks: the candidate gate's `miri` and `fuzz` jobs are required by its
`verdict` job, and the gate runs on the exact commit being released. The nightly run on `main` catches
anything a pull request skipped; a push to `main` does not cancel it.
