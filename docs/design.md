[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Design

# Design

The design decisions behind dsd2pcm's DSD-to-PCM conversion. For each one: what was chosen,
the alternatives, and why. The measured filter responses, noise and distortion are in
[pcm-quality.md](pcm-quality.md); speed is in [performance.md](performance.md).

## The contract: deterministic output, the deepest-stopband filter by default

**Chosen.**

- Output is deterministic within a release: the same version, input and settings give the
  same bytes on every CPU, at every SIMD level, in every build profile, and however the
  input is split into calls. Golden hashes at every level pin it.
- Between releases output may change when measured quality improves. Every such change is
  listed in the [changelog](../CHANGELOG.md) with its measured effect
  ([`docs/quality/<version>.md`](quality/README.md)).
- Releases up to 0.1.2 keep their behaviour as released.
- The default filter is the one with the deepest measured stopband: `precise` from 0.2.0
  (150 dB or more where content folds into the passband, against about 110 dB; SINAD 142
  to 145 dB against 122 dB with a very quiet DSD64 source). With `fast`, every
  output sample equals scarletbook-pcm 0.7.0's for the same rate, cutoff and gain; the
  tests compare the two crates directly (scarletbook-pcm is a dev-dependency).

**Why.** A file converted twice, on two machines, or once whole and once frame by frame,
gives the same bytes, so copies, caches and library scanners can trust a hash within a
release. Fixing the bytes across releases as well would have fixed the quality: the 0.1.x
default's stopband of about 110 dB sets an audio-band floor near -128 dBFS with quiet
sources, which `precise` removes ([PCM quality](pcm-quality.md#the-precise-filter)). A
release that changes the bytes says so in its changelog with the measured effect, so a
consumer that keys a cache on the output can invalidate it by version. `fast` keeps
scarletbook-pcm's published, measured filters, for lower CPU time and for consumers that
need its bytes; such a consumer can switch between the two crates with a mechanical diff.

**Alternatives.** Output bytes fixed until a major version, the rule up to 0.1.2: it held
the default at the 110 dB stopband. A converter of a different design with nothing to
compare it to: `precise` keeps scarletbook-pcm's structure, exact arithmetic, cutoffs and
centring and changes only the taps and the stage plan, so it is measured against `fast`
directly. pysacd's filter as the default: dithered, so DSD silence no longer converts to
exact zero, and 88.2 and 176.4 kHz only; it is offered as an opt-in preset instead
([below](#the-pysacd-preset)).

## The filter chain

**Chosen.** Multistage decimation with linear-phase (symmetric, odd-length) FIR stages. The
integer taps (`decimator/tables.rs`) are copied unchanged from scarletbook-pcm 0.7.0, which
designed them by the Parks-McClellan method (Remez exchange) in its `design.rs`, for 110 dB
of stopband attenuation against a 105 dB requirement. The margin covers coefficient
rounding.

| Stage | Rate | Taps | Role |
|---|---|---|---|
| S1 | 2822.4 to 352.8 kHz (÷ 8) | 63 (95 for `wide`) | First decimation, evaluated by table lookup on the input bytes |
| Halfband | 352.8 to 176.4 kHz (÷ 2) | 31 | Second decimation (`30`, `40`) |
| Sharp filter | 176.4 kHz | 121 (`40`), 161 (`30`) | The band edge; decimates by 2 more for 88.2 kHz |
| Halfband | 176.4 to 352.8 kHz (× 2) | 31 | Interpolation for 352.8 kHz output (`30`, `40`) |
| Wide filter | 352.8 kHz | 233 (÷ 2 to 176.4 kHz) or 121 (352.8 kHz) | The 80 kHz band edge |

The 121-tap 40 kHz filter at 176.4 kHz is, at 352.8 kHz, an 80/96 kHz filter, so the
wide filter at 352.8 kHz reuses its taps.

**Why multistage.** One filter from 2.8224 MHz straight to 176.4 kHz with a 40 to 48 kHz
transition would need thousands of taps. Each stage of the chain only has to keep its own
output band free of aliases, so the first stage, which runs at the highest rate, is short
(Crochiere & Rabiner). Halfband stages have every other tap exactly zero and a centre tap of
exactly 1/2 (Vaidyanathan & Nguyen), which halves their work.

**Why tables for S1.** The input is 1-bit, so the sum of the taps over one byte's 8 samples
takes only 256 values. S1 adds precomputed partial sums, one table lookup per input byte,
instead of multiplying (Peled & Liu; the technique of Sebastian Gesemann's dsd2pcm). This
crate cuts the window into wider chunks or byte pairs where that is faster
([speed](#speed)); the integer sums are the same.

**Why linear phase and no delay.** Symmetric taps give exactly linear phase: no phase
distortion, and an impulse response symmetric about its sample. Output sample `n` is
centred on DSD sample `d × n` (`d` = 32, 16 or 8), so the PCM lines up with the DSD it came
from, with no delay to compensate. The cost is the pre-ringing of any linear-phase brick-wall
filter.

**Why exact silence.** S1's integer taps contain the factor `(1 + z^-1)^2 (1 + z^-4)`. That
factor cancels both SACD idle patterns (0x69 and 0x55) exactly, at any bit phase, so DSD
silence converts to samples of exactly 0. The input is taken to continue with 0x69 before
its start and after its end. A track that starts at the edge of an area therefore starts
from digital zero, and a silent channel is all zeros. *Alternatives:* zero bytes, which are
-100 % modulation, a full-scale negative step; or repeating the first or last frame, which
would invent audio.

## Rates and cutoffs

**Rates.** 44.1, 88.2, 176.4 and 352.8 kHz: DSD64 divided by 64, 32, 16 and 8. Integer ratios keep
every stage a plain decimator or interpolator, and every output sample is centred on a DSD
sample. *Not offered:* the 48 kHz family. Input of that family is refused, and there is no
48, 96 or 192 kHz output: from 44.1 kHz-family input it would need fractional resampling
and so a different filter structure. 176.4 kHz is the default, as in
scarletbook-pcm: it is the lowest rate that holds every cutoff, `wide` included.

**Cutoffs.**

| Cutoff | Passband | Stopband from | Rates |
|---|---|---|---|
| `40` (default) | 40 kHz | 48 kHz | 88.2 kHz and above |
| `30` | 30 kHz | 36 kHz | 88.2 kHz and above |
| `wide` | 80 kHz | 88.2 kHz (176.4 kHz), 96 kHz (352.8 kHz) | 176.4 and 352.8 kHz |
| none (the default is accepted) | 20 kHz | 24.1 kHz | 44.1 kHz |

- **40 kHz** passes the whole audio band with a wide margin and is attenuated by 48 kHz.
  Above that, DSD's shaped noise rises steeply.
- **30 kHz** removes more of that noise, for playback chains that do not want ultrasonic
  content.
- **Wide** follows the Philips blind tests, which report 80 to 100 kHz filters as not
  detected by their listeners and a 50 kHz one as detected; that is the source's listening
  result, not tested here (the decision recorded in sacdfs's
  [PCM quality](https://github.com/dsd-toolbox/sacdfs/blob/main/docs/pcm-quality.md#the-filters)
  page).
- **Why wide needs 176.4 kHz or more.** At 88.2 kHz the band ends at 44.1 kHz, below the
  80 kHz passband. At 176.4 kHz the stopband starts at the Nyquist frequency, 88.2 kHz, so
  nothing folds back below it. The 80 to 88.2 kHz transition must be made at 352.8 kHz. A
  filter at 176.4 kHz, or one in `z^2` at 352.8 kHz, has a response symmetric about
  88.2 kHz and cannot make it.

The CLI and the C interface refuse `wide` at 88.2 kHz rather than substituting another
filter.

**44.1 kHz** exists for players that take no more than 48 kHz. The band ends at 22.05 kHz, so no
cutoff above applies: the rate has one response, chosen by leaving the cutoff at its default, and
the precise filter only (`fast` keeps scarletbook-pcm's rates and bytes). The stopband starts at
24.1 kHz, the first frequency that folds onto 0 to 20 kHz; 22.05 to 24.1 kHz folds onto 20 to
22.05 kHz, above the audio band. A stopband from 22.05 kHz would need twice the taps and ring
twice as long to protect only that band.

## Starting inside a track

A program that streams must start anywhere. `PcmOptions::start` gives the first output sample
(per channel); `convert::output_samples` gives the exact length before the first one. Every
output is a function of a fixed window of input, so a conversion from any sample gives the bits of
the whole one (`tests/rate_44k1.rs` compares them for every input and output rate, both containers,
odd and even starts, one thread and three). The DSF and DFF readers seek to the window's first
byte (`DsdRead::skip_bytes`; a reader without it is read through, unconverted). Passes start at an
even output, so an odd start computes one more and drops it. The pysacd filter refuses a start: its
dither runs from the beginning. The frames interface does the same per Super Audio CD frame, with
the neighbour frames as context.

## DSD128 and DSD256 input

The precise filter converts DSD128 and DSD256 input at every cutoff (standard, 30 kHz and wide,
the wide one at 176.4 and 352.8 kHz only) and at the same output rates (the decimation from the input rate is 2 and 4 times DSD64's).
Only the first stage S1 differs: it decimates the bit stream to 352.8 kHz by table lookup as
for DSD64, every second (DSD128) or fourth (DSD256) byte, with a longer window; the stages
after it, and so the output rates, cutoffs and the exact-integer arithmetic, are those of
the DSD64 plans. Each output is still centred on a DSD sample, with no delay, and DSD idle
converts to exact zeros (the factor `(1 + z^-1)^2 (1 + z^-4)` is in these S1 too).

| Input | S1 | Taps (window) | Worst stopband of S1 | Passband ripple of S1 |
|---|---|---|---|---|
| DSD64 | `S1` | 95 (12 bytes) | 157.8 dB | 1.1e-6 |
| DSD128 | `S1_X2` | 159 (20 bytes) | 161.0 dB | 2.5e-5 |
| DSD256 | `S1_X4` | 287 (36 bytes) | 155.1 dB | 9.5e-5 |

(The figures are `design_precise.py --report`'s: the worst of S1's stopbands where the input
folds into the band the later stages keep, k times 352.8 kHz plus or minus 48 kHz, and its
largest deviation from unit gain up to 40 kHz.)

- **Tap scale.** The DSD128 and DSD256 first stages are scaled by 2^30, one bit finer than
  DSD64's: with the longer windows, rounding the taps to 2^29 left 128 to 146 dB of stopband
  at every length tried, and 2^30 is the finest scale at which the sum of the absolute taps
  (2^30.4 and 2^30.3) still fits S1's 32-bit table sums. The proof in `exact.rs` runs for
  these plans as for the others: every product and partial sum after S1 stays below 2^53
  (a test proves it for each of these plans), so the output does not depend on the order
  of summation.
- **The taps** come from `design_precise.py` like the others (multiband Remez design, rounding
  to integers, the greedy integer search of the DSD64 tables), followed for these tables by a
  randomised search (simulated annealing on the largest stopband error, a fixed seed, under the
  same passband limit), which gained 3 to 9 dB over the greedy search alone at these lengths.
  The generator regenerates and checks the tables in CI.
- **Kernels.** DSD128 and DSD256 input runs the ordered kernels only (no lanes, paired tables
  or carry) so far, and S1's generic window path for the 20- and 36-byte windows; speed has
  not been measured.
- **The wide cutoff** has its own S1 tables for each input rate (`S1_X2_WIDE`, `S1_X4_WIDE`,
  also scaled by 2^30). At 176.4 kHz the plan is DSD64's. At 352.8 kHz the first F40 stage,
  run on S1's finer grid, would have a partial sum bound of 2^53.49, past the exactness limit
  of 2^53, so a one-tap stage first rounds S1's output (half to even) to the 2^26 grid, as
  every stage's output is, and the two F40 stages run on that grid. The exactness test
  proves the bound for each of these plans.
- **Not offered:** the fast and pysacd filters (their design is DSD64's), and DSD512 and DSD1024 (the readers accept them, the converter refuses them). The composite
  responses at these input rates are under [PCM quality](pcm-quality.md#dsd128-and-dsd256-input-from-the-taps);
  a 1260 Hz tone at 0.4 of full modulation
  comes out within 0.3 % of its level at every output rate and cutoff, as for DSD64 (a test).

## Arithmetic, rounding and dither

**Chosen.** Integer arithmetic carried in `f64`. Samples between stages are integers on a
grid where full scale (100 % modulation) is 2^26, 8 times finer than 24 bits.
Coefficients are integers scaled by 2^26 (S1) or 2^24 (later stages). Every product and
partial sum is an integer below 2^53, so `f64` holds it exactly, and summation order cannot
change a result. Each stage rounds half to even back onto the grid. The last step rounds to
24 bits, also half to even.

**Why.** Exact integer sums make the output independent of vector width, summation order
and CPU, which the contract needs. Floating-point filters give different last bits on
different SIMD paths unless every operation is pinned. Half-to-even rounding is unbiased:
it adds no DC offset. The 2^26 grid keeps the rounding between stages three bits below the
final 24-bit step.

**No libm at run time.** The taps are committed integers. scarletbook-pcm's design code,
which uses `cos` and `exp`, never runs in the converter, so a platform's libm cannot change
a sample. The gain factor `db_to_linear` uses only additions, multiplications and
divisions in a fixed order (ported unchanged): exactly 1 at 0 dB, identical everywhere. Every
other floating-point operation at conversion time is one that IEEE 754 and Rust specify
exactly: additions, multiplications, the fused multiply-add of the AVX2 + FMA level,
conversions between `f64`, `f32` and integers, `clamp` and `round_ties_even`. No
transcendental function (`powf`, `powi`, `exp`, `log2`, ...) runs on the output path, so
musl, glibc, macOS and Windows builds give the same bytes.

**No dither in `precise` and `fast`.** The 24-bit rounding error is far below the noise
floor of DSD itself, so dither would only add noise. It would also need a seeded random
generator in every frame, DSD silence would no longer convert to exact zero, and `fast`'s
output would no longer equal scarletbook-pcm's. The pysacd preset keeps pysacd's TPDF
dither, because that preset is pysacd's filter and quantiser
([below](#the-pysacd-preset)).

## The exactness proof and FMA

**Chosen.** `decimator/exact.rs` proves, from the tables and the stage plan, that every
operand, product and partial sum of every stage is an integer below 2^53. The bound is
`sum |h| × x`, with `x` the stage's input bound (the bounds of scarletbook-pcm's
`f64_sums_are_exact`, turned into a check that runs on every plan). Where the proof holds,
a fused multiply-add (one rounding) and a multiply then add (two roundings) give the same
integer, so those stages may use FMA. The test `sums_are_exact` fails if a table or plan
change breaks the proof, and such a stage runs unfused.

**Why.** FMA is faster where the CPU has it. Allowing it only where it provably cannot change a
bit keeps the contract. The generic kernels never use `mul_add`.

## Gain, headroom and clipping

**Chosen.** Gain from -120 to +24 dB, 0 dB by default, applied before the 24-bit rounding.
At 0 dB, 100 % DSD modulation is full scale. SACD's reference level is 50 % modulation
(about -6 dBFS), so real programme material has about 6 dB of headroom at unity gain. A
sample that exceeds the 24-bit range is clamped and counted. The counts are reported per
channel, and in the frame-run API per frame. A frame's count is the same whether it is
converted alone or in a run.

**Why.** The 0 dB mapping is scarletbook-pcm's, so the samples stay identical. Clamping
with a count, rather than scaling down automatically, keeps the output a fixed function of
the input and tells the caller exactly where to lower the gain. 100 % positive modulation
is one step above the largest 24-bit code, so a sustained all-ones input reports clips.
Discs within the Scarlet Book's peak level stay below full scale; a few are mastered above it
and clip ([levels](pcm-quality.md#levels-and-headroom)), so the tool warns and names a lower
gain. *Alternative:* a fixed -6 dB pad, as some converters have, which would lower every disc
by 6 dB, and give up the identity with scarletbook-pcm, for the few that need it.

## Output formats

**Chosen.** The converter produces 24-bit integers by default, and floating-point samples on
request. The frame-run API writes the integers as
3-byte little-endian samples (`PcmOut::S24le`), ready for a WAV or FLAC writer, or as
sign-extended `i32` (`PcmOut::I32`), and the floats as `PcmOut::F32` and `PcmOut::F64`. Whole-file conversion writes 24-bit WAV
(`WAVE_FORMAT_EXTENSIBLE`, as Microsoft's rules ask above 16 bits). The library's WAV writer also takes 16- and
32-bit integers and 32- and 64-bit floats, for callers that write other PCM.

**Why.** 24 bits holds the converter's precision. Writing S24le straight into the caller's
buffer saves a copy and a packing pass per run.

**Floating point.** The last stage's samples lie on the 2^26 grid, finer than 24 bits. The float
output is those samples times the gain, scaled to full scale 1.0 in `f64`, and for `f32` rounded
once more: no 24-bit step, no dither, no clamping. So it is as deterministic as the 24-bit output, and the
24-bit samples are the `f64` ones rounded (a test checks it for every rate). It shows what 24 bits
hide with a very quiet source ([figures](pcm-quality.md#24-bits-against-32-bit-float)); it is
not the default, because on recordings the 24-bit rounding is far below the noise. The pysacd
preset's float output is its filter without its dithered quantiser.

## SIMD levels and dispatch

**Chosen.** One set of safe kernels, compiled per level with `#[target_feature]` and picked
at run time (`decimator/dispatch.rs`, the crate's only `unsafe`):

| Level | Where | FMA |
|---|---|---|
| `avx2fma` | x86 and x86-64 with AVX2 and FMA | in proven stages |
| `neon` | aarch64 | in proven stages |
| `avx2` | x86 and x86-64 with AVX2, no FMA | no |
| `sse2` | x86-64 and 32-bit x86 without AVX2 | no |
| `generic` | every target | no |

The `neon` level (aarch64, lanes with proven-exact FMA) is described below. `DSD2PCM_SIMD` caps the level, for tests and
benchmarks.

**Why run-time dispatch.** One binary runs at full speed on a NAS Celeron and on a desktop
CPU. Release builds target the baseline (x86-64, i686, aarch64) and still use AVX2 and FMA
where the CPU has them. *Alternative:* builds per CPU (`-C target-cpu`), which would multiply
the release archives and break on the wrong CPU. Every level gives the same bytes, because
the arithmetic is exact, so the choice affects only speed. There is no SSSE3 or SSE4.2
level: both measured within noise of SSE2.

## Frame runs, threading and sharing

**Chosen.** `frames::Converter::convert` converts a run of SACD frames with the frame before
and after it as context (`None` at an area's edge: idle). Its types and semantics are
scarletbook-pcm 0.7.0's. Any run with its neighbours gives the bytes of that run in a
whole-area conversion. Only the neighbour bytes nearest the run matter (`context_bytes`,
66 to 195 bytes per channel, depending on rate and cutoff).

- **Why stateless runs.** A reader that seeks, such as a file system serving PCM from a disc
  image, converts any frame from three frames. A converter that carried filter state from
  frame to frame would need every earlier frame converted first.
- **The frame carry.** Each channel keeps the S1 values of its last ordered pass. The next
  call reuses those whose window bytes are the same, compared byte for byte, never assumed.
  It is a cache, not state: a run that jumps, repeats or has another neighbour gets fresh
  values and the same bytes. It saves about 5 % per frame at 88.2 kHz when a reader asks for
  consecutive frames one at a time.
- **Threading.** A converter works on the calling thread, one per thread. Callers bring
  their own threads or pools; a converter is not tied to a thread and can be handed from
  one pooled task to the next, because the carry is checked, not trusted. Whole-file
  conversion (`convert_file`) cuts each block into per-channel pieces of about 64 KiB of
  input and runs them on all cores (`--single-thread` turns that off). The output does not
  depend on how the work was split.
- **Out of threads.** The calling thread is one of the workers, and the others take pieces
  as they become free. If the system refuses a worker thread (its thread or memory limit),
  the conversion goes on with the threads it has, down to the calling thread alone, rather
  than failing: the output is the same, so a refused thread costs only speed, and an error
  would make a busy server fail conversions that one thread can do. Nothing is reported;
  `Error` gains no variant. (In 0.1.2 and earlier the standard library's `spawn` panicked
  there, and the C interface returned `DSD2PCM_E_INTERNAL`.) The tests inject a thread
  builder that refuses workers (`convert::tests`).
- **Shared tables.** The S1 lookup tables and the paired tables are built once per process
  (`OnceLock`) and shared, read-only, by every converter and thread; a plan builds the
  tables it reads when it is made. A converter only owns its buffers.
- **Blocks.** Runs are converted in blocks of 6 frames, so buffers are bounded by the block
  size, not the run length. A block's buffers depend on its length alone, not on where it
  lies or what is around it, so `Converter::new` sizes them for a whole block and every
  pass of its plan, ordered or in lanes (`Plan::size`); the passes trade buffers with each
  other and with the carry, so each set that trades gets the longest length of any of
  them. A call that succeeds allocates nothing, the first one included
  (`tests/frames_alloc.rs`: every rate, cutoff, filter, channel count and SIMD level, runs
  of any length, edge, layout and order). Until 0.2.0 the buffers grew on demand, and a
  later call could still grow one: a run longer than any before, a short run after a long
  one, or the edge of an area.

## The pysacd preset

**Chosen.** `Filter::Pysacd` (`--filter pysacd`) is pysacd's filter as an opt-in preset:
three Kaiser-windowed FIR stages and a TPDF-dithered quantiser (`csrc/dsp.c`, relicensed
MIT OR Apache-2.0 by its author), with pysacd's taps, response, dither and seeding. Since
0.2.0 it computes in `f64`, where pysacd computes in `f32`. Its bytes equal a C reference,
pysacd's `dsp.c` changed to `double` (`tests/pysacd-ref/`), on every CPU and SIMD level. It
covers 88.2 and 176.4 kHz only, with a fixed response.

- **`f64` signal path.** The stage 1 byte tables stay in `f64`, as pysacd's
  `dsd2pcm_init` computes them before it rounds them to `f32`. The signals between stages
  are `f64`. Each stage 2 and 3 output is `((0 + h0 x0) + h1 x1) + ...` in `f64`, with
  pysacd's `f32` taps widened exactly, every product rounded before it is added. The
  quantiser is `round_ties_even(y × 8388607·db_to_linear(gain) + dither)` in `f64`, with
  the same `db_to_linear` series as the default filter, not libm. The kernels compute 32
  outputs at a time, one per vector lane, and never reassociate a sum or fuse a
  multiply-add, so every level gives the same bits.
- **Why `f64`.** In `f32`, strictly in tap order (dsd2pcm 0.1.x, and pysacd's reference
  build), the rounding error grows with the signal, about 133 dB below it. With dsd-measure
  0.1.1, 1 kHz at 0 dB SACD, the `f64` path measures 127.97 dB SINAD at 88.2 kHz and
  128.13 dB at 176.4 kHz: +0.72 and +0.25 dB over the `f32` path (127.25 and 127.88 dB), and
  above pysacd's 0.5.x wheels (127.81 and 128.07 dB). The wheels gain part of that through
  `-ffast-math`, whose vectorised partial sums shorten each sum, but their bytes differ by
  CPU. More precision than `f64` gains nothing: the noise floor (-130.7 dBFS at 88.2 kHz)
  comes from the 110 dB Kaiser stopbands letting DSD64's noise fold into the audio band, and
  an all-`f64` filter with `f64` taps measures the same. The precise filter, a different
  response, measures 141.9 and 143.8 dB.
- **Cost.** A whole conversion on one core takes 1.2 to 1.3 times as long as on the `f32`
  path at the AVX2 level, and 1.5 to 1.8 times at the generic level
  ([numbers](pcm-quality.md#comparisons)): an `f64` vector holds half as many lanes.
- **Why not pysacd's wheels.** pysacd's wheels use `-ffast-math`, FMA contraction and
  per-CPU clones, so their output varies by CPU, up to 7 LSB apart on its test vectors.
  pysacd also seeds its dither per batch of frames, so its bytes depend on how the input was
  batched. Neither is a target that can be reproduced. This preset's bytes differ from
  every pysacd build, including 0.1.x of this crate, which matched pysacd's `f32` reference
  build.
- **Dither seeded per frame.** The generator is seeded at the start of each frame of 4704
  bytes per channel from the frame's index in the area (`0x9E3779B9 ^ (index × 2654435761)`,
  32-bit wrapping). The bytes are then independent of how the area is split: files, threads
  and frame runs agree.
- **Stream.** Each area is one stream of the C filter started at its first byte. The first
  outputs (52 at 88.2 kHz, 26 at 176.4 kHz) are dropped to remove the delay, and the length
  equals the other filters'. The filter's group delay is not a whole number of output
  samples, so a fraction remains: +0.27 samples at 88.2 kHz and -0.47 at 176.4 kHz.
- **Tests.** SHA-256 of the C reference's output (`tests/pysacd-ref/`), for silence, all-ones,
  synthetic and random input, 2 and 6 channels, both rates, three gains and large frame
  indices, at every SIMD level, through files, whole runs and split runs; the outputs
  before quantising are checked too. `gen.sh` builds the reference with
  `-O2 -ffp-contract=off`, since a fused multiply-add changes the bits.

## The precise filter (`Filter::Precise`)

The default filter from 0.2.0, on the same decimator, kernels and exactness proof as
`fast`: integer taps, exact integer sums in `f64`, half-to-even rounding at each stage end,
the same quantiser, the same centring (no delay) and linear phase. Only the tables
(`decimator/tables_precise.rs`) and the stage plan differ. Its aim is a stopband of 150 dB
wherever ultrasonic content folds into the passband; `fast`'s is about 110 dB, which
with a very quiet source sets an audio-band floor near -128 dBFS
([PCM quality](pcm-quality.md#the-precise-filter)).

The taps come from `tools/filters/design_precise.py` (NumPy, hash-pinned in
`tools/filters/requirements.txt`), which writes the tables deterministically and checks the
committed ones (`--check`, run in CI on x86-64; `--report` prints every stage's response
and the largest partial sum of every plan).

- **Why cascades.** The exactness proof needs every partial sum below 2^53. With samples on
  the 2^26 grid, a stage's taps can carry about 52 - 26 - log2(sum of the gains) bits, about
  22 to 24. One 150 dB sharp filter needs about 28-bit taps (in the design trials, rounding
  its taps to 24 to 27 bits left 120 to 144 dB), so it cannot be exact. Two filters of about 80 dB in a
  row, each with 21 or 22-bit taps, give the sum of their stopbands in dB: 160 dB and more,
  with the same exact arithmetic.
- **S1** is the one stage that cannot be split: it decimates the bit stream, so it must
  remove everything that folds into the passband by itself. Its sums are taken from tables
  in 32-bit integers, which leaves room for 2^29-scaled taps (sum of absolute taps below
  2^31). It is a multiband design: 150 dB and more only in the bands that fold onto what the
  later stages keep (k x 352.8 kHz +- 48 kHz for the 30 and 40 kHz filters, +- 96 kHz for
  `wide`), don't-care between them, where the later stages' own stopbands remove what S1
  passes. 95 taps (a 12-byte window) for 30 and 40 kHz, 127 taps (16 bytes) for `wide`;
  the kernels gained the 16-byte window as a constant size. Like `fast`'s S1 it has the
  factor `(1 + z^-1)^2 (1 + z^-4)`, so the idle pattern converts to exact zero.
- **P**, a short low-pass at 352.8 kHz (25 taps), takes S1's 2^29 grid back to 2^26 and adds
  its stopband in front of the half-band (128.4 to 176.4 kHz, which folds onto 0 to 48 kHz).
  At 352.8 kHz output it runs again after the interpolation, against its images.
- **Plans** (each stage rounds to the 2^26 grid):

| Cutoff | Rate | Stages after S1 |
|---|---|---|
| none | 44.1 kHz | P, half-band /2, P, half-band /2, F20, F20 /2 |
| 30, 40 | 88.2 kHz | P, half-band /2, F, F /2 |
| 30, 40 | 176.4 kHz | P, half-band /2, F, F |
| 30, 40 | 352.8 kHz | P, half-band /2, F, F, half-band x2, P |
| wide | 176.4 kHz | F80, F80 /2 |
| wide | 352.8 kHz | F40, F40 (at 352.8 kHz: 80 kHz passband, stop from 96 kHz) |

  F is F40 (111 taps) or F30 (149 taps) at 176.4 kHz; F80 has 217 taps; F20 has 121 taps at
  88.2 kHz. At 44.1 kHz P and the half-band run a second time at 176.4 kHz, where their passbands
  end at 20 and 24 kHz and their stopbands start at 64.2 kHz: enough, as 68.2 to 88.2 kHz folds onto
  0 to 20 kHz. A stage after an
  interpolation by 2 has an even half length, so that its inputs start at an even index.
- **Taps.** Each stage is designed by the Remez exchange (a NumPy port of scarletbook-pcm
  0.7.0's `design.rs`, see PROVENANCE.md), rounded to integers summing exactly to 2^q, then
  improved by a greedy integer search that moves one tap pair at a time while the largest
  stopband error falls and the passband stays within its ripple. Every stage's passband
  ripple is at most 1e-4 (linear). The composite's largest deviation from its DC gain to
  20 kHz is ±0.0019 dB (±0.0022 dB at 352.8 kHz, ±0.0016 dB `wide`); `fast`'s is
  ±0.0037 to ±0.0040 dB.
- **Proof and tests.** `exact.rs` proves every plan as for `fast`, so FMA and the lanes
  stay exact. The proof's bound is a worst case: every input at its own bound with signs
  matched to the taps. Its largest partial sums are 2^52.95 (352.8 kHz with the 30 kHz
  filter, the final P), 2^52.59 (the same at 40 kHz) and 2^52.49 (`wide` at 352.8 kHz, the
  first F40), under the 2^53 limit by 0.05 to 0.5 bit; a table change that crosses it fails
  `sums_are_exact`. The sums a bit stream can actually reach (from the composite taps,
  the roundings between stages left out) are up to 2^52.09 in the first stage after S1,
  which sees S1's sums unrounded (`wide` at 352.8 kHz; P 2^51.56, `wide` F80 2^51.26), and
  at most about 2^50.1 in every later stage;
  `plans_match_reference` checks every plan of both filters, at every SIMD level, against a
  direct computation of its definition in 128-bit integers; `precise_plans_match_the_design`
  writes the precise plans out as in the table above (taps by table, scale, order), checks
  the plans against them and runs the literal plans through that computation against the
  ordered and the lanes paths; `lanes_match_ordered` and the
  S1 table tests cover the new tables; golden hashes pin the output at every level.
- **Cost.** More taps per output than `fast`: 1.3 to 1.9 times
  scarletbook-pcm 0.7.0's time on an Intel Core i9-13900H; see [performance](performance.md) and
  [PCM quality](pcm-quality.md#the-precise-filter) for the measured CPU time.

## Release profiles of consumers

**Finding.** The kernels rely on inlining and on the compiler seeing whole loops. Up to
0.1.2, a consumer's release profile with 16 codegen units, no LTO and overflow checks on
measured 25 % slower than dsd2pcm's own profile (`codegen-units = 1`, thin LTO). The bytes
do not change.

**Chosen.** From 0.2.0 the inner loops keep their speed in such a profile (see
[speed](#speed)): `.github/scripts/profile-ab.sh` times both profiles in CI and fails a pull
request when the consumer profile is more than 5 % slower. A consumer that stays on 0.1.2
can build this crate with its own settings:

```toml
[profile.release.package.dsd2pcm]
codegen-units = 1
overflow-checks = false
```

(Cargo does not allow `lto` per package; it applies to the whole build.)

## Data flow

Readers deliver DSD as one byte vector per channel, earliest sample in bit 7, 1 = +1
(DSDIFF order; the DSF reader and writer reverse the bits of each byte). PCM readers deliver
`f64` per channel with full scale at +-1.0.

## FLAC input (`flac.rs`, feature `flac`)

`FlacReader` parses the container itself: leading ID3v2 tags are skipped (at most 16; sizes
must be syncsafe and inside the file), then `fLaC` and the metadata blocks. STREAMINFO must
come first and be 34 bytes; every other block is skipped by seeking after its length is
checked against the file length, so nothing in it is allocated or parsed. `claxon` (0.4.3,
Apache-2.0) is handed a minimal stream of `fLaC`, STREAMINFO marked last, and the file from
the first audio frame, so it only decodes frames; its metadata parsers (Vorbis comment and
application blocks, the code with its `set_len` on uninitialised buffers) never run.
The reader looks into the first Vorbis comment block itself, for the
`WAVEFORMATEXTENSIBLE_CHANNEL_MASK` field only: it reads the length fields, checks each
against the block, reads comments of up to 64 bytes into a fixed buffer and skips longer
ones by seeking, so nothing is allocated. A malformed block gives no mask rather than an
error, so files that opened before still open.
claxon's byte reader indexes its buffer unchecked with the count `read` returns, so every
read from the caller's reader passes through an adapter that caps that count at the buffer
length; an over-reporting `Read` gives errors or wrong samples, never out-of-bounds access
(`lying_reader_is_safe`, also run under Miri). claxon is pinned to `=0.4.3`.

STREAMINFO must declare 1 to 6 channels and 8, 12, 16, 20 or 24 bits (claxon does not
decode 32-bit frames: `Unsupported`). Each decoded block is checked against STREAMINFO: same
channel count, every sample inside the declared bit depth. A `b`-bit sample `v` reads as
`v * 2^-(b-1)`, the WAV reader's scaling, so 16 and 24-bit FLAC and WAV of the same
samples give byte-identical `f64` (`tests/flac.rs`). Memory: one decoded block (at most
65 535 frames by 6 channels of `i32`) plus the caller's output; `read_frames` returns at
most 2^20 frames per call.

Length: STREAMINFO's total. A total of 0 (unknown, as written by streaming encoders) is the
FLAC form of WAV's read-to-end rule: the reader decodes the stream once to count the frames,
then restarts at the first frame; a stream without frames is an error. If that pass fails
and the file ends in an ID3v1 tag (`TAG` and 125 bytes), the frames are counted again
without those 128 bytes. A stream that ends
before its declared length is an error (`Truncated`, after the frames that are there, as the
reference decoder reports it). A stream with more frames than STREAMINFO declares is read
to its end, as the reference decoder and ffmpeg do: `read_frames` goes on past the declared
total, `FlacReader::declared_frames` keeps STREAMINFO's count, and once the stream has ended
`info().frames` is the count delivered. No API of the crate sizes its output from the
declared count of a PCM input, so none needs an error instead. Bytes after the last frame
that do not decode as a frame (an ID3v1 tag, padding) are not audio and end the stream. Frame CRCs are checked
(claxon skips the check only in `cfg(fuzzing)` builds).

## Progress and cancel

`dsd_to_pcm_with` calls its hook on the calling thread before the first block and after
each block is written (never from the worker threads), with the output samples per channel
done and the total; `Break` returns `Error::Cancelled` at once. Both file drivers (the
exact filters' and pysacd's) call it through `convert::report` at their block
boundaries. Whole-file conversion passes the hook through. The frame-run API needs none: each call is one run.

## C interface (`crates/dsd2pcm-capi`)

A thin layer over the Rust API, described in [c-api.md](c-api.md). Every struct it reads or writes
starts with `struct_size`: a size below the 0.1.0 layout is refused before any access,
only the known fields of a larger one are read, and output structs get
`min(struct_size, ours)` bytes copied from a padding-free local. All of its `unsafe` code
is in `src/ffi.rs`: each entry point checks pointers for NULL, lengths against the
converter, alignment for `int32_t` output, and that no output buffer overlaps another
buffer, before it makes any Rust reference; the body runs inside `catch_unwind`. A
converter handle is a `Mutex<Converter>`: a second thread calling it at the same time gets
`DSD2PCM_E_BUSY`, and a handle whose call panicked reports `DSD2PCM_E_INTERNAL` from then
on. Runs given as one buffer per frame are converted in groups of 32 frames, each with its
real neighbours and its position (`at_frame(first_frame + g)`, for pysacd's dither), so the frame references live on the stack and nothing is allocated; by the
run property the bytes equal one call.

### Intel CET

On x86_64 Linux the release marks every object of the static library `libdsd2pcm.a` for
the CET shadow stack (`.github/scripts/clib-shstk.py`), but not the shared library
`libdsd2pcm.so.1`. The release links the shared library with zig (cargo-zigbuild, for glibc
2.17), and zig satisfies `-lgcc_s` with its own LLVM libunwind, linked in statically and
built without shadow-stack support: it restores registers on unwinding without unwinding
the shadow stack. Every entry point of the C interface runs inside `catch_unwind`, so a
panic unwinds through that code to the boundary; in a process running with shadow stacks a
marked shared library would turn that caught panic into a control-protection fault. A
program that links the static library uses its own libgcc unwinder, which handles the
shadow stack on distributions built for CET, so the static library can carry the mark.
`check-capi-archive.sh` fails if the shared library is ever marked while it holds
libunwind. The way to a marked shared library is to link it against the system's
`libgcc_s` instead of zig's libunwind (not done yet).

## Speed

- S1 reads each window as 64-bit words cut into 13-bit chunks, one table per chunk (5
  lookups per output instead of 8 byte tables; 12-byte wide windows: 8 instead of 12). The
  sum is the same integer. On 32-bit targets below AVX2 (the generic level; at `sse2` only
  DSD128 and DSD256 input, see the rows below) it reads 32-bit words (a 64-bit shift takes
  a register pair there) with byte tables, as scarletbook-pcm does: 8 KiB for S1's window,
  which stays in the level-1 cache of small in-order cores such as Atom, where every table
  read from the level-2 cache stalls the core. The ordered AVX2 levels keep the 13-bit
  chunks on 32-bit targets too (CPUs with large caches, where fewer lookups win).
  `s1_chunks_match_bytes` checks every layout.
- The FIR kernels compute blocks of independent outputs (16 generic, 32 with AVX2; the
  generic Fir1 8 on 32-bit x86, whose SSE2 has 8 vector registers), so the compiler puts
  them in vector lanes; each output keeps its own sum in tap order.
- Lanes (`decimator/lanes.rs`; here x86-64 with AVX2 and FMA, plans whose every stage is proven
  exact, passes of at least 4096 outputs: below that, each run's own filter margins cost
  more than the lanes gain, e.g. one frame at 88.2 or 176.4 kHz). The ordered kernels load
  unaligned input vectors, many of them across cache lines. A pass in lanes splits its
  outputs into 4 runs of consecutive outputs (each a whole number of blocks; the last runs
  move back to end with the padded pass, so runs may overlap) and computes each run as the
  ordered pass would, with run `w` in lane `w` of every vector: the same operations per
  output in the same order, but every load aligned, decimation and interpolation as index
  arithmetic, and no copies between stages. Blocks of 8 output vectors keep 8 independent
  sums. `lanes_match_ordered` compares lanes and ordered passes, with and without the
  paired tables, at every level, and the golden hashes run at every level. Reusing loaded vectors across taps (groups of taps and outputs, partial sums) was
  faster on P-cores and Zen 5 but slower than scarletbook-pcm on Gracemont E-cores, whose
  128-bit units make the extra additions and register pressure cost more; a hybrid CPU can
  move a thread between core types, so one layout serves both.
- Paired S1 tables (where lanes run, in lanes and in the ordered passes): the windows of two
  neighbouring outputs are read as one window one byte longer, one table per byte, and each
  entry holds both contributions, biased to be non-negative, in the two 32-bit halves of a
  `u64` (no half of a sum reaches 2^32, so they never carry into each other:
  `sums_are_exact`); one set of 9 lookups (13 for the wide filter) gives two outputs.
  Tables: 18 KiB, wide 26 KiB, which stay in the L1 cache (wider chunks needed fewer lookups
  but sat in L2, slower on Zen 2 and E-cores). A first Dec2 in an ordered pass reads its
  even and odd inputs from two S1 streams written by one set of lookups per pair.
- Frame runs converted a frame at a time (`frames`): each channel keeps the S1 values of its
  last ordered pass (`decimator::Carry`), and the next call reuses those whose window bytes
  are the same in both calls: compared byte for byte, never assumed, so a run that jumps,
  repeats or has another neighbour gets fresh values
  (`calls_out_of_order_or_with_other_neighbours`). It saves recomputing the filter margins
  that the previous call already computed (about 5 % at 88.2 kHz). Only the bytes from where
  the next adjacent pass starts are kept (a few hundred), and a pass that does not continue
  the previous one fails the comparison at its first byte, so converters shared out over
  runs that are not adjacent (`sacdfs_path` mode `pool`) pay next to nothing. Runs of 4096
  outputs or more (four frames at any rate) run in lanes and do not use the carry.
- Lanes on 32-bit x86 (level `sse2`): the same 4 runs, with blocks sized for the 8 SSE2
  registers (2 output vectors, 4 sums, in Fir1 and Interp2; 4 output vectors in Dec2,
  which measured faster so). Each tap step slices its windows once and loads whole
  vectors, so the additions take aligned memory operands: no unaligned or cache-line
  splitting loads, which in-order Atom cores pay heavily for. S1 reads rows instead of
  paired tables (each 64-bit addition takes two instructions there), and there is no
  frame carry. A row holds, for one byte value, the byte's contribution to every output
  whose window it lies in, so 4 neighbouring outputs add one vector per byte of their joint
  window: 11 lookups for 4 outputs of S1's 8-byte window (15 for 12 bytes), where the byte
  tables take 32 (48). The rows take 16 KiB (8-byte window), 20 KiB (12) or 24 KiB (16).
  Passes run in lanes from 1024 outputs (2048 with the wide filter): one frame at 88.2 kHz,
  and at 176.4 kHz wide, is faster in lanes there. Level `avx2fma` runs in lanes on 32-bit
  x86 too, from the same lengths, with blocks of 4 output vectors for its 8 registers;
  `avx2` and the generic level keep the ordered kernels. An SSSE3 build measured within
  noise of SSE2 (only the 24-bit packing could use `pshufb`), so there is no SSSE3 level.
- Lanes on x86-64 without AVX2 (level `sse2`, e.g. the Goldmont and Tremont cores of
  Celeron and Pentium NAS chips): the same loop as on 32-bit x86, with blocks of 4 output
  vectors (8 sums in the 16 SSE2 registers) in every stage, the paired S1 tables and the
  frame carry (64-bit additions are cheap there), and lanes from 1024 outputs (2048 wide).
  An SSE4.2 build measured within noise of SSE2, so there is no SSE4 level. AVX2 CPUs never
  pick this level; their loop loads vectors through slices, which measured 10-15 % faster
  with AVX2 than the whole-vector form.
- Lanes on aarch64 (level `neon`, every aarch64 CPU: NEON and FMA are the baseline): the
  same loop as at `sse2` on x86-64 (whole-vector loads, blocks of 4 output vectors, 8 sums,
  in every stage; 2, 8 and 16 measured slower on a Neoverse N2), the paired S1 tables and
  the frame carry, lanes from 1024 outputs (2048 wide), and fused multiply-adds in every
  stage proven exact, in lanes and in the ordered kernels of short passes. No
  `#[target_feature]` is needed, so the level adds no `unsafe`.
- Run-time dispatch (`decimator/dispatch.rs`, the crate's only `unsafe`): generic, NEON
  (aarch64), SSE2
  (picked on x86 and x86-64 CPUs without AVX2), AVX2, and AVX2 with FMA. FMA is used only in stages that `decimator/exact.rs` proves exact from
  the tables and stage plan (every product and partial sum an integer below 2^53); the
  test `sums_are_exact` fails if a table or stage change breaks the proof, and such a stage
  runs unfused. `DSD2PCM_SIMD=generic|neon|sse2|avx2|avx2fma` caps the level; the golden hashes in
  `tests/identity.rs` are checked at every level the CPU has.
- Whole-file conversion quantises each piece straight into its slot of a per-block sample
  buffer and interleaves once into the output bytes; stage input is read straight from the
  channel buffer when it holds the whole window.
- Release profiles: a consumer builds us with its own profile, often codegen units 16, no LTO
  and overflow checks on. Overflow checks in the inner loops once cost 25 % there (the tap
  loop's index arithmetic, and the closures of `array::from_fn` that then stayed out of line,
  so the sums went through the stack). The inner loops now use wrapping index arithmetic
  where the values are in range (asserted in debug builds; the slices check them again) and
  plain loops instead of closures. `.github/scripts/profile-ab.sh` times the default profile
  against that one in CI and fails if it is more than 5 % slower.

## Robustness

Parsers check every size against the file length, cap allocations (DSF metadata 16 MiB:
a larger tag is not loaded and `DsfReader::skipped_metadata_len` reports it,
block size 1 MiB; FLAC one decoded block) and return errors instead of panicking. Chunk
walking is bounded whatever reader the caller passes. Each reader stops at 4096: DFF
top-level chunks up to and including `DSD `, DFF property chunks in `PROP`, WAV chunks up to
and including `data` (and the chunks walked after a placeholder `data` size), FLAC metadata
blocks including STREAMINFO (and 16 ID3v2 tags before `fLaC`). The walkers move with short
reads or `Seek::seek_relative`, never a plain `seek` per chunk, so a buffered reader such as
a large `BufReader<File>` keeps its buffer and opening a file costs time linear in its
header. The tests truncate and corrupt valid files byte by byte, and cargo-fuzz targets
cover every reader (see [fuzzing.md](fuzzing.md)).

Files that bend their format are accepted when the audio is intact and real tools write or
read them, and refused with a typed error when reading them would give wrong or silently
missing audio. Each rule has a test with a crafted file (`tests/containers.rs`,
`tests/channel_layout.rs`, `tests/flac.rs`):

| Case | Rule | Why |
|---|---|---|
| WAV `data` size past the end of the file | Read to the end, whole frames; `WavReader::declared_frames` keeps the declared count | A recording or download cut short; other decoders read what is there |
| WAV `data` size 0 or `0xFFFFFFFF` | Read to the end if no chunk follows, an error if one does | Placeholder of streaming writers |
| `WAVE_FORMAT_EXTENSIBLE` valid bits 0, or fewer than the container | Read at the container's width | Samples are left-justified; `flac -d` writes 20 valid bits in 24; 0 is "not given" |
| Valid bits above the container | `Malformed` | Contradicts the container |
| Sub-format GUID other than `KSDATAFORMAT`'s PCM or float | `Unsupported` (`Encoding`) | Another format (such as Ambisonic B-format) whose first bytes look like PCM's |
| DSDIFF `DSD ` chunk not a multiple of the channel count | The partial last turn (under one byte per channel) is not read | Every channel keeps the same length; the audio before it is intact |
| DSDIFF without an `FVER` chunk, or with its name damaged | Read; an unknown chunk is skipped. An `FVER` that is present must say version 1 | The specification requires the chunk, but the audio is intact and nothing else depends on it; ffmpeg refuses the file |
| DSF channel type that does not fit the channel count, or is unknown | Read by the channel count; `channel_mask()` is `None` and a WAV gets the mask of the count | Only the speaker names are in doubt, the audio is intact; ffmpeg refuses a type 3 file with 2 channels |
| DSF tag over 16 MiB | Not loaded; `DsfReader::skipped_metadata_len` gives its size | Bounded memory for any file; the audio still reads |
| FLAC shorter than STREAMINFO declares | `Truncated` after the frames present | As the reference decoder |
| FLAC longer than STREAMINFO declares | Read to the end; `FlacReader::declared_frames` keeps the declared count, `info().frames` becomes the count delivered | As the reference decoder and ffmpeg; dropping the frames would lose audio unnoticed |

## Output files

`convert_file` (and so `dsd2pcm_convert_file` and the tool) never writes into an existing
output in place, because a conversion that fails or is stopped part-way must not destroy the
file the user had, nor leave a partial WAV that a reader would take as complete.

- Every cheap check runs first: input, rate, options, and the output
  path. When the estimated WAV size passes 4 GiB, `convert_file` turns RF64 on automatically
  (files under 4 GiB stay RIFF). A directory or a path ending in a separator, and an existing device, FIFO or socket,
  are refused (writing a WAV into a device node or a pipe is never what was meant, and
  replacing one would break the system). An existing regular file must be writable (it is
  opened for writing, without truncating, as a probe), as in 0.1.1 where it was overwritten.
- An existing DSF or DFF file is never replaced, whatever its name: its first four bytes are
  read, as for an input. It is a recording and cannot be an earlier output, which is WAV or
  FLAC. The check runs before converting; only `no_clobber` also covers a file that appears
  during the conversion. The library does not judge the name of a new file; the command-line
  tool also refuses every output name that ends in `.dsf` or `.dff`.
- The output is the input if both name the same file: on Unix by device and inode, which
  also catches hard links; elsewhere by canonical path. Converting a file onto itself is
  refused rather than left to the rename, which would replace the input.
- The WAV goes to `.dsd2pcm-XXXXXX.tmp` (created by `tempfile`) in the output's directory, created exclusively (an
  existing file or symbolic link of that name is never opened). The name does not derive
  from the output's name, so a 255-byte output name works. Creating it is also the check
  that the directory is writable, before any conversion work. When it replaces a file it is
  created owner-only (0600 on Unix) and given the replaced file's permissions before the
  rename; owner, ACLs and extended attributes are not carried over.
- On success: flush, `fsync`, rename over the output (atomic on one file system), then a
  best-effort `fsync` of the directory on Unix. On any error, cancel or panic, the temporary
  file is removed by its drop guard. A symbolic link at the output path is replaced by the
  new file, not followed (a link to a DSF or DFF file is refused): the rename acts on the directory entry.
- The command-line tool turns SIGINT and SIGTERM (Ctrl-C and Ctrl-Break on Windows) into a
  cancel through the cancel flag, so the same cleanup runs, and exits with 128 + the
  signal number; a second signal ends it at once. Only SIGKILL, a crash or a power loss can
  leave a `.dsd2pcm-XXXXXX.tmp` behind, which is safe to delete. The library installs no
  signal handlers: that is the application's choice.
- No-clobber (`OutputOptions::no_clobber`, `-n`, `dsd2pcm_file_options.no_clobber`): an
  existing output is refused before converting, and the result is put in place with
  "create, never replace" semantics, because a file can appear at the output path during a
  long conversion (another conversion of the same name, a copy) and checking first then
  renaming would replace it. The temporary file is hard-linked to the output path, which
  fails if anything is there, atomically, on every platform with hard links (Linux, macOS,
  the BSDs, Windows on NTFS), and the temporary name is then removed. That needs no `unsafe`
  or platform calls, unlike Linux's `renameat2(RENAME_NOREPLACE)` or macOS's
  `renamex_np(RENAME_EXCL)`, which also fail on some file systems. Where linking fails for
  another reason (no hard links: FAT, exFAT, some SMB, NFS and FUSE mounts), the output path
  is created empty with an exclusive create (`O_EXCL`; `CREATE_NEW` on Windows), which
  fails the same way, and the result is renamed over it. That path is best effort: a crash
  in the moment between the two leaves the empty file, and a process with write access to
  the directory that replaces the empty file in that moment has its file replaced by the
  rename. With hard links there is no such moment.
  Kept in `OutputOptions`, apart from `PcmOptions`, because it is about the output file,
  not the conversion; both are `#[non_exhaustive]` (since 0.2.0 for `PcmOptions`), so later
  settings can be added to either.

## Known gaps

`precise` is slower than scarletbook-pcm 0.7.0 on every measured setting, by design. The
rows where `fast` is not ahead of scarletbook-pcm 0.7.0 are listed in
[performance.md](performance.md#known-gaps).

## Sources

- scarletbook-pcm 0.7.0 ([crate](https://crates.io/crates/scarletbook-pcm/0.7.0),
  [docs](https://docs.rs/scarletbook-pcm/0.7.0), MIT OR Apache-2.0): its README and
  `src/design.rs` describe the filter design, the stage plan, the idle-pattern factor and
  the exact arithmetic that this crate ports ([PROVENANCE.md](../PROVENANCE.md)). Its
  literature: Parks & McClellan 1972; Rabiner, McClellan & Parks 1975; Herrmann, Rabiner &
  Chan 1973; Crochiere & Rabiner 1981; Mintzer 1982; Vaidyanathan & Nguyen 1987; Peled &
  Liu 1974; White 1989; Goldberg 1991.
- [pysacd](https://github.com/dsd-toolbox/pysacd): `csrc/dsp.c` and the quantiser of
  `process_batch()`, for the pysacd preset; Sebastian Gesemann's dsd2pcm for the byte-table
  technique it uses.
- sacdfs's [PCM quality](https://github.com/dsd-toolbox/sacdfs/blob/main/docs/pcm-quality.md)
  and [design](https://github.com/dsd-toolbox/sacdfs/blob/main/docs/design.md#pcm-conversion)
  pages: the reasons for the rates, cutoffs and gain, the 0 dB reference and the stateless
  frame interface, as a consumer of the same converter.
- This repository's history: the reasons recorded with each change (lane thresholds, table
  layouts, the frame carry, the SIMD levels) and the measurements in
  [performance.md](performance.md).

## See also

- [Performance](performance.md): the measured speed and its gaps
- [User guide](user-guide.md) and [options](options.md): the choices these decisions give
- [Provenance](../PROVENANCE.md): where the ported code comes from
- [Fuzzing](fuzzing.md): how the readers are tested against bad input

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
