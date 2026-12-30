[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Options

# Options

Every option of the `dsd2pcm` command-line tool, its default and its limits, and the build
settings for projects that use the crate. The [user guide](user-guide.md) explains when to
use them.

## Synopsis

```text
dsd2pcm [--format wav|flac] [--bits 24|32f] [--compression 0-8] [--rate 44100|88200|176400|352800] [--cutoff 30|40|wide] [--gain DB] [--filter precise|fast|pysacd] [--single-thread | --threads N] [-n|--no-clobber] [--salvage] [--] IN OUT
```

`IN` is a DSF or DFF file (DSD64, DSD128 or DSD256: DSD128 and DSD256 convert with the precise filter at every `--cutoff`; DSD512, DSD1024 and DSD of the 48 kHz family are refused); `OUT` is the file to write, 24-bit PCM (or 32-bit float with `--bits 32f`): a WAV, or a
FLAC file when its name ends in `.flac` ([FLAC output](user-guide.md#flac-output)). An existing
`OUT` is replaced only when the conversion succeeds, and never with `-n`
([output files](user-guide.md#output-files-and-interruptions)). An `OUT` that ends in `.dsf` or
`.dff` (any case) is refused with exit status 2, also with `--format`, and an existing DSF or DFF
file under any other name, or the input file itself, also with exit status 2: a recording is never replaced. Options and file names may
come in any order. `--option=value` is accepted. An argument that starts with `-` is an
option (including one that is not valid UTF-8, which is reported as an unknown option); `--`
ends the options, so
`dsd2pcm -- -take1.dsf -take1.wav` converts a file whose name starts with `-`. File names
are passed to the system as they are, in any encoding it allows (on Linux any bytes);
option values must be UTF-8, and a value that is not is a usage error.
The `dsd2pcm-cli` crate uses `clap` 4.6 and requires Rust 1.85, and so does the C
library; the library `dsd2pcm` remains at Rust 1.83.

## Options

| Option | Values | Default | Notes |
|---|---|---|---|
| `--rate` | `44100`, `88200`, `176400`, `352800` (Hz) | `176400` | Output sample rate. `44100` is for players that take no more than 48 kHz: one response (passband to 20 kHz, stopband from 24.1 kHz), `--filter precise` only ([measured](pcm-quality.md#441-khz-output)). |
| `--cutoff` | `30`, `40`, `wide` | `40` | Filter: passband to 30 kHz, 40 kHz, or 80 kHz (`wide`, 176.4 and 352.8 kHz only). `80` is accepted for `wide`. Not with `--rate 44100`, whose passband ends at 20 kHz: `30` and `wide` are refused there. |
| `--gain` | -120 to +24 (dB) | `0` | Applied before the samples are rounded. Lower it when the tool warns of clipped samples ([gain and clipping](user-guide.md#gain-and-clipping)). |
| `--filter` | `precise`, `fast`, `pysacd` | `precise` | `precise`: at least 150 dB of stopband, every input rate, output rate and cutoff ([DSD128 and DSD256](pcm-quality.md#dsd128-and-dsd256-input-from-the-taps), which only `precise` converts, included); `default` is accepted for it. `fast`: scarletbook-pcm 0.7.0's filter (not at 44.1 kHz), byte-identical with it, lower quality (about 110 dB of stopband) at about 0.55 times precise's CPU time ([performance](performance.md#precise-against-fast-by-rate-and-cutoff)); the default up to 0.1.2. `pysacd`: pysacd's filter and dithered quantiser computed in `f64`, 88.2 and 176.4 kHz only, standard cutoff only. |
| `--single-thread` | | all cores | Convert on the calling thread only. Not with `--threads` (a usage error, exit status 2). |
| `--threads` | 1 to 256 | all cores | Convert on at most N threads, the calling one included (`Threads::Count` in Rust, `threads` in C). `1` is `--single-thread`; 0, a count above 256 or anything else is a usage error, and so is giving `--threads` and `--single-thread` together. The output bytes are the same with any count. |
| `--format` | `wav`, `flac` | by the name of `OUT`: `flac` if it ends in `.flac` (any case), else `wav`. The ending of another audio format, such as `.mp3`, is refused (exit status 2) unless this option is given; any other ending gets a WAV file and a note on standard error | The output file format. The release archives write both from 0.3.3 on. In a build without the feature `flac-encode`, `--format flac` and a `.flac` name are a usage error (exit status 2). `--format wav` writes a WAV whatever the name, except one that ends in `.dsf` or `.dff`. |
| `--bits` | `24`, `32f` | `24` | The samples. `24`: 24-bit integers. `32f`: 32-bit float, WAV only: the filter's samples without rounding to 24 bits, without dither (also with `--filter pysacd`), and nothing above full scale is cut, so no clipped samples are counted ([when to use it](user-guide.md#32-bit-float)). With FLAC output `32f` is refused, and `16` always is (exit status 2). |
| `--compression` | 0 to 8 | `8` | FLAC compression level, on the scale of the `flac` tool. This encoder has three steps: 0 to 2, 3 to 5 and 6 to 8. The highest makes the smallest files and costs little time. At 352.8 kHz the files are up to 13 % larger than those of `flac -8`, which searches longer ([measured](performance.md#flac-writer-against-the-flac-tool)); at the other rates the difference is 4 % or less. Refused with a WAV output. The audio is the same at every level; only size and speed change. |
| `--no-tags` | | off | FLAC output without the title, artist, cover and other tags of the DSF file ([below](#tags-in-flac-files)). |
| `-n`, `--no-clobber` | | off | Refuse an existing `OUT` (exit status 1, the file left as it was; exit status 2 when it is a DSD file or the input itself), and never replace a file that appears at `OUT` during the conversion. |
| `--salvage` | | off | Salvage mode: convert as much as possible of a damaged DSF or DFF file instead of refusing it. A file that ends before its declared audio is converted up to its last complete block (a DSF block group, a DFF turn of channel bytes); a stretch that cannot be read is replaced by silence of the same length, so timing is kept. Every gap (position, length, reason) is listed on standard error with a warning, and the exit status is 3. The headers must be intact, and the usual limits on size and memory apply. Without it damaged input is refused, as before. See [salvage mode](user-guide.md#salvage-mode). |
| `--` | | | Ends the options: every later argument is a file name. |
| `-h`, `--help` | | | Print the usage to standard output and exit. |
| `-V`, `--version` | | | Print the version and the SIMD level in use to standard output, and exit. No `IN` or `OUT` is needed. |

`--version` prints two lines:

```text
dsd2pcm 0.3.5
simd: avx2fma
```

The second line is the level the conversion kernels use on this machine: `generic`, `neon` (aarch64), `sse2`, `avx2` or `avx2fma`, the best the CPU has, lowered by `DSD2PCM_SIMD` if that is set (see [Environment](#environment)). Every level gives the same output bytes; the line is for bug reports and benchmarks. An aarch64 machine reports `neon`; a machine with no SIMD level of its own reports `generic`. The set of names may grow in later versions, so a script should print it, not match on it.

## Environment

| Variable | Values | Effect |
|---|---|---|
| `DSD2PCM_SIMD` | `generic`, `neon`, `sse2`, `avx2`, `avx2fma` | Caps the SIMD level picked at run time (`sse2` and above on x86 and x86_64 only, `neon` on aarch64 only). The output bytes are the same at every level. `dsd2pcm --version` shows the level that results. |

## Tags in FLAC files

A FLAC file gets the tags of the DSF file it is made from (its ID3v2 tag, versions 2.2 to 2.4). Not in it: the tags of a DFF file, which are not read, and tags over 16 MiB. A WAV file has no tags.

| ID3v2 | FLAC |
|---|---|
| Title, artist, album, album artist, composer, conductor, genre, label, ISRC and other common text frames | `TITLE`, `ARTIST`, `ALBUM`, `ALBUMARTIST`, `COMPOSER`, `CONDUCTOR`, `GENRE`, `LABEL`, `ISRC` and so on; several values become several comments |
| Track and disc, such as `3/12` | `TRACKNUMBER` and `TRACKTOTAL`, `DISCNUMBER` and `DISCTOTAL` |
| Date | `DATE`; the year and the day of versions 2.2 and 2.3 as one date |
| A genre number, such as `(8)` | its name |
| User text (`TXXX`) and comments with a description | the description as the name, in capitals |
| Comments, lyrics | `COMMENT`, `LYRICS` |
| Any other text frame | the frame's ID as the name |
| Pictures | PICTURE blocks with kind, description and size, the image unchanged; links are left out |

Left out: length, size and type of the source file, and with `--gain` the ReplayGain values, because they would be wrong. A damaged tag costs only what cannot be read, never the conversion.

## Exit status

| Status | Meaning |
|---|---|
| 0 | Converted, or `--help` or `--version`. |
| 1 | The conversion failed or the options do not fit together; the message names the reason. |
| 2 | Usage error: an unknown option, a missing value, an option value that is not UTF-8, a missing file name, more than two file names, an output name that ends in `.dsf` or `.dff`, an existing output that is a DSF or DFF file or the input file, or, without `--format`, one with the ending of another audio format the tool does not write. |
| 3 | Converted in salvage mode, but the input was damaged: the output is written and the gaps are listed on standard error. |
| 130 | Interrupted by SIGINT (Ctrl-C). |
| 143 | Interrupted by SIGTERM. |

## Build settings for consumers

From 0.2.0 no settings are needed: a release profile with many codegen units and overflow
checks (16 units, no LTO, overflow checks on) keeps the crate's speed, which CI checks on
every pull request ([design](design.md#release-profiles-of-consumers)). Up to 0.1.2 such a
profile measured 25 % slower, with the same output bytes; a project that depends on 0.1.2
can set, in its own `Cargo.toml`:

```toml
[profile.release.package.dsd2pcm]
codegen-units = 1
overflow-checks = false
```

## See also

- [User guide](user-guide.md): formats, filters, output files and troubleshooting
- [C interface](c-api.md): the same options for C programs
- [Design](design.md): the filters, the SIMD levels and consumer profiles

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
