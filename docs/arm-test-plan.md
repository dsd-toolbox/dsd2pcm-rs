[dsd2pcm-rs](../README.md) › [Documentation](README.md) › ARM (aarch64 Linux) test plan

# ARM (aarch64 Linux) test plan

Status: plan written 2026-12-09; ARM restored 2026-12-18 (the 2026-12-14 suspension is lifted). The ARM release check
runs as the legs `arm-test`, `arm-capi` and `arm-musl` of `.forgejo/workflows/candidate-gate.yml`, one after the other, on the lab ARM
runner (label `lab-arm64`, real hardware, no emulation). `.forgejo/workflows/nightly-arm.yml` is the by-hand run; there is no nightly
schedule. The measured times per leg are in the table below (each leg writes `arm-time.log` as an artifact, and the status `candidate-gate / arm` gives the three times).

Rules in force (since 2026-12-18): ARM is tested on real ARM hardware only (no qemu as a test signal; the
qemu row of `docs/release-test-plan.md` is a local aid, not ARM proof). Only arm64 labels are ever on the judy
runners (`lab-arm64`, `lab-arm64-fuse`), and no non-ARM job is put on them. The legs of this product run in
sequence on the one runner (`needs:`); there is no wide userland matrix as a gate leg. ARM CI (nightly, by hand and on `v*` tags) of the
public repository runs on GitHub's `ubuntu-24.04-arm` runners. No valgrind, fuzzing, Miri or multi-hour soak on
ARM: x86-64 covers those.

## What is published for ARM, and what proves it

| Artifact | Built | Tested before this plan | Tested by a lab leg once the runner exists |
|---|---|---|---|
| `dsd2pcm-VERSION-aarch64-linux.tar.gz` (glibc 2.17 or later) | GitHub `ubuntu-24.04-arm`, zig for glibc 2.17 | tests on GitHub's native arm runner (UBI 10), and under qemu-user in the local release test plan | `test-aarch64`, `capi-aarch64` (host build, not the glibc 2.17 build) |
| `dsd2pcm-VERSION-aarch64-linux-musl.tar.gz` | GitHub `ubuntu-24.04-arm` | built only; no test of the musl binary | `musl-aarch64` (builds, checks the ELF, runs `--version`) |
| `libdsd2pcm-VERSION-aarch64-linux.tar.gz` | GitHub `ubuntu-24.04-arm` | C tests on x86-64 only | `capi-aarch64` (header, C tests, ASan) |
| `dsd2pcm-VERSION-aarch64-macos.tar.gz` | GitHub `macos-26` | GitHub `macos-26` | none (Apple silicon, not Linux) |

A lab leg tests a build made on the lab board from the same source, not the release artifact
itself. The glibc 2.17 build and the musl archive are not unpacked and run on other userlands by
any leg yet (see the matrix below: planned).

## Limits

One runner slot, 6 cores, 7 GiB, NVMe. Hence: the legs run in the candidate gate and by hand, none nightly and none on a pull request; the gate legs run in sequence, never wide; one virtual machine at a time (2 GiB).

## Legs

Each leg says what it needs. "Runner" means a runner with the label `lab-arm64` (or
`lab-arm64-fuse`) registered on the board; the legs are enabled by setting the repository
variable `LAB_ARM64` (or `LAB_ARM64_FUSE`) to `true` (see "Skipping" below).

| Leg | What it runs | When | Blocks release | Needs |
|---|---|---|---|---|
| `test-aarch64` | tests at the two aarch64 levels (`generic` and `neon`), short soak, consumer release profile, on the board's RHEL 9.8 | candidate gate, by hand | yes (gate) | runner; Rust toolchain on the runner |
| `capi-aarch64` | C header check, C tests, ASan | candidate gate, by hand | yes (gate) | runner; gcc, clang |
| `musl-aarch64` | musl CLI build, ELF check, `--version` | candidate gate, by hand | yes (gate) | runner; musl target |
| `mount-aarch64` | `/dev/fuse` is usable (smoke only) | by hand | no | runner with label `lab-arm64-fuse` |
| userland matrix (planned) | the released `aarch64-linux` and `-musl` binaries in containers (Fedora, Debian, Ubuntu LTS, UBI 8, 9 and 10, Alma, Rocky, Alpine): `--version` and a reference conversion hashed and compared with x86-64 | candidate gate | yes, for the candidate | runner; rootless containers for the test account (image fix pending) |
| kernel matrix (planned) | the same binary in KVM guests with kernels 5.14 to 7.3, one at a time | candidate gate only | no | runner; KVM access for the test account |
| bare board | every leg above runs on the board itself (RHEL 9.8 image) | as above | as above | the board |

(The two "planned" rows are not written: they need the runner, rootless containers and KVM for the test account, in that order.)

Time per leg on the board, from the green gate of `v0.3.1-rc8` (run 30131), with the job limit beside it:

| Leg | Measured time | Limit |
|---|---|---|
| `test-aarch64` (gate job `arm-test`) | 21 min 31 s: tests at both SIMD levels 6 min 40 s, two soaks of 1000 iterations 10 min 23 s, release-profile tests 3 min 22 s | 120 min |
| `capi-aarch64` (gate job `arm-capi`) | 5 min 12 s | 60 min |
| `musl-aarch64` (gate job `arm-musl`) | 1 min 46 s | 60 min |
| `mount-aarch64` | not measured (by hand only) | - |

The limits leave room for a cold toolchain download and a slower board, so they stay.

## Product checks on ARM

- **Resident memory in the soak.** Growth on ARM was reported (public dsd2pcm-rs#33, #5 here). Measured on the
  board on 2026-12-23: the live heap does not grow, and the resident set, read after `malloc_trim(0)`, levels off.
  The growth was free memory held in glibc's per-thread arenas ([testing](testing.md#soak-test)). Both soaks of the
  release check (default arenas, and `MALLOC_ARENA_MAX=2`) keep watching it.

- **Output identical to x86-64.** The golden hashes in the tests (`identity.rs`, `golden_files.rs`)
  are the same on every platform (AGENTS.md, "Output stability"), so a green `test-aarch64` is the
  proof for the reference set. The candidate gate adds a comparison of the released aarch64 binary's
  output hashes with the x86-64 build's for the same inputs (planned).
- **SIMD against scalar.** aarch64 has two levels, `generic` and `neon`
  (`.github/scripts/test-simd-levels.sh` runs the tests at both). The golden hashes and identity
  tests must pass at each, so `neon` is checked byte for byte against `generic` and against the
  x86-64 hashes.

## A queued ARM leg in the candidate gate is not a stall of the release

ARM is advisory: the gate legs (`arm-test`, `arm-capi`, `arm-musl`) have no `LAB_ARM64` skip guard, run only for release
candidates (`v*-rc*` tags, or a candidate-gate dispatch with an RC tag `ref`; never on nightly dispatches of `main`),
and stay outside `candidate-gate / verdict`, so an offline or slow runner does not hold the candidate. The result is still required and
tracked: the job `arm-report` posts the status `candidate-gate / arm` and, when a leg that ran is red, opens one issue
for the product's developer. A leg that was skipped (non-RC run, or an x86-64 job was red, so the chain never started) is no ARM
result: no status and no issue. A candidate with no ARM status 48 hours after its tag raises a lab anomaly
(`arm-watch` in `nightly-gate.yml`). The limits and the measured times are
in the table above. A manual
`forge dispatch <repo> candidate-gate.yml <rc-tag>` shows how the chain and the verdict behave.

## Skipping while there is no runner (by-hand workflow only)

A job whose label no runner serves waits in the queue and never ends, so the legs are not allowed to
reach the queue: each has `if: vars.LAB_ARM64 == 'true'` (or `LAB_ARM64_FUSE`), and the `notice` job
(on an x86-64 runner) prints a `::notice::` saying the ARM legs were skipped and why. The
workflow is separate from `ci.yml`; the release check itself runs as the sequenced legs of the candidate gate. The
GitHub job `tests (aarch64-linux)` is not a required check: public pull requests do not run GitHub Actions, so it would never report
there. It runs nightly, by hand and on `v*` tags. To enable: register the runner, set
the variable to `true`. To disable: set it to `false`.

## Setup of the Rust legs

The Rust legs run in a Fedora image pinned by digest, but `dnf` installs the toolchain packages from the
live repositories, so those packages can change between runs. This is accepted. `arm-setup.sh` runs
`git config --system --add safe.directory '*'`: fine in a throwaway job container; do not copy it into a
job on a persistent host.

## Not covered (plainly)

- The release artifacts themselves are not run on ARM by the lab (only by a planned gate leg);
  GitHub's runner is what proves the glibc 2.17 build today.
- No 32-bit ARM, no big-endian, no Windows on ARM, no macOS on ARM in the lab.
- Performance on the lab board: only the leg times above; `docs/performance.md` has GitHub-runner figures.
- No emulation (qemu) as a test signal; no valgrind, fuzzing, Miri or multi-hour soak on ARM.
- Sanitizers other than ASan in the C tests, Miri, fuzzing: x86-64 only.
- Kernels older than 5.14 and non-Linux systems; FreeBSD guests are available on the board but no leg uses them.
- Real-file corpus: not on the runners (candidate gate item 6).

## See also

- [Release test plan](release-test-plan.md): the checks before a tag
- [Releasing](release.md): what a release publishes, with the Linux aarch64 files

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
