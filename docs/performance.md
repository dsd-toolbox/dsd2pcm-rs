[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Performance

# Performance

Speed of DSD64 to 24-bit PCM with the `precise` filter (the default from 0.2.0) and the
`fast` filter (scarletbook-pcm 0.7.0's, the default up to 0.1.2), against scarletbook-pcm
0.7.0. `precise` trades CPU time for quality: it takes 1.3 to 1.9 times scarletbook-pcm's
time. `fast` gives scarletbook-pcm's output byte for byte and is faster than it on x86-64.

## precise and fast against scarletbook-pcm 0.7.0

Measured 2026-11-24 on pre-release builds of 0.2.0: `fast` with the 0.2.0 kernels, and
`precise` from the build that added it (commit `6d4dfa7`), which does not yet have the 0.2.0 kernel changes
(its `fast` path ran at 0.1.2's speed there). Intel Core i9-13900H, Fedora, `powersave`
governor, turbo on; built for the x86-64 baseline (`-C target-cpu=x86-64`, as the release
builds), AVX2 kernels picked at run time. Inputs: generated music-like DSD64 files
(`.github/scripts/make-test-dsf.py --music 30 2` and `--music 10 6`), converted in memory;
one warm-up and five timed runs per cell, median reported. Every `fast` output had the same
hash as scarletbook-pcm 0.7.0's. "Frames" is runs of four SACD frames with their
neighbours, as a SACD file system reads them; "file" is whole-file conversion.

Speed relative to scarletbook-pcm 0.7.0 (above 1.00x is faster), and `precise` in multiples
of real time:

| Setting | Cores | 2 ch `fast` | 2 ch `precise` | 2 ch `precise`, × real time | 6 ch `fast` | 6 ch `precise` | 6 ch `precise`, × real time |
|---|---|---:|---:|---:|---:|---:|---:|
| Frames, 88.2 kHz, 40 kHz | P-core, 1 thread | 1.11x | 0.53x | 183 | 1.12x | 0.54x | 60 |
| Frames, 176.4 kHz, 40 kHz | P-core, 1 thread | 1.15x | 0.63x | 159 | 1.14x | 0.64x | 52 |
| Frames, 352.8 kHz, wide | P-core, 1 thread | 1.19x | 0.74x | 118 | 1.19x | 0.75x | 38 |
| File, 176.4 kHz, 40 kHz | P-core, 1 thread | 1.16x | 0.64x | 162 | 1.16x | 0.65x | 54 |
| Frames, 88.2 kHz, 40 kHz | E-core, 1 thread | 1.18x | 0.52x | 71 | 1.21x | 0.54x | 24 |
| Frames, 176.4 kHz, 40 kHz | E-core, 1 thread | 1.19x | 0.64x | 60 | 1.21x | 0.65x | 20 |
| Frames, 352.8 kHz, wide | E-core, 1 thread | 1.18x | 0.71x | 42 | 1.19x | 0.72x | 14 |
| File, 176.4 kHz, 40 kHz | E-core, 1 thread | 1.17x | 0.64x | 62 | 1.20x | 0.65x | 21 |
| Frames, 88.2 kHz, 40 kHz | 12 P-core threads | 1.22x | 0.55x | 1217 | 1.21x | 0.56x | – |
| Frames, 176.4 kHz, 40 kHz | 12 P-core threads | 1.20x | 0.64x | 1052 | 1.22x | 0.65x | – |
| Frames, 352.8 kHz, wide | 12 P-core threads | 1.22x | 0.75x | 779 | 1.25x | 0.77x | – |
| Frames, 88.2 kHz, 40 kHz | 8 E-core threads | 1.17x | 0.53x | 544 | 1.19x | 0.54x | – |
| Frames, 176.4 kHz, 40 kHz | 8 E-core threads | 1.16x | 0.62x | 460 | 1.16x | 0.62x | – |
| Frames, 352.8 kHz, wide | 8 E-core threads | 1.11x | 0.67x | 315 | 1.13x | 0.68x | – |

- `precise` takes 1.80 to 1.91 times scarletbook-pcm's time at 88.2 kHz, 1.53 to 1.62 times
  at 176.4 kHz and 1.30 to 1.50 times at 352.8 kHz `wide`. Against `fast` in the same build
  it costs 1.55 to 2.17 times the time on these settings (1.28 to 1.41 times whole-file on
  all cores, where scarletbook-pcm, which converts a whole file on one thread, has no row).
- `fast` is 1.11 to 1.25 times scarletbook-pcm's speed on every setting here.
- The spread of the five runs in a cell was 1.5 % or less in most cells and 3.9 % at most;
  each cell is one process, so treat differences under about 2 % as level.

## Weakest realistic CPU

Weakest realistic CPU (x86-64 baseline, single efficiency core): `precise` against `fast`,
stereo and 5.1, 88.2 and 176.4 kHz. No measurement has been made yet; it is not part of any release.

## fast against scarletbook-pcm 0.7.0 (0.1.x measurements)

The sections below measure the `fast` filter (the default up to 0.1.2), against
scarletbook-pcm 0.7.0, whose output it matches byte for byte. They were taken on 0.1.x
releases; the 0.2.0 kernels measured as fast or faster on the same settings
([above](#precise-and-fast-against-scarletbook-pcm-070)). Numbers are multiples of real
time (higher is faster), best of three runs over 60 s of audio, measured in memory.

- CPUs: Intel Core i9-13900H (P-core: CPU 0; E-core: CPU 12; `powersave` governor) and
  AMD Ryzen 9 3950X (Zen 2, CPU 4, `performance` governor), Fedora, one benchmark at a time.
- Build: release, SIMD level picked at run time (AVX2 with FMA on both CPUs).
- Inputs: a 2-channel and a 6-channel DSF from real SACDs.
- Tools: `cargo run --release --example bench -- FILE.dsf 60` (whole file, DSF to WAV) and
  `cargo run --release --example sacdfs_path -- FILE.dsf 60 all` (runs of SACD frames, as a
  SACD file system reads them).
- Other platforms: `.github/workflows/bench.yml`, run by hand, runs both examples on
  GitHub-hosted runners (Linux aarch64, macOS on Apple silicon, Linux x86_64) on generated
  2- and 6-channel test files, in rounds with the crate order alternating, and writes the
  median ratios to the job summary. Shared runners: those numbers are indicative. Locally:
  `cargo build --release --locked -p dsd2pcm --examples`, then
  `.github/scripts/bench-rounds.sh target/bench/logs` and
  `python3 -I .github/scripts/bench-summary.py target/bench/logs local`.

## Frame runs of four frames, one thread (`sacdfs_path`, mode `run 4`)

| Rate | Cutoff | 2 ch Zen 2 | 2 ch P-core | 2 ch E-core | 6 ch Zen 2 | 6 ch P-core | 6 ch E-core |
|---|---|---|---|---|---|---|---|
| 88.2 kHz | Low | 1.06x | 1.07x | 1.18x | 1.10x | 1.07x | 1.20x |
| 88.2 kHz | Standard | 1.05x | 1.09x | 1.20x | 1.11x | 1.08x | 1.23x |
| 176.4 kHz | Low | 1.09x | 1.12x | 1.20x | 1.12x | 1.13x | 1.22x |
| 176.4 kHz | Standard | 1.08x | 1.12x | 1.19x | 1.11x | 1.12x | 1.25x |
| 176.4 kHz | Wide | 1.09x | 1.04x | 1.10x | 1.12x | 1.04x | 1.10x |
| 352.8 kHz | Low | 1.18x | 1.25x | 1.21x | 1.20x | 1.21x | 1.24x |
| 352.8 kHz | Standard | 1.17x | 1.22x | 1.21x | 1.20x | 1.21x | 1.24x |
| 352.8 kHz | Wide | 1.15x | 1.17x | 1.18x | 1.17x | 1.17x | 1.19x |

Ratio of dsd2pcm's speed to scarletbook-pcm 0.7.0's; below 1.00x is slower.

## One frame per call, one thread (`sacdfs_path`, mode `run 1`)

What a caller that converts one frame at a time, with its neighbours, sees.

| Rate | Cutoff | 2 ch Zen 2 | 2 ch P-core | 2 ch E-core | 6 ch Zen 2 | 6 ch P-core | 6 ch E-core |
|---|---|---|---|---|---|---|---|
| 88.2 kHz | Low | 1.05x | 1.10x | 1.09x | 1.09x | 1.10x | 1.13x |
| 88.2 kHz | Standard | 1.05x | 1.10x | 1.11x | 1.11x | 1.12x | 1.15x |
| 176.4 kHz | Low | 1.03x | 1.07x | 1.09x | 1.07x | 1.08x | 1.09x |
| 176.4 kHz | Standard | 1.04x | 1.09x | 1.10x | 1.07x | 1.08x | 1.11x |
| 176.4 kHz | Wide | 1.07x | 1.10x | 1.06x | 1.09x | 1.10x | 1.07x |
| 352.8 kHz | Low | 1.08x | 1.14x | 1.13x | 1.11x | 1.13x | 1.15x |
| 352.8 kHz | Standard | 1.09x | 1.16x | 1.13x | 1.12x | 1.14x | 1.16x |
| 352.8 kHz | Wide | 1.12x | 1.17x | 1.16x | 1.15x | 1.16x | 1.17x |

## Whole file, 2 channels, one thread

| Rate | Cutoff | Zen 2: scarletbook-pcm 0.7.0 | Zen 2: dsd2pcm | P-core: scarletbook-pcm 0.7.0 | P-core: dsd2pcm | E-core: scarletbook-pcm 0.7.0 | E-core: dsd2pcm |
|---|---|---|---|---|---|---|---|
| 88.2 kHz | Low | 292 | 351 | 316 | 360 | 121 | 143 |
| 88.2 kHz | Standard | 340 | 388 | 360 | 398 | 141 | 164 |
| 176.4 kHz | Low | 223 | 237 | 238 | 252 | 85 | 95 |
| 176.4 kHz | Standard | 259 | 267 | 274 | 287 | 101 | 111 |
| 176.4 kHz | Wide | 174 | 184 | 187 | 185 | 66 | 70 |
| 352.8 kHz | Low | 159 | 191 | 176 | 205 | 66 | 77 |
| 352.8 kHz | Standard | 176 | 209 | 197 | 226 | 76 | 88 |
| 352.8 kHz | Wide | 147 | 169 | 161 | 182 | 60 | 68 |

scarletbook-pcm converts on one thread; dsd2pcm uses all cores unless told otherwise.

## aarch64, `neon` level (GitHub-hosted runners, indicative)

The `neon` level (picked on every aarch64 CPU), one thread, against scarletbook-pcm 0.7.0:
median ratio over 5 rounds with the crate order alternating, on generated 60 s 2- and
6-channel test files (not SACD rips; `.github/workflows/bench.yml`). Linux:
`ubuntu-24.04-arm` (Neoverse N2), every round within 0.1 of the median. macOS: `macos-15`
(Apple M1, virtual; shared and noisy, lowest round 1.27x). At the generic level, before
`neon`, the same Linux runner read 0.97x to 1.04x.

| Rate | Cutoff | Linux `run 1` 2 ch / 6 ch | Linux `run 4` 2 ch / 6 ch | Linux whole file 2 ch / 6 ch | macOS `run 1` 2 ch / 6 ch | macOS `run 4` 2 ch / 6 ch | macOS whole file 2 ch / 6 ch |
|---|---|---|---|---|---|---|---|
| 88.2 kHz | Low | 1.83x / 1.82x | 2.06x / 2.03x | 2.08x / 2.03x | 1.60x / 1.46x | 1.59x / 1.71x | 1.61x / 1.63x |
| 88.2 kHz | Standard | 1.79x / 1.77x | 2.00x / 1.98x | 2.00x / 1.97x | 1.50x / 1.50x | 1.62x / 1.61x | 1.76x / 1.68x |
| 176.4 kHz | Low | 2.17x / 2.16x | 2.29x / 2.27x | 2.17x / 2.21x | 1.75x / 1.92x | 1.83x / 1.77x | 1.89x / 1.99x |
| 176.4 kHz | Standard | 2.10x / 2.10x | 2.20x / 2.18x | 2.08x / 2.12x | 1.92x / 1.77x | 1.83x / 1.78x | 1.90x / 2.02x |
| 176.4 kHz | Wide | 2.09x / 2.07x | 2.15x / 2.14x | 2.07x / 2.11x | 1.74x / 1.79x | 1.88x / 1.92x | 1.83x / 1.80x |
| 352.8 kHz | Low | 2.11x / 2.11x | 2.23x / 2.22x | 2.13x / 2.15x | 1.91x / 1.88x | 1.95x / 1.79x | 1.89x / 1.88x |
| 352.8 kHz | Standard | 2.06x / 2.05x | 2.16x / 2.15x | 2.04x / 2.04x | 1.83x / 1.78x | 1.86x / 1.90x | 1.88x / 1.73x |
| 352.8 kHz | Wide | 2.27x / 2.26x | 2.29x / 2.27x | 2.16x / 2.16x | 1.90x / 1.96x | 1.97x / 1.94x | 2.03x / 1.70x |

## 32-bit x86 (i686), one thread

Built for `i686-unknown-linux-gnu` and run on the Intel Core i9-13900H above (P-core: CPU 0;
E-core: CPU 12, a Gracemont core of the Atom family), 2 channels, 30 s of audio. The SIMD
level is forced to `sse2` (`DSD2PCM_SIMD=sse2`), the level that a CPU with SSE2 to SSSE3
and no AVX2 picks, such as the Intel Atom of small NAS units; scarletbook-pcm 0.7.0 has
one path on 32-bit x86. "Before" is the generic level of the kernels before the `sse2`
level existed (what such a CPU ran then).

| Rate | Cutoff | `run 4` P-core before | `run 4` P-core | `run 4` E-core before | `run 4` E-core | Whole file E-core: scarletbook-pcm 0.7.0 | Whole file E-core: dsd2pcm |
|---|---|---|---|---|---|---|---|
| 88.2 kHz | Low | 1.03x | 1.12x | 0.98x | 1.19x | 88.7 | 102.8 |
| 88.2 kHz | Standard | 1.03x | 1.11x | 0.97x | 1.14x | 101.8 | 119.6 |
| 176.4 kHz | Low | 0.90x | 1.17x | 0.92x | 1.19x | 61.3 | 73.4 |
| 176.4 kHz | Standard | 0.93x | 1.10x | 0.91x | 1.15x | 62.3 | 78.4 |
| 176.4 kHz | Wide | 1.02x | 1.14x | 0.97x | 1.19x | 44.8 | 52.7 |
| 352.8 kHz | Low | 0.94x | 1.12x | 1.01x | 1.24x | 48.0 | 60.8 |
| 352.8 kHz | Standard | 0.96x | 1.20x | 0.95x | 1.19x | 55.3 | 69.4 |
| 352.8 kHz | Wide | 0.93x | 1.24x | 0.90x | 1.21x | 45.0 | 52.9 |

Whole-file ratios are 1.12x to 1.27x on both core types. Frame by frame (`run 1`) the
`sse2` level is 1.00x to 1.22x on both core types; one frame at 88.2 kHz is level with
scarletbook-pcm on the P-core (0.96x to 1.00x across runs). With AVX2 and FMA, the level
picked on this CPU, i686 builds run at 1.25x to 1.87x on the P-core and 1.05x to 1.40x on
the E-core.

### Six channels, against the x86-64 build

CPU seconds per second of DSD64 audio, six channels converted frame by frame on one core
of an AMD Ryzen 9 5950X with nothing else running, median of four rounds. "Before" is
0.3.1. The last two columns of each level are the time of the i686 build divided by the
time of the x86-64 build at the same level.

| Filter | Rate | Cutoff | `sse2` before | `sse2` | Ratio before | Ratio | `avx2fma` before | `avx2fma` | Ratio before | Ratio |
|---|---|---|---|---|---|---|---|---|---|---|
| `fast` | 88.2 kHz | Standard | 0.0170 | 0.0154 | 1.49 | 1.35 | 0.0143 | 0.0099 | 1.77 | 1.24 |
| `fast` | 176.4 kHz | Standard | 0.0202 | 0.0186 | 1.34 | 1.23 | 0.0196 | 0.0117 | 1.85 | 1.10 |
| `fast` | 176.4 kHz | Wide | 0.0343 | 0.0321 | 1.47 | 1.38 | 0.0329 | 0.0184 | 2.01 | 1.14 |
| `fast` | 352.8 kHz | Standard | 0.0247 | 0.0232 | 1.35 | 1.27 | 0.0221 | 0.0143 | 1.80 | 1.15 |
| `precise` | 88.2 kHz | Standard | 0.0372 | 0.0347 | 1.31 | 1.23 | 0.0339 | 0.0210 | 1.87 | 1.16 |
| `precise` | 176.4 kHz | Standard | 0.0400 | 0.0374 | 1.28 | 1.20 | 0.0386 | 0.0222 | 1.89 | 1.08 |
| `precise` | 176.4 kHz | Wide | 0.0771 | 0.0723 | 1.30 | 1.22 | 0.0794 | 0.0395 | 2.06 | 1.03 |
| `precise` | 352.8 kHz | Standard | 0.0492 | 0.0464 | 1.28 | 1.21 | 0.0462 | 0.0273 | 1.92 | 1.14 |

The i686 build takes 6 % to 9 % less time at `sse2` and is 1.4 to 2.0 times as fast at
`avx2fma`. Built with `target-cpu=atom` it takes 4 % to 11 % less time at `sse2`; that
build also ran on the Ryzen, so this says nothing about the speed on a real Atom. The
x86-64 build is unchanged within about 1 %, and all builds write the same bytes. What is left of
the difference has two likely causes: 8 vector registers instead of 16, and 64-bit sums
that take two instructions.

The tables above this section and the section on x86-64 below were measured before this
change.

## x86-64 without AVX2, one thread

x86-64 builds (default target CPU, no `RUSTFLAGS`) with the SIMD level forced to `sse2`
(`DSD2PCM_SIMD=sse2`), the level picked on x86-64 CPUs without AVX2 such as the Celeron and
Pentium J and N series. scarletbook-pcm 0.7.0 picks its AVX2 path on these test CPUs, so
for this table it was built with its run-time detection patched to return its generic path,
the one it runs on a CPU without AVX2 and FMA. "Before" is dsd2pcm's generic level, which
such CPUs ran until this level existed. 2 channels, 30 s of audio; Intel Core i9-13900H
P-core (CPU 0) and E-core (CPU 12) and AMD Ryzen 9 3950X (CPU 4).

| Rate | Cutoff | `run 4` P-core before | `run 4` P-core | `run 4` E-core before | `run 4` E-core | `run 4` Zen 2 before | `run 4` Zen 2 |
|---|---|---|---|---|---|---|---|
| 88.2 kHz | Low | 0.88x | 1.16x | 0.98x | 1.21x | 0.89x | 1.22x |
| 88.2 kHz | Standard | 0.91x | 1.16x | 0.95x | 1.20x | 0.89x | 1.23x |
| 176.4 kHz | Low | 0.98x | 1.12x | 1.07x | 1.15x | 1.02x | 1.29x |
| 176.4 kHz | Standard | 1.00x | 1.12x | 1.06x | 1.17x | 1.00x | 1.26x |
| 176.4 kHz | Wide | 0.86x | 1.13x | 0.85x | 1.09x | 0.84x | 1.19x |
| 352.8 kHz | Low | 1.02x | 1.16x | 1.15x | 1.22x | 1.06x | 1.33x |
| 352.8 kHz | Standard | 1.03x | 1.17x | 1.17x | 1.26x | 1.06x | 1.32x |
| 352.8 kHz | Wide | 1.01x | 1.15x | 1.03x | 1.13x | 0.99x | 1.30x |

One frame per call (`run 1`): 1.03x to 1.14x on the P-core, 1.06x to 1.12x on the E-core,
1.09x to 1.27x on Zen 2. Whole file: 1.10x to 1.16x (P-core), 1.10x to 1.20x (E-core),
1.20x to 1.34x (Zen 2).

## aarch64 before `neon` (0.1.1, GitHub-hosted runners, indicative)

From `.github/workflows/bench.yml` on dsd2pcm 0.1.1, with generated 60 s test files (not SACD
rips), one thread, median ratio of dsd2pcm's speed to scarletbook-pcm 0.7.0's over the
rounds (lowest to highest in brackets). Linux: `ubuntu-24.04-arm` (Neoverse N2, 4 rounds, the
round-to-round spread under 0.02). macOS: `macos-15` (Apple M1, virtual, 5 rounds; shared
and noisy, spreads up to about ±0.2).

| Rate | Cutoff | Linux `run 4` 2 ch / 6 ch | Linux whole file 2 ch / 6 ch | macOS `run 4` 2 ch / 6 ch | macOS whole file 2 ch / 6 ch |
|---|---|---|---|---|---|
| 88.2 kHz | Low | 1.02x / 1.02x | 1.02x / 1.02x | 1.11x / 1.08x | 1.06x / 0.96x |
| 88.2 kHz | Standard | 1.02x / 1.02x | 1.01x / 1.02x | 1.12x / 1.05x | 1.05x / 1.02x |
| 176.4 kHz | Low | 1.00x / 1.00x | 0.97x / 0.99x | 1.08x / 0.95x | 1.05x / 1.04x |
| 176.4 kHz | Standard | 1.00x / 1.00x | 0.97x / 0.99x | 0.96x / 1.03x | 1.07x / 1.03x |
| 176.4 kHz | Wide | 1.00x / 1.00x | 0.98x / 0.99x | 1.05x / 0.99x | 0.91x / 1.09x |
| 352.8 kHz | Low | 1.03x / 1.03x | 1.01x / 1.01x | 1.13x / 1.06x | 1.03x / 1.09x |
| 352.8 kHz | Standard | 1.04x / 1.04x | 1.02x / 1.01x | 1.11x / 1.12x | 1.12x / 1.09x |
| 352.8 kHz | Wide | 0.98x / 0.98x | 0.97x / 0.97x | 0.98x / 1.01x | 1.04x / 0.94x |

Before the `neon` level, aarch64 was level with scarletbook-pcm 0.7.0 (0.97x to 1.04x on Linux,
every mode, `run 1` included); see [aarch64, `neon` level](#aarch64-neon-level-github-hosted-runners-indicative)
above for the current figures (1.77x to 2.29x on Linux, 1.46x to 2.03x on macOS). Every run
checked that both crates give the same bytes on both platforms.

## precise against fast, by rate and cutoff

`--filter precise` against `--filter fast` (not against scarletbook-pcm), whole file,
2 channels, one thread, best of three over 20 s of audio
(`cargo run --release --example bench_filters -- FILE.dsf 20`, pinned with `taskset`).
Measured on the build that added `precise` (commit `6d4dfa7`, 0.1.2's kernels). Multiples of real time, and
`precise`'s time over `fast`'s:

| Rate | Cutoff | P-core | E-core | Zen 2 | i686 on the P-core, `sse2` level |
|---|---|---:|---:|---:|---:|
| 88.2 kHz | 30 | 170 (2.14x) | 63 (2.25x) | 163 (2.15x) | 82 (2.12x) |
| 88.2 kHz | 40 | 196 (2.06x) | 75 (2.18x) | 191 (2.05x) | 97 (2.07x) |
| 176.4 kHz | 30 | 149 (1.83x) | 53 (1.86x) | 142 (1.81x) | 71 (1.82x) |
| 176.4 kHz | 40 | 171 (1.82x) | 64 (1.82x) | 166 (1.79x) | 85 (1.77x) |
| 176.4 kHz | wide | 95 (2.06x) | 32 (2.28x) | 93 (2.12x) | 40 (2.16x) |
| 352.8 kHz | 30 | 115 (1.79x) | 42 (1.84x) | 107 (1.75x) | 58 (1.84x) |
| 352.8 kHz | 40 | 128 (1.78x) | 48 (1.82x) | 119 (1.73x) | 67 (1.81x) |
| 352.8 kHz | wide | 116 (1.56x) | 43 (1.61x) | 111 (1.50x) | 55 (1.67x) |

On all cores (120 s of audio, 2 channels) `precise` takes 1.18x to 2.00x `fast`'s time
on the i9-13900H (20 threads) and 1.15x to 1.36x on the Zen 2 (32 threads), converting at
227 to 449 and 365 to 804 times real time. With two channels the threaded `fast` filter is partly
limited by work outside the filter, so these ratios vary more from run to run than the
one-thread ones.

The cost follows the taps per output: the first stage reads a 12-byte window (16 bytes for
`wide`) instead of 8 (12), and every later stage is two filters of about 80 dB each instead
of one of 110 dB ([design](design.md#the-precise-filter-filterprecise)). The output is the
same at every SIMD level, as for `fast`.

## FLAC writer against the `flac` tool

`examples/flac_encode.rs` times the library's FLAC writer (feature `flac-encode`) against the
`flac` command-line tool at the same level, file to file, each on one thread: it converts a DSF
to 24-bit WAV at each rate, encodes that WAV with both at levels 0, 5 and 8, and checks that
both files hold the same audio MD5. It needs `flac` on the PATH:

<!-- docs-run: skip="a benchmark that needs an idle machine and a DSF file of your own; its result is a speed, not a pass or fail" -->
```sh
cargo run --release --features flac-encode --example flac_encode -- FILE.dsf
```

With `BENCH_FLAC=1` in the environment, `.github/scripts/bench-rounds.sh` runs it in every round
and `bench-summary.py` adds a table. For that, build the examples with
`--features flac-encode`. The GitHub workflow does not run it: its Linux image has no `flac`
package.

File sizes for 10 s of the generated test files (`make-test-dsf.py --music 10 2` and
`--music 10 6`), `flac` 1.5.0, in bytes:

| Rate | Level | 2 ch, `flac` | 2 ch, dsd2pcm | 6 ch, `flac` | 6 ch, dsd2pcm |
|---|---|---:|---:|---:|---:|
| 88.2 kHz | 0 | 4018762 | 3758704 | 12109639 | 11057218 |
| 88.2 kHz | 5 | 3493777 | 3493670 | 10354851 | 10354032 |
| 88.2 kHz | 8 | 3395201 | 3395368 | 10094168 | 10095776 |
| 176.4 kHz | 0 | 6839283 | 6628227 | 20646773 | 19453558 |
| 176.4 kHz | 5 | 5244910 | 5223771 | 15828773 | 15778228 |
| 176.4 kHz | 8 | 4859625 | 5030310 | 14434118 | 14886751 |
| 352.8 kHz | 0 | 10476194 | 10283519 | 31930005 | 29840344 |
| 352.8 kHz | 5 | 7811646 | 7817302 | 24194883 | 23334420 |
| 352.8 kHz | 8 | 6019239 | 7255977 | 18839495 | 21784930 |

Generated tones are easier than music. On six recordings, whole files, the sizes against `flac` at the same level were:
equal (within 0.1 %) at level 5 for 88.2 and 176.4 kHz and 5 % larger for 352.8 kHz; at level 8, 4 % larger for
176.4 kHz and 13 % for 352.8 kHz. `flac -8` tries more ways to code each block, and takes two to three times the CPU
time for a whole conversion. dsd2pcm's default is 8: against `flac`'s default, 5, its files were 10 % smaller at
176.4 kHz and within 0.5 % at the other two rates.

Speed has only been measured on a busy machine (AMD Ryzen AI Max+ 395, load average about 50), so read it as rough: at level 0
dsd2pcm ran at 0.8 to 0.95 of the tool's speed, at level 5 at 1.0 to 1.9 times and at level 8 at 2.2 to 10 times.

## Known gaps

- Whole-file conversion of the 2-channel file at 176.4 kHz `wide` on the P-core reads 0.99x.
  The same filter is ahead converting frame runs (1.04x to 1.10x) and on the 6-channel file
  (1.05x), so the gap is likely in the whole-file path around the filter (DSF reading, WAV
  writing), not in the filter.
- aarch64: before `neon` it was level with scarletbook-pcm 0.7.0 (and 2 to 3 % behind at
  352.8 kHz `wide` and whole-file 176.4 kHz). With `neon`, the indicative GitHub-hosted
  runner figures above are 1.77x to 2.29x on Linux and 1.46x to 2.03x on macOS.

## See also

- [Design](design.md#speed): why the kernels are fast
- [PCM quality](pcm-quality.md#the-precise-filter): what `precise` buys for its CPU time
- [Development](development.md): building and testing
- [Changelog](../CHANGELOG.md): the changes behind each release

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
