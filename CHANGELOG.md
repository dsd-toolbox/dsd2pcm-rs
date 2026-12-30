# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); the project uses
[semantic versioning](https://semver.org/). Output is deterministic within a release (the
same version, input and settings give the same bytes on every CPU and SIMD level); between
releases it may change when measured quality improves, and every such change is listed here
with its measured effect. Releases up to 0.1.2 keep their behaviour as released.

## [Unreleased]

Unchanged: 24 bits are the default, and every 24-bit sample, WAV file and FLAC file has the same bytes as before.

### Added

- 44.1 kHz output (`--rate 44100`, `PcmRate::Hz44100`, `rate_hz` 44100 in C) from DSD64, DSD128 and DSD256, for players that take no more than 48 kHz. It has the precise filter and one response: flat to 20 kHz within 0.0014 dB, and at least 155 dB down wherever content would fold back below 20 kHz, with no delay ([figures](docs/quality.md#441-khz-output)). The other rates give the same bytes as before.
- Library: `PcmOptions::start` starts a conversion at any output sample, with the same samples as the whole conversion from there on; `convert::output_samples` gives the exact length before it starts; `DsdRead::skip_bytes` lets a reader of your own skip the input before the start.
- The measured responses of the precise filter for DSD128 and DSD256 input: at least 150 dB of stopband at every rate and cutoff ([table](docs/quality.md#dsd128-and-dsd256-input-from-the-taps)).
- `--bits 32f` writes a WAV file of 32-bit float samples: the filter's samples without rounding to 24 bits, without dither, and with nothing above full scale cut. With a very quiet source the measured SINAD of the precise filter rises from 141.8 to 146.0 dB (DSD64), from 143.4 to 153.2 dB (DSD128) and from 143.4 to 153.1 dB (DSD256) at 88.2 kHz ([figures for all rates](docs/quality.md#24-bits-against-32-bit-float)). FLAC stays 24-bit: with it the option is refused with exit status 2.
- Library: `OutputOptions::bits` and `OutputBits` for files; `convert::dsd_to_f32` and `dsd_to_f64`, which give a player blocks of samples at every DSD rate; `PcmOut::F32` and `PcmOut::F64` for `frames::Converter`; `WavWriter::format`.
- C library: the same samples with `dsd2pcm_file_options.output_bits` set to `DSD2PCM_BITS_F32` for WAV files (appended; zero means 24 bits, as before) and with the format `DSD2PCM_FORMAT_F32` for `dsd2pcm_frames_convert`. The ABI version stays 1.

### Changed

- `dsd_to_pcm` and `dsd_to_pcm_with` follow the encoding of the `WavWriter` they are given: 24-bit integers, or 32 or 64-bit floats. Up to 0.3.5 they wrote 24-bit samples into a file of any encoding, which made it unreadable; 16 and 32-bit integer files are now refused (`Error::Unsupported`).

### Documentation

- The documentation said that the noise of DSD always dithers the rounding to 24 bits. That holds for DSD64. With a very quiet DSD256 source the noise is below half a 24-bit step, and modulated silence becomes exact zeros in 24 bits ([figures](docs/quality.md#very-quiet-dsd256-in-24-bits)). `--bits 32f` keeps it. All of this is below -125 dBFS, which nobody can be expected to hear.

## 0.3.5 - 2026-12-24

**A fault in every earlier version, 0.1.0 to 0.3.4: `dsd2pcm` could replace a DSD recording that you wanted to keep.** When a pattern such as `*.dsf` matched exactly two files, the second file was taken as the output name and was replaced by the WAV (or FLAC) file, and the program reported success. Up to 0.3.3 plain `dsd2pcm *.dsf` did it; 0.3.4 refuses that call but not `dsd2pcm --format wav *.dsf` or `--format flac`. The original is lost unless there is a copy. If you ran the tool with a pattern in one of these versions, look at the second file of that call: if it is now a WAV or FLAC file, restore it from your copy or the disc.

0.3.5 refuses such an output before anything is opened for writing, in every mode, with exit status 2 and a message that names the likely cause and the command that converts a folder. Every converted sample, the bytes of the files written and the ABI version of the C library (1) are unchanged.

### Fixed

- An output name that ends in `.dsf` or `.dff` (any case) is always refused by the tool with exit status 2, with and without `--format` and `-n`.
- The tool also refuses with exit status 2, before anything is written, an existing output that is a DSF or DFF file by its first four bytes whatever its name, and an output that is the input file (same device and inode: hard links and symbolic links included). The message says that a wildcard that matched several files is the usual cause and shows the command for a folder.
- An existing DSF or DFF file is never replaced by `convert_file`, `convert_file_with`, `convert_file_to` and `create_flac_file` in Rust (`Error::InvalidArgument`), nor by `dsd2pcm_convert_file` in C (`DSD2PCM_E_INVALID_ARGUMENT`). The library does not judge the name of a new file. New in the library: `check_output_not_source`, for a program that wants to refuse early. The check is repeated just before the rename, so that a recording another program puts there during the conversion is not replaced either; only `no_clobber` closes the last tiny window between that check and the rename. A FIFO, device or socket at the output is never opened by the check. A symbolic link to a DSF or DFF file is refused before the conversion; a file at the output that cannot be read is refused at the last look too.
- The 0.3.4 note that `--format` writes to any name no longer holds for `.dsf` and `.dff`.

## 0.3.4 - 2026-12-24

**For programs that use the C library or `convert_file_to`:** a FLAC file made from a DSF file with tags now has them too, also when the program was built against an older header. The bytes of such a file differ from those of 0.3.3, the audio does not. `no_tags` switches it off.

The macOS files of a release now come after the others, usually within hours: the release page says so until they are there. `cargo install` and `cargo add` are not affected.

Unchanged: every converted sample, the bytes of WAV files, the bytes of FLAC files from a source without tags, the exit statuses, and the ABI version of the C library (1).

### Added

- A FLAC file made from a DSF file carries its title, artist, album, cover and other tags: the text of the ID3v2 tag as Vorbis comments under the usual names, the pictures as PICTURE blocks, byte for byte. The audio frames are the same with and without them. `--no-tags` leaves them out (`OutputOptions::no_tags` in Rust, `dsd2pcm_file_options.no_tags` in C, appended; the ABI version stays 1). WAV files still have no tags, and those of DFF files are not read. See [options](docs/options.md#tags-in-flac-files).
- Library: `id3::read_pictures` and `id3::Picture`, `FlacOptions::pictures`, and `flac_write::tags_from_id3`.

### Fixed

- `id3::read_frames` gives the version 2.3 name for the text frames of an ID3v2.2 tag that it left untranslated before, such as `TSRC` for `TRC`.
- The command-line tool no longer writes a WAV file under the name of another audio format. `dsd2pcm song.dsf song.mp3` did so without a word; now it is refused with exit status 2, before anything is written. This is a repair and no break: such a file never was what its name says. `--format wav` or `--format flac` still writes to any name, and other endings, such as `song.wav.part`, still get a WAV file, now with a note on standard error.

### Changed

- Messages of the command-line tool: an error about a file names the file; more than two file names, as from `dsd2pcm *.dsf`, get an explanation and a loop that converts the folder; a usage error is the reason and a pointer to `--help`, no longer the whole help. The exit statuses are unchanged.

## 0.3.3 - 2026-12-24

Not published; released as part of 0.3.4.

### Added

- The released command-line tool and C library write FLAC, on every platform, and so does `cargo install dsd2pcm-cli`: name the output `.flac`, or use `--format flac` (`dsd2pcm_file_options.output_format` in C). The samples are those of the WAV file, bit for bit. Until now this needed a build of your own with the feature `flac-encode`, `cmake` and a C compiler.

### Changed

- FLAC is encoded by `rusty_flac` 0.7.1, in Rust alone, in place of libFLAC. The feature `flac-encode` needs no `cmake` and no C compiler any more, and Rust 1.85; it stays off by default in the library `dsd2pcm`, which supports Rust 1.83. The FLAC bytes differ from those of 0.3.1 and 0.3.2, the decoded samples do not. The same input gives the same FLAC bytes on every platform.
- The default FLAC compression level is 8, not 5. Measured on six recordings: against the old default the files are 10 % smaller at 176.4 kHz and of the same size (within 0.5 %) at 88.2 and 352.8 kHz. At the same level the files are as small as libFLAC's at 88.2 kHz and, at level 5, at 176.4 kHz; at level 8 they are 4 % larger at 176.4 kHz and 13 % at 352.8 kHz, in a third to a half of the CPU time ([performance](docs/quality.md#flac-file-size-against-the-flac-tool)).
- The C library's crate `dsd2pcm-capi` needs Rust 1.85 to build. Its offline source archive writes FLAC as well.

## 0.3.2 - 2026-12-24

### Added

- The command-line tool prints a warning when samples clipped, and names a lower `--gain`. The exit status and the output are unchanged. The user guide has a section on [gain and clipping](docs/user-guide.md#gain-and-clipping).

### Changed

- The tool's help names only what the build can do. The release archives are built without `flac-encode` and write WAV only; their help offered FLAC in its first lines. What the tool accepts is unchanged.
- The refusal of DSD512, DSD1024 and 48 kHz-family DSD says that they are refused, no longer that the 48 kHz family is "not converted yet": conversion of these inputs is not planned. What is accepted is unchanged.
- 32-bit x86: faster conversion of DSD64 with `fast` and `precise`, at the SIMD levels `sse2` and
  `avx2fma`. The first stage computes four outputs per set of table lookups, and `avx2fma` runs in
  lanes, as on x86-64. Six channels take 6 % to 9 % less time at `sse2` and are 1.4 to 2.0 times as
  fast at `avx2fma`. The output bytes are unchanged, and so are the kernels of other targets.

## 0.3.1 - 2026-12-23

The first public release of the 0.3 line. It contains everything listed under 0.3.0 below, which was
never published: a program that moves from 0.2.1 gets both lists, including the breaking changes of the
Rust API. "Since 0.3.0" in the documentation and the C header means this release.

### Added

- FLAC output in the library, behind the new feature `flac-encode` (off by default; it builds libFLAC through `libflac-sys`, which needs `cmake` and a C compiler): `dsd2pcm::flac_write::FlacWriter` writes 16 or 24-bit FLAC of 1 to 8 channels with the channel mask, Vorbis comments and the STREAMINFO MD5, and `create_flac_file` writes it through a temporary file renamed into place, refusing an existing output with `no_clobber`. The default build is unchanged.
- FLAC output in `convert_file_to` and the C interface: `OutputOptions::format` (`OutputFormat::Flac`, with feature `flac-encode`; without it the conversion fails with `Error::Unsupported` before writing) and, in C, the field `dsd2pcm_file_options.output_format` (`DSD2PCM_OUTPUT_WAV` 0, `DSD2PCM_OUTPUT_FLAC` 1), the status code `DSD2PCM_E_NOT_BUILT` (11) for a library built without the new capi feature `flac-encode`, and the example `convert_flac.c`. The field is appended and a zero value is WAV: the ABI version stays 1, and a caller built against an older header gets WAV. See [docs/c-api.md](docs/c-api.md#flac-output).
- FLAC output in the command-line tool (a build with the new feature `flac-encode`, off by default): `OUT` ending in `.flac` (any case) or `--format flac` writes 24-bit FLAC, `--compression 0-8` sets the libFLAC level (default 5), and `--bits 24` is accepted (16 is refused: the converter writes 24 bits). `--format wav` keeps a WAV whatever the name. Without the feature `--format flac` and a `.flac` name are a usage error (exit status 2). See [docs/options.md](docs/options.md).
- C interface, Windows only: `dsd2pcm_convert_file_w`, the wide-character (UTF-16) variant of
  `dsd2pcm_convert_file`, for paths with characters outside the active code page. The ABI
  version stays 1 (a new function); other systems do not export it.

### Changed

- The converter (`convert_file`, the command-line tool and the C interface) writes RF64 when the WAV would pass 4 GiB, instead of refusing it with "WAV output over 4 GiB". Files under 4 GiB are unchanged, byte for byte.

## 0.3.0 - 2026-12-19

Not published; released as part of 0.3.1.

This release also carries what was planned as 0.2.2 (DSD128 and DSD256 input, salvage mode, the fixes below): 0.2.2 was not released, its candidates were folded into 0.3.0. The C interface stays ABI version 1. Output bytes of the
conversions and of the existing writers are unchanged: the baseline hashes of 0.2.1 in
`tests/baseline_published.rs` and the golden hashes pass as before.

### Added

- DSD128 and DSD256 input converts to PCM (DSF and DFF, the command-line tool, the library and the
  C interface): with the precise filter at the standard and 30 kHz cutoffs, at 88.2, 176.4 and
  352.8 kHz. The output for DSD64 input is unchanged: it is pinned by the test suite's golden hashes and
  its identity tests with scarletbook-pcm, which are the same as before. Not offered yet: `--filter fast` and `--filter pysacd` (DSD64
  only), `--cutoff wide`, and DSD512 and DSD1024 (still read, not converted); each is refused with
  a message saying so. See [design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.3.0/docs/design.md#dsd128-and-dsd256-input).

- Salvage mode, opt-in: `dsd2pcm --salvage` (and `PcmOptions::salvage`, `DsfReader::new_salvage`, `DffReader::new_salvage` in Rust, `dsd2pcm_file_options.salvage` in C) converts what can be read of a damaged DSF or DFF file instead of refusing it: a file that ends early up to its last complete block, an unreadable stretch as silence of the same length. Every gap is reported (`Report::gaps`, a warning and list on standard error, the C report's `gap_count` and `gap_samples`), and the result is marked: exit status 3 in the tool, `DSD2PCM_SALVAGED` in C. The default is unchanged (damaged input is refused). C interface: fields and a status code appended; the ABI version stays 1. No output byte changes for intact input. See [the user guide](docs/user-guide.md#salvage-mode).
- Shared container code that the rest of the toolbox wrote its own copies of (the toolbox de-duplication, library side):
  - `file::DsdFile`: random-access reading of any byte range or bit range of one channel of a DSF or DSDIFF file, with the same acceptance rules as the sequential readers.
  - `wav`: RF64 output (`WavOptions::with_rf64`: a `JUNK` chunk reserved after the header becomes `ds64` when the data passes 4 GiB; smaller files stay RIFF), RF64 input, and `HeaderStyle::Plain` (a 16-byte `fmt ` for every integer format, an 18-byte one plus `fact` for floats, no channel mask).
  - `aiff`: `AiffReader` (AIFF, AIFF-C `NONE`, `twos`, `sowt`, `fl32`, `fl64`) and `AiffWriter` (16, 24 and 32 bit), with the 80-bit extended float helpers.
  - `id3`: a reader of ID3v2.2, 2.3 and 2.4 text frames for untrusted input (`read_frames`, `tag_len`) and the minimal v2.4 writer (`write_v24_utf8`, moved from a sibling project).
  - `channels`: the one table of channel layouts (DSF type, WAV mask, channel count). Four channels have two layouts in the DSF specification, quad (type 4, FL FR BL BR) and FL FR C LFE (type 5); a count alone gives quad, a mask or a type gives its own. A Super Audio CD area has no defined loudspeaker layout for four channels, so a disc cannot decide it.
  - `quantize::Quantizer`: the deterministic 16-bit TPDF and 24-bit requantiser.
  - `PcmRead` and `DsdWrite` are open traits (they were sealed): another crate can implement them.
  - Fuzz targets `aiff_read`, `id3_read` and `range_read`.
- `--cutoff wide` (and `Cutoff::Wide` in the library, the cutoff option in the C interface) for DSD128 and DSD256 input, with the precise filter, at 176.4 and 352.8 kHz only (as for DSD64); at 88.2 kHz it is refused as before. At 352.8 kHz a rounding stage runs before the first F40 stage; every wide plan is proven exact by `decimator/exact.rs`. DSD64 output is unchanged (golden hashes and the identity tests with scarletbook-pcm pass as before). Still refused with a message: `--filter fast` and `--filter pysacd` (DSD64 only), and DSD512 and DSD1024 (read, not converted). See [design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.3.0/docs/design.md#dsd128-and-dsd256-input).
- aarch64: a `neon` SIMD level (lane passes as at `sse2`; fused multiply-add only in stages that the exactness proof in `exact.rs` covers; no new `unsafe`). Output bytes are the same as at every other level. `DSD2PCM_SIMD=neon` selects it; `generic` still caps it. Speed-ups are in [Performance](docs/performance.md).

### Fixed

- The command-line tool refuses `--threads N` together with `--single-thread` (usage error, exit status 2); until now the later one won silently.
- The C interface smoke test accepts the `neon` SIMD level that `dsd2pcm_simd_level()` returns on aarch64 (test expectation only, the library was right).
- Soak test: the resident-set check reads the resident set after `malloc_trim(0)` on glibc, so freed memory held in per-thread arenas no longer fails it while the live heap is flat. Documented in [Testing](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.3.0/docs/testing.md#soak-test).

### Changed

#### Breaking changes (Rust API)

- `convert::dsd64_to_pcm` and `dsd64_to_pcm_with` are renamed `dsd_to_pcm` and `dsd_to_pcm_with`, since they convert DSD128 and DSD256 as well; the old names stay as `#[deprecated]` aliases. `id3::Frame` and `convert::Input` are `#[non_exhaustive]`: build a `Frame` only by reading a tag, and add a wildcard arm when matching `Input`.
- Progress and cancellation take a `prodash::Progress` and a `&AtomicBool` instead of the hook closure. `convert_file_with`, `convert_file_to` and `dsd_to_pcm_with` have two arguments, `progress: &mut impl prodash::Progress` and `cancel: &AtomicBool`, in place of `ProgressHook`; `Progress` (the struct) and `ProgressHook` are gone. The progress is initialised with the total output samples per channel and set to the samples written before the first block and after each block, on the calling thread; worker threads add to its shared counter (`Count::counter`) while a block converts. The flag is read at the same block boundaries as the hook was, so cancel latency is unchanged. Migration: pass `&mut dsd2pcm::prodash::progress::Discard` and `&AtomicBool::new(false)` for none; a hook that returned `Break` sets the flag instead. The C interface keeps its callback (an adapter inside `dsd2pcm-capi`).

#### Other

- The temporary output file is made by the `tempfile` crate (`.dsd2pcm-XXXXXX.tmp` in the output's directory; the old name had the process id and a counter). The output, its permissions and the no-clobber guarantees are as before; where the file system supports neither hard links nor no-replace renames, no-clobber falls back as before to creating the output exclusively and renaming over it.
- `progress::FnProgress`: a `prodash::Progress` that calls `f(done, total)` and sets the cancel flag when it returns `false`, for callers that have a callback and no progress tree (the C interface and the toolbox's command-line tools use it).
- `Error::format`, `Error::unsupported` and `Error::invalid` are public: a reader, writer or source of your own (the traits of `io` are open) builds the same errors the crate's own do.
- `dsd2pcm-cli` reads its arguments with `clap` (no derive). Every option, short flag, message and exit status is as before (the tests in `crates/dsd2pcm-cli/tests` pass unchanged). Differences: `--option=value` is now accepted, an option given twice takes the last value as before, and an argument that is not UTF-8 and starts with `-` is an unknown option. The crate declares `rust-version = "1.85"` (clap 4.6); the libraries stay at 1.83.
- `Error` is derived with `thiserror`; the messages and `source()` are as before.
- `dsd2pcm-cli` hands its signal flag to the library as the cancel flag (it already used signal-hook).

- Release: the Linux aarch64 files no longer hold up the release of the other platforms. A failed aarch64 job leaves the release out without them (the notes say they follow); they are added to the same release from the same commit, with their own checks and attestations, when they pass, or in a repeated run for the tag. See [Releasing](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.3.0/docs/release.md#linux-aarch64-files).
- The candidate gate treats the Linux aarch64 checks as advisory: the verdict does not wait for them; they post their own status and a red result opens an issue.

- Dependencies: `prodash` 31 (default features off), `tempfile` 3, `thiserror` 2 and (command-line tool only) `clap` 4.6 (no default features) are added; the shared versions are in the workspace's `[workspace.dependencies]`. cargo-deny now denies duplicate versions (one skip: `windows-sys` 0.59, from `tempfile` 3.20.0, which is held for the 1.83 MSRV). `claxon` is kept; its last release is 2020 (see PROVENANCE.md, "Dependencies").

## 0.2.2 - 2026-12-09

Not published; folded into 0.3.0.

### Added

- DSD128 and DSD256 input converts to PCM (DSF and DFF, the command-line tool, the library and the
  C interface): with the precise filter at the standard and 30 kHz cutoffs, at 88.2, 176.4 and
  352.8 kHz. The output for DSD64 input is unchanged: it is pinned by the test suite's golden hashes and
  its identity tests with scarletbook-pcm, which are the same as before. Not offered yet: `--filter fast` and `--filter pysacd` (DSD64
  only), `--cutoff wide`, and DSD512 and DSD1024 (still read, not converted); each is refused with
  a message saying so. See [design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.3.0/docs/design.md#dsd128-and-dsd256-input).

- Salvage mode, opt-in: `dsd2pcm --salvage` (and `PcmOptions::salvage`, `DsfReader::new_salvage`, `DffReader::new_salvage` in Rust, `dsd2pcm_file_options.salvage` in C) converts what can be read of a damaged DSF or DFF file instead of refusing it: a file that ends early up to its last complete block, an unreadable stretch as silence of the same length. Every gap is reported (`Report::gaps`, a warning and list on standard error, the C report's `gap_count` and `gap_samples`), and the result is marked: exit status 3 in the tool, `DSD2PCM_SALVAGED` in C. The default is unchanged (damaged input is refused). C interface: fields and a status code appended; the ABI version stays 1. No output byte changes for intact input. See [the user guide](docs/user-guide.md#salvage-mode).

### Fixed

- The command-line tool refuses `--threads N` together with `--single-thread` (usage error, exit status 2); until now the later one won silently.

## 0.2.1 - 2026-11-26

A small release: the version and the SIMD level in use, for bug reports. No output byte changes
(the golden hashes and the identity tests are unchanged); no change to the filters, the readers or
the C ABI (version 1).

### Added

- `dsd2pcm --version` (also `-V`) prints the version and the SIMD level in use (`simd: avx2fma`), for bug reports.
- The library reports that level: `dsd2pcm::simd_level()` in Rust and `dsd2pcm_simd_level()` in the C interface (appended; the ABI version stays 1). No output byte changes.

## 0.2.0 - 2026-11-24

Quality: [docs/quality/0.2.0.md](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/quality/0.2.0.md), every filter measured against 0.1.2
with dsd-measure 0.1.2.

Known issue: Linux aarch64 builds are tested in CI on GitHub's hosted ARM runners and under emulation; one long-running memory test does not yet pass there and is being investigated. Release testing on our own ARM hardware resumes when our ARM test machine arrives.

### Changed

#### Breaking changes (Rust API)

Each with what to change in a caller. The C interface stays ABI version 1, with additions only.

- `Filter::Default` is removed; `Filter::Fast` is that filter (0.1.x's default), and
  `Filter::Precise` is now `Filter::default()`, so `PcmOptions::new` and
  `frames::PcmConfig::new` select it (see Output below). Migration: use `Filter::Fast` where
  `Filter::Default` was named to keep its output. The variants name the filters, not which
  one is the default, so a later change of default renames nothing.
  `decimator::Decimator` keeps scarletbook-pcm's filters.
- `Error::Format`, `Error::Unsupported` and `Error::InvalidArgument` hold `FormatError`,
  `UnsupportedError` and `ArgumentError` instead of a `String`: a kind to match on
  (`FormatErrorKind`: `NotRecognised`, `Truncated`, `Malformed`, `LimitExceeded`;
  `UnsupportedKind`; `ArgumentKind`) and the same message. `Display` of `Error` is
  unchanged. Migration: `Error::Format(m)` binds the details; use `m.message()` where the
  string was used, or match on `m.kind()`.
- `PcmOptions::threads` is a `Threads` (`All`, `Single`, `Count(NonZeroUsize)`) instead of
  a `bool`. Migration: `true` is `Threads::All`, `false` is `Threads::Single`.
- `#[non_exhaustive]` on `PcmOptions`, `PcmConfig`, `Report`, `ConvertStats`, `FrameRun`,
  `frames::Run`, `DsdInfo`, `PcmInfo`, and the enums `PcmRate`, `Cutoff`, `WavFormat`,
  `PcmOut` and `SimdLevel`, so that later versions can add fields and variants.
  Migration: build `PcmOptions` with `PcmOptions::new(rate)` and `with_cutoff`,
  `with_gain_db`, `with_threads`, `with_filter` (new), or set fields on that value;
  `PcmConfig`, `FrameRun` and `Run` with their existing `new` and `with_*`; `DsdInfo` and
  `PcmInfo` with the new `DsdInfo::new` and `PcmInfo::new`; add a wildcard arm to a
  `match` on those enums.
- `io::DsdWrite` and `io::PcmRead` are sealed (implemented by the crate's writers and
  readers only), so methods can be added to them. Migration: none for callers; a type
  outside the crate can no longer implement them. `io::DsdRead` stays open, since
  `dsd_to_pcm` converts callers' own sources.

#### Output

- Output stability rule: output is deterministic within a release (the same version, input
  and settings give the same bytes on every CPU and SIMD level). Between releases it may
  change when measured quality improves; every such change is listed in this changelog with
  its measured effect (`docs/quality/<version>.md`). Releases up to 0.1.2 keep their
  behaviour as released. This replaces the rule that output bytes change only with a major
  version ([design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/design.md#the-contract-deterministic-output-the-deepest-stopband-filter-by-default),
  [AGENTS.md](AGENTS.md)).
- **The default filter is now `precise`; 0.1.x's default stays available as `fast`.**
  A conversion with default settings gives other bytes than 0.1.x: SINAD with a very quiet
  DSD64 source rises from about 122 dB to 142 to 145 dB (116 to 144 dB with `wide`), at
  about 1.8 times the CPU time on one core (1.5 to 2.3 times;
  [PCM quality](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/pcm-quality.md#the-precise-filter),
  [performance](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/performance.md#precise-against-fast-by-rate-and-cutoff)). `fast`
  (scarletbook-pcm 0.7.0's filters) is lower CPU, lower quality, and gives the bytes of
  0.1.x's default and of scarletbook-pcm 0.7.0, unchanged.
  - Command line: `--filter precise|fast|pysacd`, default `precise`. `--filter default` is
    still accepted and means precise, as `DSD2PCM_FILTER_DEFAULT` does, so 0.1.x scripts
    keep running; add `--filter fast` for 0.1.x's bytes. The help gives each filter's
    trade-off.
  - C interface (ABI version 1, additions only): new `DSD2PCM_FILTER_FAST` (3).
    `DSD2PCM_FILTER_DEFAULT` keeps its value, 0, and now selects the precise filter, so
    zero-initialised options (the `*_INIT` macros) do too; the other constants and every
    struct are unchanged.
  - Rust: see the breaking changes above.
- `Filter::Pysacd` (`--filter pysacd`) computes pysacd's filter in `f64`: SINAD +0.72 /
  +0.25 dB at 88.2 / 176.4 kHz (now 127.97 / 128.13 dB, above pysacd 0.5.x's 127.81 /
  128.07 dB; dsd-measure 0.1.1, 1 kHz at 0 dB SACD). Output bytes change; they are the
  same on every CPU and SIMD level. pysacd's taps, response, dither and seeding are
  unchanged. A conversion on one core takes 1.2 to 1.3 times as long at the AVX2 level and
  1.5 to 1.8 times at the generic level ([design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/design.md#the-pysacd-preset)).
- Output: DSD to WAV conversion writes the channel mask of the input's layout (DSF channel
  type, DSDIFF channel IDs) instead of the one of its channel count. The WAV header changes
  only where the two differ: a DSF of type 5 (FL FR C LFE) was labelled quad (FL FR BL BR),
  and DSDIFF files with other speaker sets, such as FL FR LFE, were labelled by their
  count. The samples are unchanged.

#### Other changes

- Docs, methodology and measurement data are now CC BY 4.0; code stays MIT OR Apache-2.0.
  Added NOTICE and CITATION.cff ([licence and credits](README.md#licence-and-credits)).
- Docs: the README, [performance](docs/performance.md), [PCM quality](docs/pcm-quality.md),
  the [user guide](docs/user-guide.md) and [options](docs/options.md) lead with the
  `precise` filter's measured quality (SINAD 142 to 145 dB with a very quiet DSD64 source,
  151 dB or more of rejection of everything that folds into the audio band) and its cost
  (1.3 to 1.9 times scarletbook-pcm 0.7.0's CPU time on an Intel Core i9-13900H), and name
  `fast` as the scarletbook-pcm-identical option with lower CPU time and lower quality
  (1.11 to 1.25 times scarletbook-pcm's speed; SINAD 122 dB with the same source).
- The repository moved to
  [github.com/dsd-toolbox/dsd2pcm-rs](https://github.com/dsd-toolbox/dsd2pcm-rs): links,
  badges, the crates' `repository` field and the attestation commands
  (`gh attestation verify -R dsd-toolbox/dsd2pcm-rs --signer-workflow dsd-toolbox/dsd2pcm-rs/.github/workflows/release.yml`)
  use the new address. The old addresses redirect.
- Speed in a consumer's release profile (codegen units 16, no LTO, overflow checks on, as
  a dependency): it was up to 25 % slower than with ours, now within about 3 % on the
  measured CPUs (up to 1.031 times; the CI gate allows 5 %). CI checks it on every pull
  request. Output bytes unchanged.
- `frames::Converter`: the first-stage values kept between calls cost next to nothing
  when consecutive calls are not adjacent runs (pooled converters): only the bytes the next
  run could share are kept. Output bytes unchanged.
- `frames::Converter`: a new converter's first call no longer runs a throwaway pass to
  size its buffers, and the 13-bit first-stage tables, which the AVX2 levels with paired
  tables never use, are built only when needed. A new converter plus its first 4-frame run
  takes about as long as scarletbook-pcm 0.7.0's.
- Command line: `--` ends the options, so a file whose name starts with `-` can be given
  (`dsd2pcm -- -take1.dsf out.wav`). An unknown argument that starts with `-` is now a usage
  error; before, one that did not start with `--` was taken as a file name.
- Docs in the DSD Toolbox layout: a [documentation index](docs/README.md), the
  [user guide](docs/user-guide.md) and [options](docs/options.md) pages (from
  `docs/usage.md`), and [CONTRIBUTING.md](CONTRIBUTING.md).
- C interface: a struct larger than the library's own (from a newer header) is accepted
  only when its bytes past the library's size are 0; a set field the library does not know
  is refused with `DSD2PCM_E_INVALID_ARGUMENT` naming the byte, instead of being ignored.
  An output struct's extra bytes are left as they are, as before. A `struct_size` above
  4096 is refused (it catches a size that was never set). The library never reads past the
  caller's `struct_size`, and fields the caller's struct lacks read as 0, as before
  ([C interface](docs/c-api.md#abi)).
- WAV input: `WAVE_FORMAT_EXTENSIBLE` files are checked: a sub-format GUID other than
  `KSDATAFORMAT`'s PCM and IEEE float (for example Ambisonic B-format, whose first bytes
  read like PCM's) is `Unsupported`, and more valid bits than the container is
  `Malformed`. Valid bits of 0 or below the container (20 in 24, as `flac -d` writes)
  read as before.
- FLAC input: a stream with more frames than STREAMINFO declares is read to its end, as
  the reference decoder and ffmpeg do; before, the frames past the declared total were
  dropped without a word. The new `FlacReader::declared_frames` keeps STREAMINFO's count,
  and `info().frames` is the count delivered once the stream has ended. A stream with
  fewer frames stays an error (`Truncated`), as with the reference decoder. Bytes after the
  last frame that are not a frame (an ID3v1 tag, padding) are still not audio.
- Readers: the rules for files that bend their format (WAV cut short, DSDIFF `DSD ` chunk
  not a multiple of the channel count, DSF tag over 16 MiB) are documented with a test
  each ([design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/design.md#robustness)); their behaviour is unchanged.
- Docs: [PCM quality](docs/pcm-quality.md) corrected after an independent review: the
  pysacd preset's extra in-band noise is stopband folding, not its dither; passband figures
  are the largest deviation from the DC gain; the ultrasonic figures say which signal they
  are for; claims the filter floor contradicts are reworded; the gain advice is 0 dB plus
  the clip counter. `tools/quality/dsd-sha256.txt` lists the generated test files' SHA-256.
- Docs: [PCM quality](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/pcm-quality.md#comparisons): three foobar2000 SACD plug-in
  settings measured again from a re-run whose input and output SHA-256 are published in
  [docs/quality/data](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/quality/data/README.md). The figures are unchanged at the
  precision shown, except the DSD-silence transient of Multistage (32fp) at 352.8 kHz
  (-26.7 dBFS, was -37.3). One file of that setting differs from the first run's, for a
  reason not known.

### Added

- No-clobber output: the tool's `-n` / `--no-clobber`, the library's `convert_file_to` with
  `OutputOptions { no_clobber, .. }`, and the C interface's
  `dsd2pcm_file_options.no_clobber` (appended; callers built against the 0.1.0 header keep
  working) with the new status `DSD2PCM_E_EXISTS`. An existing output is refused and left
  as it was, and the result is put in place without ever replacing a file that appeared
  during the conversion: a hard link, or on file systems without hard links an exclusive
  create then a rename ([design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/design.md#output-files)).
- Channel layouts: `WavReader::channel_mask` and `FlacReader::channel_mask` (and
  `PcmRead::channel_mask`) give the channel mask a file declares (`WAVE_FORMAT_EXTENSIBLE`,
  or FLAC's `WAVEFORMATEXTENSIBLE_CHANNEL_MASK` comment); `DsdRead::channel_mask` the
  layout of a DSF channel type or of DSDIFF channel IDs; `WavWriter::with_channel_mask`,
  `DsfWriter::set_channel_mask`, `dsf::channel_mask_for_type` and
  `dsf::channel_type_for_mask` ([user guide](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/user-guide.md#formats)).
- C library: CI, `crates/dsd2pcm-capi/check.sh` and the release archive checks verify that
  the libraries hold no claxon (FLAC decoder) symbols, by their symbol tables (`nm`), and
  CI checks that the check catches a library built with `--features flac`
  ([C interface](docs/c-api.md#checks)). The check fails closed (an nm error, or an archive
  member nm did not list, fails it), has its own tests on small archives with a planted
  claxon symbol, and reads Mach-O symbol tables on macOS: Xcode's `nm` otherwise reads the
  LLVM bitcode embedded in Rust's `compiler_builtins` objects, fails on bitcode from a newer
  LLVM, and skipped those members.
- CI: a check that tracked files and commit identities hold no private names or addresses
  ([testing](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/testing.md#private-names)).
- Docs: the shared DSD Toolbox docs checks in `docs.yml` (page and README shape, links in
  every Markdown file, the facts regions, a docs change with every code change on pull
  requests, and weekly the documented commands: the Quick start and user guide against the
  published release, the build, test and fuzzing commands in a copy of the commit, and a
  refresh of the facts regions onto the branch `docs/facts-update`), and a `docs-audit`
  workflow to run after each release
  ([releasing](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/release.md#after-the-release-run-the-docs-audit)). lychee now checks the
  external links only; the shared check covers relative links and anchors.
- Tests: golden SHA-256 hashes of whole output files (header and samples) from
  `convert_file`, for mono, stereo and six-channel input, DSF channel types 5 to 7 and
  DSDIFF files with speaker and numbered channel IDs, at every rate and cutoff and with
  pysacd's filter, pinned to 0.1.2's files (except DSF type 5 and the DSDIFF speakers,
  whose channel mask changed, and pysacd's, now computed in `f64`; see Changed, Output);
  the MSRV workflow also builds the tests with Rust 1.85, which they need ([development](docs/development.md)).
- Releases: the C library for Linux with musl (x86_64, aarch64), macOS on Intel (signed and
  notarised) and Windows with MinGW-w64 (`x86_64-windows-gnu`, for gcc); the command-line
  tool for musl (statically linked) and macOS on Intel; an attested source archive
  (`dsd2pcm-<version>-src.tar.gz`, from `git archive`). On x86_64 Linux the static
  library's objects are marked for the CET shadow stack.
  [c-api.md](docs/c-api.md#binary-releases) explains how to embed the static library in a
  shared library with its symbols hidden.
- Releases: the C library's own source archive, `libdsd2pcm-<version>-src.tar.gz`
  (attested, with a `.sha256` file): `dsd2pcm` and `dsd2pcm-capi` as a workspace of their
  own whose `Cargo.lock` lists only them, so `cargo build --offline --locked --release -p
  dsd2pcm-capi` builds it with an empty `CARGO_HOME` and no network, for a build inside
  another project's source distribution. Its manifests leave out the `flac` feature, claxon
  and the dev-dependencies, which Cargo otherwise looks up even when unused; the C library
  never has `flac`, and its output is the same (the C example converts the same test files
  to the same bytes as with the repository's build, at every SIMD level). It is made
  reproducibly by `.github/scripts/make-capi-src.sh`, and CI checks on every pull request
  that a second run gives the same bytes and that it builds offline and runs its example
  ([C interface](docs/c-api.md#offline-source-build)).
- New filter `precise` (`--filter precise`, `Filter::Precise`,
  `DSD2PCM_FILTER_PRECISE`), the default since this release (see Changed, Output): every rate and
  cutoff, exact integer arithmetic like scarletbook-pcm's filters, at least 150 dB of stopband
  wherever ultrasonic content folds into the passband
  (`fast`: about 110 dB) and about half the passband ripple. With a very quiet DSD64
  source the audio-band floor falls from -128 dBFS (SINAD 122 dB) to the 24-bit output's,
  about -150 dBFS (SINAD 142 to 145 dB); it takes about twice the CPU time
  ([PCM quality](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/pcm-quality.md#the-precise-filter)). Its taps come from
  `tools/filters/design_precise.py`.
- Tests: golden SHA-256 hashes of the precise filter, named and as the default, at every
  SIMD level, for the sample tests (`tests/identity.rs`) and the whole output files
  (`tests/golden_files.rs`); the fast filter's golden hashes are unchanged.
  The C tests check every `DSD2PCM_FILTER_*` value and what each selects.
- Docs: [PCM quality](docs/pcm-quality.md), the measured audio quality of every filter and
  rate (frequency response, aliasing, ringing, noise, ultrasonic noise, headroom, an
  RMAA-style summary; the pysacd preset, scarletbook-pcm 0.7.0 and the foobar2000 SACD
  plug-in compared), with the measurement scripts in `tools/quality`.
- `Threads::Count(n)` runs a conversion on at most n threads (up to 256), and the C
  interface's `dsd2pcm_file_options.threads` takes n > 1 the same way (it was refused), as
  does the tool's new `--threads N` (1 to 256; 1 is `--single-thread`). The output bytes are
  the same for every count (tested from 1 to 7, all cores and above the cap, with every
  filter; the tool's test at 1, 2, 3, 5, 7, 64 and 256 against all cores).
- `WavReader::declared_frames`: the frames a WAV file's `data` size declares, which is more
  than `info().frames` when the file is cut short. `FlacReader::declared_frames`: the
  frames STREAMINFO declares, which is less than `info().frames` at the end of a stream that
  holds more. `DsfReader::skipped_metadata_len`: the
  size of a DSF tag over `MAX_METADATA` (16 MiB) that was not loaded; before, such a tag
  was dropped without a trace ([design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/design.md#robustness)).
- C interface: `tests/struct_size.c` checks `struct_size` versioning from C, also under
  AddressSanitizer and UndefinedBehaviorSanitizer: a `dsd2pcm_file_options` of the 0.1.0
  size (no `no_clobber`) passed as a heap block of exactly that size and as one followed
  by a set `no_clobber` that must not be read, the current size, larger ones with zero and
  non-zero extra bytes, and the same for the other structs.
- Windows: `dsd2pcm.exe` double-clicked in Explorer (no arguments, and alone in a console
  window of its own) prints how to run it from PowerShell or Terminal and waits for Enter
  instead of closing at once; it then exits with 2, as for missing arguments. Started from a
  shell, with arguments, without a console or in a console without a window, it behaves as
  before ([user guide](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/user-guide.md#windows)).

### Fixed

- Tests: `plans_match_reference` and `precise_plans_match_the_design` failed under Miri's
  default floating-point model because their integer reference computed each stage's
  shift with `log2`, which Miri perturbs; the shift now comes from the scale's exponent
  bits. Test code only: output is unchanged, and the library's output path uses no
  operation whose result Rust leaves unspecified ([testing](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/testing.md#miri)).
- Tests: the soak test failed every run of 1000 iterations at 0.2.0's code without a leak
  (the live heap rose 1.1 MiB from its 20 to 50 % window to the second half, all of it the
  kept converters' buffers growing). It now judges memory after a warm-up of two rounds of
  its cycle and only in runs of 1000 iterations or more (shorter runs report); the live
  heap leaves out the kept converters' growth, which has its own check, and the resident
  set is judged by its medians with a bound that grows with the worker count. A self-test,
  `soak_catches_a_leak`, checks that leaks put in on purpose fail the checks
  ([testing](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/testing.md#soak-test)).
- CI: Miri runs on every pull request in two jobs, `miri (capi)` and `miri (core)`, of
  under 20 minutes each; the core job hit its 150-minute limit. Three tests that take over
  50 minutes each under Miri run natively only ([testing](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/testing.md#miri)).
- Command line: a file name or option value that is not valid UTF-8 (possible on Linux and
  other Unix systems) no longer ends the tool with a panic. File names are passed to the
  system as they are; an option value that is not UTF-8 is a usage error (exit status 2).
- Whole-file conversion on all cores: when the system refuses to start a worker thread
  (its thread or memory limit), the conversion goes on with the threads that did start, at
  least the calling one, with the same output; before, it panicked (in the C interface,
  `DSD2PCM_E_INTERNAL`). The calling thread now converts too, so a conversion starts one
  thread fewer for the same parallelism ([design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/design.md#frame-runs-threading-and-sharing)).
- `frames::Converter` with the precise filter: at 176.4 kHz on the avx2fma level, a long
  run after a short run with neighbours grew a buffer, so a call after the first could
  allocate (one reallocation per converter). The buffer the short runs keep is now sized
  for the long ones too. Output bytes unchanged; `tests/frames_alloc.rs` now checks every
  filter at every SIMD level.
- `frames::Converter` and `dsd2pcm_frames`: calls after the first could still allocate,
  against the documented promise. Buffers grew on demand, and a later call grew one for a
  run longer than any before (any filter), a whole area after runs with neighbours (the
  precise filter at 352.8 kHz: 19 to 22 KiB of input bytes), or a run after scratch
  buffers had traded places with a channel's carry (the fast filter at 176.4 kHz, avx2fma
  level: 66 KiB). The soak test's kept converters grew on 2 of 2354 calls in the late
  window of a 1000-iteration run (+87,008 bytes). `Converter::new` (and
  `dsd2pcm_frames_new`) now sizes every buffer for any run, and a plan builds the S1
  tables it reads when it is made, so a call that succeeds allocates nothing, the first
  one included: the kept converters grow on 0 of 6149 calls in a 1000-iteration run, and
  the soak test now requires 0. A new converter holds 0.4 to 3.5 MiB (by rate, filter,
  channels and SIMD level); before, one held 0.4 to 3.6 MiB after one 7-frame run. Output
  bytes unchanged. `tests/frames_alloc.rs` checks every rate, cutoff, filter and channel count
  with runs of every length, edge, layout and order from the first call
  ([design](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/v0.2.0/docs/design.md#frame-runs-threading-and-sharing)). On macOS the first
  `dsd2pcm_frames_convert` call on a handle still allocated once (64 bytes: std's `Mutex`
  there boxes its pthread mutex on first use); `dsd2pcm_frames_new` now takes the lock once,
  and the C library's allocation test passes on aarch64 macOS.

## 0.1.2 - 2026-11-23

This release contains security fixes; upgrading is recommended. Versions 0.1.0 and 0.1.1 are
yanked from crates.io.

### Added

- Testing for long-lived processes: a soak test (thousands of conversions in one process,
  live heap, RSS and threads checked flat), a C create-convert-free leak loop under ASan
  and LSan, and Miri, ThreadSanitizer and valgrind runs ([testing](docs/testing.md)).
- Docs: checked against the code and the 0.1.1 release (commands, file names, versions);
  a security policy (`SECURITY.md`); the design decisions with their reasons
  ([design](docs/design.md)); speed on GitHub-hosted aarch64 Linux and macOS runners; CI
  checks for links, the README Quick start and version drift.

### Changed

- x86_64 without AVX2 (e.g. Celeron and Pentium J and N series of NAS units): the `sse2`
  level now runs there too, at 1.09x to 1.34x the speed of scarletbook-pcm 0.7.0's path for
  CPUs without AVX2 on runs of frames and whole files (1.03x to 1.27x one frame per call),
  where the generic level ran at 0.84x to 1.17x ([performance](docs/performance.md)).
  Output bytes unchanged.
- C library: built without FLAC reading (unreachable from C); the archives now contain no
  third-party code.
- Command line: `--help` prints the usage to standard output and exits with status 0 (it
  exited with 2); the usage explains `--single-thread`.
- Output files (`convert_file`, `convert_file_with`, `dsd2pcm_convert_file` and the tool):
  the output is written to `.dsd2pcm-PID-N.tmp` in the output's directory and renamed into
  place. A SIGKILL or power loss may leave that file behind; it is safe to delete.
- A symbolic link at the output path is replaced, not followed.
- A replaced file keeps its permission bits, but not its owner, ACLs or extended
  attributes.
- These outputs are now refused: a directory or a path ending in a slash; a device, FIFO or
  socket (including `/dev/null`); an existing file that is not writable; an output whose
  directory is not writable; a hard link to the input (Unix).
- The command-line tool exits with 130 on SIGINT and 143 on SIGTERM and leaves no file.
- The FLAC reader allows 4096 metadata blocks including STREAMINFO (4097 before).
- New dependency of the command-line tool: `signal-hook`.

### Fixed

- DSF input whose sample count is not a multiple of 8: the padding bits of the last byte
  convert as silence (the reader delivers them as 0x69's bits); before, zero padding gave a
  click in each channel's last few output samples ([user guide](docs/user-guide.md#output)).
- Readers: opening a DFF, WAV or FLAC file with many small chunks takes time linear in its
  size with any buffered reader; DFF and WAV files may have at most 4096 chunks before the
  audio data (and DFF 4096 property chunks), as FLAC already had for metadata blocks.
- Output files: `convert_file`, `convert_file_with`, `dsd2pcm_convert_file` and the tool
  check the input and options before writing, write to a temporary file next to the output
  and rename it into place only on success, so a failed or cancelled conversion leaves an
  existing output as it was and never leaves a partial WAV; an output that is a hard link to
  the input is refused on Unix, as the same path and symbolic links already were. The tool
  also stops cleanly on Ctrl-C or SIGTERM (Ctrl-Break on Windows): it removes the
  temporary file and exits with 130 or 143.
- `WavWriter::write_raw` refuses data past the 4 GiB RIFF limit when it is written, not
  only at `finish`.
- C interface: a struct from a caller built against an older header is read for its
  `struct_size` bytes only, with the missing fields taken as 0, and the 0.1.0 sizes are
  fixed per target layout (64-bit, i686, other 32-bit), so fields can be appended later
  without refusing old callers. No change in behaviour today.
- Docs: C interface rules (C99, alignment of zero-length buffers, 32-bit struct sizes, error
  messages); identical output on x86 assumes SSE2 floating point.
- 32-bit targets: an output count past 2^32 samples per channel no longer panics in
  `dsd_to_pcm_with`.
- Testing: the sanitizer soak run no longer fails on its short warm-up.
- Release checks: a pipeline check could pass or fail wrongly when its reader stopped early.

## 0.1.1 - 2026-11-23

Faster, same output: every output byte is unchanged from 0.1.0 at every SIMD level.

- Speed (x86_64 with AVX2 and FMA): passes run in four lanes of output runs, the first stage
  reads two outputs per lookup from byte tables that fit in the L1 cache, and a
  `frames::Converter` reuses first-stage values between calls when the input bytes are the
  same. One-frame-per-call conversion is now ahead of scarletbook-pcm 0.7.0 on the measured
  Intel P- and E-cores and on Zen 2 ([performance](docs/performance.md)).
- 32-bit x86: a new SIMD level, `sse2` (`DSD2PCM_SIMD=sse2`), picked on CPUs without AVX2
  such as Atom: 1.1x to 1.3x the speed of scarletbook-pcm 0.7.0 where the generic level ran
  at 0.9x to 1.0x.
- Releases: the macOS tool and C library are signed (Developer ID, hardened runtime) and
  notarised. Windows builds are still not code-signed.
- Docs: README in the DSD Toolbox layout; usage and development notes in `docs/`.

## 0.1.0 - 2026-11-23

First release.

- DSD64 to 24-bit PCM at 88.2, 176.4 and 352.8 kHz with three cutoffs, sample-identical to
  scarletbook-pcm 0.7.0 on every CPU and SIMD level; multithreaded whole-file conversion.
- `dsd2pcm::frames`: conversion of runs of SACD frames with neighbouring frames, with
  scarletbook-pcm 0.7.0's interface.
- Opt-in `Filter::Pysacd` (`--filter pysacd`): pysacd's three-stage filter, bit-exact to its
  reference build on every CPU, with dither seeded per SACD frame.
- Reading DSF, DSDIFF, WAV (including `data` size 0 or 0xFFFFFFFF as "to the end") and FLAC;
  writing DSF, DSDIFF and WAV (`WAVE_FORMAT_EXTENSIBLE` above 16 bits or 2 channels).
- Progress and cancel hooks; `Error::Cancelled`.
- A C interface (`libdsd2pcm`, ABI 1), shipped as release archives with a pkg-config file.
- The `dsd2pcm` command-line tool.

