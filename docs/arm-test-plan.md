# ARM (aarch64 Linux) test plan

Status: plan written 9 December 2026; ARM restored on real ARM hardware by owner order of 18 December 2026
(tracking: #186; the suspension of 14 December is lifted). The legs are in `.forgejo/workflows/nightly-arm.yml`
and are skipped, with a notice, while the repository variable `LAB_ARM64` is not `true`. There is **no nightly
schedule**: the ARM legs run on the candidate gate, on a tag candidate and by hand. No lab ARM run on judy is
linked yet; the first one is linked from #55 and #186. Timings below are marked "to measure" until a run on
judy has produced them: no leg is sized from a guess.

Rules in force (owner, 18 Dec 2026): ARM is tested on real ARM hardware only (no qemu as a test signal; the
qemu row of `docs/release-test-plan.md` is a local aid, not ARM proof). Only arm64 labels are ever on the judy
runners (`lab-arm64`, `lab-arm64-fuse`), and no non-ARM job is put on them. The legs of this product run in
sequence on the one runner (`needs:`); there is no wide userland matrix as a gate leg. Per-push ARM CI of the
public repository runs on GitHub's `ubuntu-24.04-arm` runners. No valgrind, fuzzing, Miri or multi-hour soak on
ARM: x86-64 covers those.

## What is published for ARM, and what proves it

| Artifact | Built | Tested before this plan | Tested by a lab leg once the runner exists |
|---|---|---|---|
| `dsd2pcm-VERSION-aarch64-linux.tar.gz` (glibc 2.17 or later) | GitHub `ubuntu-24.04-arm`, zig for glibc 2.17 | tests on GitHub's native arm runner (UBI 10), and under qemu-user in the local release test plan | `test-aarch64`, `capi-aarch64` (host build, not the glibc 2.17 build) |
| `dsd2pcm-VERSION-aarch64-linux-musl.tar.gz` | GitHub `ubuntu-24.04-arm` | built only; no test of the musl binary | `musl-aarch64` (builds, checks the ELF, runs `--version`) |
| `libdsd2pcm-VERSION-aarch64-linux.tar.gz` | GitHub `ubuntu-24.04-arm` | C tests on x86-64 only | `capi-aarch64` (header, C tests, ASan) |
| `dsd2pcm-VERSION-aarch64-macos.tar.gz` | GitHub `macos-15` | GitHub `macos-15` | none (Apple silicon, not Linux) |

A lab leg tests a build made on the lab board from the same source, not the release artifact
itself. The glibc 2.17 build and the musl archive are not unpacked and run on other userlands by
any leg yet (see the matrix below: planned).

## Limits

One runner slot (judy, Jetson Orin Nano), 6 cores, 7 GiB usable, NVMe, 150-minute job limit, heat rules of
devsys#711. Hence: the legs run in sequence on the candidate gate, on a tag candidate and by hand, none on a
pull request and none nightly; the ARM check of a candidate blocks the aarch64 files of that release; one
virtual machine at a time (2 GiB).

## Legs

Each leg says what it needs. "Runner" means a runner with the label `lab-arm64` (or
`lab-arm64-fuse`) registered on the board; the legs are enabled by setting the repository
variable `LAB_ARM64` (or `LAB_ARM64_FUSE`) to `true` (see "Skipping" below).

| Leg | What it runs | When | Blocks release | Needs |
|---|---|---|---|---|
| `test-aarch64` | tests at the one aarch64 level (`generic`), short soak (RSS growth recorded, see below), consumer release profile, on the board's RHEL 9.8 | candidate gate, tag candidate, by hand | yes, for the aarch64 files (release check) | runner; Rust toolchain on the runner |
| `capi-aarch64` | C header check, C tests, ASan | candidate gate, tag candidate, by hand | yes, as above | runner; gcc, clang |
| `musl-aarch64` | musl CLI build, ELF check, `--version` | candidate gate, tag candidate, by hand | no | runner; musl target |
| `mount-aarch64` | `/dev/fuse` is usable (smoke only) | candidate gate, tag candidate, by hand | no | runner with label `lab-arm64-fuse` |
| userland matrix (planned) | the released `aarch64-linux` and `-musl` binaries in containers (Fedora, Debian, Ubuntu LTS, UBI 8/9/10, Alma, Rocky, Alpine): `--version` and a reference conversion hashed and compared with x86-64 | candidate gate | yes, for the candidate | runner; rootless containers for the test account (image fix pending) |
| kernel matrix (planned) | the same binary in KVM guests with kernels 5.14 to 7.3, one at a time | candidate gate only | no | runner; KVM access for the test account |
| bare board | every leg above runs on the board itself (RHEL 9.8 image) | as above | as above | the board |

(The two "planned" rows are not written: they need the runner, rootless containers and KVM for the test account, in that order.)

Time per leg on judy (to measure; fill in from the first run, then size `timeout-minutes` from it):

| Leg | Measured time | Run |
|---|---|---|
| `test-aarch64` | to measure | - |
| `capi-aarch64` | to measure | - |
| `musl-aarch64` | to measure | - |
| `mount-aarch64` | to measure | - |

## Product checks on ARM

- **Soak RSS growth.** Growth of resident memory in the soak on ARM was reported (public dsd2pcm-rs#33, #5
  here). The short soak is part of the release check; the cause (allocator arenas, `MALLOC_ARENA_MAX`) is to
  be reproduced on judy and either fixed or documented with data. Open until measured.

- **Output identical to x86-64.** The golden hashes in the tests (`identity.rs`, `golden_files.rs`)
  are the same on every platform (AGENTS.md, "Output stability"), so a green `test-aarch64` is the
  proof for the reference set. The candidate gate adds a comparison of the released aarch64 binary's
  output hashes with the x86-64 build's for the same inputs (planned).
- **SIMD against scalar.** aarch64 has one level, `generic` (`.github/scripts/test-simd-levels.sh`):
  there is no hand-written NEON path, the generic kernels are vectorised by the compiler. So
  "SIMD against scalar" has nothing to compare on ARM; the identity tests against the x86-64 hashes
  cover the compiled result instead. If a NEON kernel is added, add its level to the script and
  this table.

## Skipping while there is no runner

A job whose label no runner serves waits in the queue and never ends, so the legs are not allowed to
reach the queue: each has `if: vars.LAB_ARM64 == 'true'` (or `LAB_ARM64_FUSE`), and the `notice` job
(on an x86-64 runner) prints a `::notice::` saying the ARM legs were skipped and why. The
workflow is separate from `ci.yml`; its legs become a sequenced part of the candidate gate (#186). The required
GitHub check `tests (aarch64-linux)` comes back once it is green, through the documented ruleset flow. To enable: register the runner, set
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
