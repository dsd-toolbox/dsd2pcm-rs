[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Quality

# Quality

What was measured for dsd2pcm, under which conditions, and what is checked before each
release. A check repeats some figures before every release. Every other figure shows its
date, version and measuring tool.

| Figures | Tool | Measured | Repeated before each release |
|---|---|---|---|
| Change against the previous release: SINAD, THD, noise floor, alias rejection, null | [audioproof](https://github.com/dsd-toolbox/audioproof) | for every release candidate | yes |
| Output bytes: SHA-256 at every SIMD level | the tests | on every pull request | yes |
| Absolute figures under [Measured quality](#measured-quality) | the scripts in [tools/quality](../tools/quality/README.md) | 2026-11-23, the code of 0.2.0 | no |
| [Speed](#speed) in multiples of playing speed | the benchmarks of the repository | 2026-11-24, pre-release builds of 0.2.0 | no; a release candidate is compared with the previous release |

## Checked for every release

Each release candidate goes through these checks. A failure stops the release.

- **Quality against the previous release.** The candidate and the previous release convert
  the same test signals in one job, and
  [audioproof](https://github.com/dsd-toolbox/audioproof) measures both. The job compares
  SINAD, THD, the noise floor and the alias rejection of the `precise`, `fast` and `pysacd`
  filters at every output rate, and nulls the outputs of the two builds against each other.
  No figure of the candidate may be more than 0.01 dB worse. The job also checks the levels
  of the candidate against a reference, and checks that it fails when a wrong filter or a
  wrong gain is planted.
- **The same bytes.** The tests convert at every SIMD level (generic, SSE2, AVX2, AVX2 with
  FMA; on ARM also NEON) and compare the output with stored SHA-256 checksums. They also
  compare `fast` with scarletbook-pcm 0.7.0. A change of one sample fails them.
- **FLAC holds the samples of the WAV file.** The tests write the same conversion both ways
  and compare the samples, bit for bit. Two decoders that share no code with the encoder
  judge the FLAC file: the crate `claxon`, and the `flac` tool, which the release builds
  require on every system.
- **Speed against the previous release.** Both builds run on the same machine, in
  alternating order, after the job has waited for the machine's load to drop. A case more
  than 5 % slower fails.
- **Memory.** A one-hour test converts again and again and fails when the memory in use
  grows. The C interface and the core run under Miri, ThreadSanitizer and Valgrind.
- **Hostile input.** Every fuzz target runs for 30 minutes. (A pull request runs each target
  for ten seconds; that run only reports.)

The absolute figures below are not measured again for each release. The comparison above
shows whether a release changed them: the [changelog](../CHANGELOG.md) names every release
that changed the output bytes.

## Measured quality

Measured on 2026-11-23 with dsd2pcm at commit `e5871b4` (the code of 0.2.0) and the scripts in
[tools/quality](../tools/quality/README.md). Input: synthetic DSD64. The test tone is 1 kHz
at 0 dB SACD from a very quiet modulator; the source itself measures a SINAD of 146.9 dB.
Output: 24-bit.

| | `precise` (default) | `fast` |
|---|---|---|
| SINAD at 88.2 / 176.4 / 352.8 kHz, 40 kHz cutoff | 141.8 / 143.6 / 144.9 dB | 122.0 to 122.1 dB |
| SINAD with `wide` at 176.4 / 352.8 kHz | 143.6 / 144.8 dB | 116.1 dB |
| Stopband | 157.8 dB; `wide` 151.3 dB | 109.7 to 111.1 dB |
| Alias rejection: 11 loud tones at 333 to 1078 kHz, the worst | 157.5 dB; `wide` 151.0 dB | 114.5 dB; `wide` 111.2 dB |
| Passband: largest deviation up to 20 kHz | 0.0016 to 0.0022 dB | 0.0037 to 0.0040 dB |
| Ringing above -60 dB, each side of an impulse, 40 kHz cutoff | 0.30 ms | 0.26 ms |

The `precise` figures are limited by the source and by the 24-bit output, not by the filter.

The three cutoffs of `fast`, same date and tools, on a fifth-order test modulator (the source
measures a noise of -122.5 dBFS from 20 Hz to 20 kHz):

| | `--cutoff 30` | `--cutoff 40` (default) | `--cutoff wide` |
|---|---|---|---|
| -3 dB point | 32.0 kHz | 42.7 kHz | 82.7 kHz (at 176.4 kHz), 85.3 kHz (at 352.8 kHz) |
| Noise, 20 Hz to 20 kHz | -121.9 dBFS | -121.9 dBFS | -118.8 dBFS |
| Noise passed above 20 kHz, DSD silence from the modulator (the source: -46.0 dBFS from 20 to 100 kHz) | -88.3 dBFS | -70.2 dBFS | -51.0 dBFS (at 176.4 kHz) |
| Phase | linear, no delay | linear, no delay | linear, no delay |

Also measured then, at every rate and cutoff:

- DSD silence (the idle pattern 0x69) converts to exact digital zero with `precise` and `fast`.
- The polarity is kept. Identical channels give identical samples. The output has no time
  offset against the DSD.
- Nothing clips at 0 dB gain up to +4.5 dB SACD. The standard allows peaks of +3.1 dB SACD.
- The output is rounded to 24 bits, not dithered. The rounding noise is -153 dBFS from
  20 Hz to 20 kHz at 176.4 kHz.

Not measured: the whole filter for DSD128 and DSD256 input.

### The three filters side by side

Same date, tools and fifth-order test signals; the 40 kHz cutoff for `fast`.

| | `pysacd`, 88.2 kHz | `pysacd`, 176.4 kHz | `fast`, 40 kHz |
|---|---:|---:|---:|
| -3 dB point | 43.4 kHz | 71.9 kHz | 42.7 kHz |
| Stopband | 109.8 dB from 48 kHz | 111.2 dB from 88.2 kHz | 110.9 dB from 48 kHz |
| Noise, 20 Hz to 20 kHz | -120.9 dBFS | -120.9 dBFS | -121.9 dBFS |
| Noise above 20 kHz | -69.3 dBFS | -54.1 dBFS | -70.2 dBFS |
| DSD silence | ±1 LSB of dither | ±1 LSB of dither | exact zero |
| Time offset against the DSD | 3.0 µs | 2.7 µs | none |

`fast` gives the same samples as scarletbook-pcm 0.7.0: 272 of 272 test outputs were equal,
and the tests compare the two on every change. No other converter is compared here: none was
measured with the same signals at the same level.

## Speed

Measured on 2026-11-24 with pre-release builds of 0.2.0, on an Intel Core i9-13900H, built
for the x86-64 baseline with AVX2 chosen at run time. Input: generated DSD64 with a
music-like signal, converted in memory; the median of five runs. The figures are multiples
of playing speed for `precise`, on one thread.

| Conversion | 2 channels, P-core | 2 channels, E-core | 6 channels, P-core | 6 channels, E-core |
|---|---:|---:|---:|---:|
| Whole file, 176.4 kHz, 40 kHz cutoff | 162 | 62 | 54 | 21 |
| Frame runs, 88.2 kHz, 40 kHz cutoff | 183 | 71 | 60 | 24 |
| Frame runs, 352.8 kHz, `wide` | 118 | 42 | 38 | 14 |

In a second measurement of the same month (whole files, 2 channels, one thread, every rate and
cutoff, on the build that added `precise`), `fast` took 0.44 to 0.67 times the processor time
of `precise`, about 0.55 times in the middle. 0.3.2 made DSD64 conversion faster on 32-bit x86; the
[changelog](../CHANGELOG.md) has the figures.
<!-- TODO-RELEASE: the 32-bit x86 sentence refers to the 0.3.2 changelog section, which is Unreleased until the release -->

To measure your own machine, convert a file: the tool prints the multiple of playing speed.

### FLAC file size against the `flac` tool

Measured for 0.3.3 on six recordings, whole files, against `flac` 1.5.0 at the same level, both
from the same WAV file. At level 5 the files were of equal size (within 0.1 %) at 88.2 and
176.4 kHz and 5 % larger at 352.8 kHz. At level 8, the default of dsd2pcm, they were 4 % larger
at 176.4 kHz and 13 % larger at 352.8 kHz: `flac -8` tries more ways to code each block and
takes two to three times the processor time for a whole conversion. Against the default of
`flac`, level 5, the files of dsd2pcm at its default were 10 % smaller at 176.4 kHz and within
0.5 % at the other two rates. No check repeats these figures before a release.

## What is tested

| When | What |
|---|---|
| Every pull request | Formatting and lints. The tests at every SIMD level and on 32-bit x86. The C interface under sanitizers. The oldest supported Rust (1.83 for the library, 1.85 for the tool and the C library). The documentation checks, with this repository's README quick start. Licences and advisories of the dependencies. A short Miri run and ten seconds of fuzzing for each target also run; their result is reported and does not block the merge |
| Every night, on GitHub's machines | The tests on Linux x86_64 and aarch64, macOS and Windows. Miri and ThreadSanitizer. Fuzzing (ClusterFuzzLite). CodeQL |
| Every week | A longer fuzzing run |
| Every release candidate | The checks under [Checked for every release](#checked-for-every-release). The tests also run on an ARM board; a failure there is reported and does not stop the release |
| Every release | Each release file is built on its own system and the tests run there: Linux x86_64, aarch64 and 32-bit x86 with glibc, x86_64 and aarch64 with musl, macOS on Apple silicon and Intel, Windows (Server 2025) with MSVC and with MinGW-w64. The macOS files are checked for signature and notarisation on a fresh machine |

Not tested by any job: Windows 10 and Windows 11 desktop systems, macOS versions older than
those of the build machines, and real recordings (the test signals are synthetic; tests on real files are run by hand).

## How it works

These facts explain why the output can be trusted and why it is the same everywhere.

- **One bit in, integers through.** DSD is one bit for each sample. The `precise` and `fast`
  filters are FIR filters with integer coefficients, and the sums use integers only. Integer
  sums give the same result in any order. So the SIMD code, the plain code and any number of
  threads give the same bytes.
- **The `pysacd` filter** computes in 64-bit floating point, in a fixed order and without
  fused multiply-add. So it also gives the same bytes on every processor. Its dither is
  seeded from the position of the frame, not from a clock.
- **Linear phase.** The filters are symmetric. They delay all frequencies equally, and the
  converter removes that delay: the PCM is aligned with the DSD.
- **Why `precise` is the default.** A decimating filter folds what remains above the new
  Nyquist frequency back into the audio band. DSD64 holds strong noise there. `precise` has
  at least 150 dB of stopband wherever content would fold into the passband, so the fold
  stays below what 24 bits can hold. `fast` has about 110 dB, which limits its SINAD to
  about 122 dB with a very quiet source.
- **Level.** 0 dB SACD becomes -6 dBFS. That leaves room for the +3.1 dB SACD peaks that the
  standard allows.
- **Rounding, no dither.** The 24-bit rounding noise is far below the noise of any DSD64
  source, so dither would add noise without a benefit. DSD silence stays exact zero.
- **No partial files.** The output is written to a temporary file and renamed when complete.
- **Untrusted input.** Every reader checks sizes and counts before it allocates or reads.
  A damaged file is refused unless you ask for salvage mode, and then every gap is reported.

## Measure it yourself

The release comparison uses the suite file [suites/dsd2pcm.toml](../suites/dsd2pcm.toml) with
audioproof. [Contributing](../CONTRIBUTING.md#measure-the-quality) has the commands.

## See also

- [User guide](user-guide.md): choosing the rate and the filter
- [Options](options.md)
- [Library](library.md)
- [Provenance](../PROVENANCE.md): where the filters come from

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
