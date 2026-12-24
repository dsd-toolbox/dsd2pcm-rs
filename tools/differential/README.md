[dsd2pcm-rs](../../README.md) › [Documentation](../../README.md#documentation) › Differential tests

# Differential tests

The same input goes to dsd2pcm and to an independent program, and the two answers are
compared. A disagreement is a finding: a fault here, a fault there, or a deliberate rule
that is written down below. The job `differential-readers` runs the comparison of the readers on every
code pull request ([CI](../../docs/ci.md)). The comparison of the conversion (`pcm.py`) runs in the
candidate gate's `quality` job, every night and for every release candidate.

Both scripts end with status 0 (they agree), 1 (they differ) or 2 (the comparison could not
run: the reference program is missing or is another version, or there was no input). After
each comparison CI repeats it with one planted difference of each kind and requires status 1.

## Readers

`readers.py` compares the DSF and DSDIFF readers with ffmpeg 7.0.2's. ffmpeg copies the DSD
packets out of the file without decoding them. `dsd_dump`, an example of the core crate,
prints what the crate's readers deliver. Compared: DSD rate, channel count, sample count and
every DSD byte.

The files are generated: 1 to 6 channels, DSD64 to DSD1024 in both rate families, audio that
ends on a block edge, beside it, inside a block and (DSF) inside a byte, both DSF bit orders
and a tag after the audio. These good files are compared with their source as well.

The damaged files are one small file of each kind, cut at every length through its headers
and at eleven places in its audio, and with every header byte changed in three ways, one at
a time. Both programs must refuse such a file, or both must read the same from it.

dsd2pcm refuses a cut file, where ffmpeg reads what is there. For such a file the script reads
it again in [salvage mode](../../docs/user-guide.md#salvage-mode) and requires the same bytes,
up to the last whole block group.

The other accepted disagreements are the table `ACCEPTED` in `readers.py`: which header field,
what each program does, and why dsd2pcm does it. The script prints the table with the number
of files for each entry. A disagreement that is not in it is red, and so is an entry that no
file shows any more. Add an entry only for a rule that dsd2pcm keeps on purpose.

Limits of the comparison:

- ffmpeg delivers whole bytes, so a sample count that ends inside a byte is compared rounded
  down to whole bytes. The last byte is checked against the generated source.
- ffmpeg names a channel layout; only its number of channels is compared.

## Conversion

`pcm.py` converts [audioproof](https://github.com/dsd-toolbox/audioproof)'s multitone signal (DSD64, about 16 s) with
dsd2pcm and with audioproof's reference decoder at the same output rate. audioproof's null test aligns the two in time and level and
measures how far below the signal the difference lies, from 20 Hz to 20 kHz (the null depth).

The two use different filters, so equal samples are not expected. Each filter has written
limits, in `LIMITS` in `pcm.py`. Measured on 2026-12-23 with the tool's retired Python version, and again on
2026-12-24 with the Rust version: every depth within 0.04 dB, every level within 0.0001 dB, so the limits are unchanged.

| Filter | Cutoff | Output rate (kHz) | Null depth (dB) | At least (dB) | Level (dB) | Within (dB) | Delay (µs) |
|---|---|---|---:|---:|---:|---:|---:|
| `precise` | 40 | 88.2, 176.4 | 83.11 | 82 | -0.0006 | 0.0022 | 0 |
| `precise` | 40 | 352.8 | 82.55 | 81 | -0.0006 | 0.0022 | 0 |
| `precise` | wide | 176.4 | 84.53 | 83 | -0.0004 | 0.0022 | 0 |
| `precise` | wide | 352.8 | 84.41 | 83 | -0.0004 | 0.0022 | 0 |
| `fast` | 40 | 88.2, 176.4 | 76.70 | 75 | +0.0011 | 0.0040 | 0 |
| `fast` | 40 | 352.8 | 76.71 | 75 | +0.0011 | 0.0040 | 0 |
| `pysacd` | 40 | 88.2 | 112.91 | 111 | 0.0000 | 0.0001 | 3.01 |
| `pysacd` | 40 | 176.4 | 112.97 | 111 | 0.0000 | 0.0001 | -2.66 |

- **Null depth.** The reference decoder is almost perfectly flat to 20 kHz, so what is left is
  mostly dsd2pcm's own passband ripple. The largest ripple [measured from the taps](../../docs/pcm-quality.md#the-precise-filter)
  (0.0022 dB for `precise`, 0.0040 dB for `fast`, 0.0001 dB for `pysacd`) would by itself give
  72, 67 and 99 dB. The real depth is better because the ripple is not at its peak at every
  tone. The limit is the measured depth less 1 to 2 dB. The signal and both conversions are
  deterministic, so the margin is for a filter change that does not lower quality; it is
  small enough that `fast` output does not pass as `precise`.
- **Level.** The difference may not exceed the filter's largest passband ripple.
- **Delay.** `precise` and `fast` add none. `pysacd` has a known offset
  ([PCM quality](../../docs/pcm-quality.md)). Allowed: 0.05 µs either way.

The null depth says how close two decoders are, not which is better. DSD128 and DSD256
input and the 30 kHz cutoff are not part of this comparison.

## Run them

On x86-64 Linux, from the repository root:

<!-- docs-run: skip="downloads a 30 MB reference program and builds the crate; the CI job runs the same commands" -->
```bash
python3 -m venv target/differential
target/differential/bin/pip install --require-hashes --only-binary=:all: -r tools/differential/requirements-ffmpeg.txt
cargo build --locked -p dsd2pcm --example dsd_dump
target/differential/bin/python -c 'import imageio_ffmpeg, os; os.symlink(imageio_ffmpeg.get_ffmpeg_exe(), "target/differential/ffmpeg")'
python3 -I tools/differential/readers.py --ours target/debug/examples/dsd_dump --ffmpeg target/differential/ffmpeg
```

The conversion, with `audioproof` installed as in the [release test plan](../../docs/release-test-plan.md#11-quality-comparison-with-the-previous-release)
(about 10 seconds):

<!-- docs-run: skip="needs audioproof built from source; the quality job of the candidate gate runs the same command" -->
```bash
cargo build --release --locked -p dsd2pcm-cli
python3 -I tools/differential/pcm.py --dsd2pcm target/release/dsd2pcm --audioproof audioproof
```

ffmpeg (this build: GPL-3.0-or-later) and audioproof (MIT OR Apache-2.0) are run as separate
programs. Nothing of them is linked, copied or shipped ([provenance](../../PROVENANCE.md)).

## See also

- [CI](../../docs/ci.md): where each check runs
- [Fuzzing](../../docs/fuzzing.md): the readers on arbitrary input
- [PCM quality](../../docs/pcm-quality.md): the measured quality of every filter and rate
- [Quality measurement tools](../quality/README.md)

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
