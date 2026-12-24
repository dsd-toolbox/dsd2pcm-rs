[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Options

# Options

Every option of the `dsd2pcm` command-line tool, with its default and its limits. The
[user guide](user-guide.md) explains when to use them. A test compares this page with the
help text of the tool, so the two cannot differ.

## Synopsis

```text
dsd2pcm [--format wav|flac] [--bits 24] [--compression 0-8] [--rate 88200|176400|352800] [--cutoff 30|40|wide] [--gain DB] [--filter precise|fast|pysacd] [--single-thread | --threads N] [-n|--no-clobber] [--salvage] [--] IN OUT
```

`IN` is a DSF or DFF file with DSD64, DSD128 or DSD256. DSD128 and DSD256 convert with the
`precise` filter only. DSD512, DSD1024 and DSD of the 48 kHz family are refused.

`OUT` is the file to write: a 24-bit WAV file. A build with the feature `flac-encode` also
writes FLAC. **The release files are built without that feature and write WAV only**
([FLAC output](user-guide.md#flac-output)).

- An existing `OUT` is replaced only when the conversion succeeds, and never with `-n`
  ([output files](user-guide.md#output-files-and-interruptions)).
- Options and file names may come in any order. `--option=value` is accepted.
- `--` ends the options: `dsd2pcm -- -take1.dsf -take1.wav` converts a file whose name starts
  with `-`.
- File names are passed to the system as they are, in any encoding it allows. Option values
  must be UTF-8.

## Options

| Option | Values | Default | Notes |
|---|---|---|---|
| `--rate` | `88200`, `176400`, `352800` (Hz) | `176400` | Output sample rate. |
| `--cutoff` | `30`, `40`, `wide` | `40` | Filter: passband to 30 kHz, 40 kHz, or 80 kHz (`wide`, 176.4 and 352.8 kHz only). `80` is accepted for `wide`. |
| `--gain` | -120 to +24 (dB) | `0` | Applied before quantising to 24 bits. Lower it when the tool warns of clipped samples ([gain and clipping](user-guide.md#gain-and-clipping)). |
| `--filter` | `precise`, `fast`, `pysacd` | `precise` | `precise`: at least 150 dB of stopband for DSD64 input at every rate and cutoff; for DSD128 and DSD256 input, which only `precise` converts, the whole filter has not been measured. `default` is accepted for it. `fast`: the filter of scarletbook-pcm 0.7.0, the same bytes, about 110 dB of stopband, at about 0.55 times the CPU time of `precise` ([quality](quality.md#speed)). `pysacd`: the filter and dithered quantiser of pysacd, 88.2 and 176.4 kHz only, standard cutoff only. |
| `--single-thread` | | all cores | Convert on the calling thread only. Not with `--threads` (a usage error, exit status 2). |
| `--threads` | 1 to 256 | all cores | Convert on at most N threads, the calling one included (`Threads::Count` in Rust, `threads` in C). `1` is `--single-thread`; 0, a count above 256 or anything else is a usage error, and so is giving `--threads` and `--single-thread` together. The output bytes are the same with any count. |
| `--format` | `wav`, `flac` | by the name of `OUT`: `flac` if it ends in `.flac` (any case), else `wav` | The output file format. FLAC needs a build with the `flac-encode` feature, which the release archives do not have; without it `--format flac` and a `.flac` name are a usage error (exit status 2). `--format wav` writes a WAV whatever the name. |
| `--bits` | `24` | `24` | The sample size. 24 is the only one the converter writes; `--bits 16` is refused. |
| `--compression` | 0 to 8 | `5` | Only in a build with `flac-encode`: FLAC compression level (libFLAC's, as `flac -0` to `-8`; 5 is the `flac` tool's default). Refused with a WAV output. The audio is the same at every level; only size and speed change. |
| `-n`, `--no-clobber` | | off | Refuse an existing `OUT` (exit status 1, the file left as it was), and never replace a file that appears at `OUT` during the conversion. |
| `--salvage` | | off | Convert as much as possible of a damaged DSF or DFF file instead of refusing it. A file that ends early is converted up to its last complete block. A part that cannot be read becomes silence of the same length. Every gap is listed on standard error with a warning, and the exit status is 3. See [salvage mode](user-guide.md#salvage-mode). |
| `--` | | | Ends the options: every later argument is a file name. |
| `-h`, `--help` | | | Print the usage to standard output and exit. |
| `-V`, `--version` | | | Print the version and the SIMD level in use to standard output, and exit. No `IN` or `OUT` is needed. |

`--version` prints two lines:

```text
dsd2pcm 0.3.2
simd: avx2fma
```

The second line is the instruction set the conversion uses on this machine: `generic`, `neon` (aarch64), `sse2`, `avx2` or `avx2fma`. It is the best the CPU has, or lower if `DSD2PCM_SIMD` is set (see [Environment](#environment)). Every level gives the same output bytes; the line is for bug reports. Later versions may add names, so a script should print the line and not match on it.

## Environment

| Variable | Values | Effect |
|---|---|---|
| `DSD2PCM_SIMD` | `generic`, `neon`, `sse2`, `avx2`, `avx2fma` | Caps the SIMD level picked at run time (`sse2` and above on x86 and x86_64 only, `neon` on aarch64 only). The output bytes are the same at every level. `dsd2pcm --version` shows the level that results. |

## Exit status

| Status | Meaning |
|---|---|
| 0 | Converted, or `--help` or `--version`. |
| 1 | The conversion failed or the options do not fit together; the message names the reason. |
| 2 | Usage error: an unknown option, a missing value, an option value that is not UTF-8, or a missing file name. |
| 3 | Converted in salvage mode, but the input was damaged: the output is written and the gaps are listed on standard error. |
| 130 | Interrupted by SIGINT (Ctrl-C). |
| 143 | Interrupted by SIGTERM. |

## See also

- [User guide](user-guide.md): formats, filters, output files and troubleshooting
- [C interface](c-api.md): the same options for C programs
- [Library](library.md): the same options in Rust

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
