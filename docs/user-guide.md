[dsd2pcm-rs](../README.md) › [Documentation](README.md) › User guide

# User guide

How to convert DSD to PCM with the `dsd2pcm` tool or the `dsd2pcm` crate: the formats it
reads and writes, the choices of rate, filter and gain, how it writes its output files, and
what to do when a conversion fails. Every option is listed in [options.md](options.md).

- **Quality first.** The default filter, `precise`, has 150 dB or more of stopband wherever
  ultrasonic content folds into the audio band. With a very quiet DSD64 source it measures a
  SINAD of 142 to 145 dB, limited by the source and the 24-bit output, and every tone that folds into the
  audio band is rejected by 151 dB or more
  ([PCM quality](pcm-quality.md#the-precise-filter)). It takes 1.3 to 1.9 times the
  CPU time of scarletbook-pcm 0.7.0 on an Intel Core i9-13900H
  ([performance](performance.md)).
- **`fast` for lower CPU, at lower quality.** `--filter fast` is scarletbook-pcm 0.7.0's
  filter and byte-identical to it. On x86-64 it runs at 1.11 to 1.25 times scarletbook-pcm's
  speed (Intel Core i9-13900H); on aarch64 with `neon` it runs at 1.77 to 2.29 times
  scarletbook-pcm's speed on Linux (`ubuntu-24.04-arm`, indicative) and 1.46 to 2.03 times on
  macOS (Apple M1, indicative) ([performance](performance.md#aarch64-neon-level-github-hosted-runners-indicative)).
  Its stopband limits SINAD to
  122 dB (116 dB with `wide`) with the same quiet source, and alias rejection to 111 to 115 dB.
- **Deterministic.** Within a release, the same input and settings give the same bytes on
  every CPU and SIMD level (with SSE2 floating point on x86). Output may change between
  releases when measured quality improves; each change is in the [changelog](../CHANGELOG.md)
  with its measured effect ([release quality comparison](quality/README.md)).

## Convert a file

`dsd2pcm` converts one DSF or DFF file (DSD64, DSD128 or DSD256) to a 24-bit WAV file, by default at
176.4 kHz with the 40 kHz filter, on all cores. With the tool on the `PATH` (`cargo install
dsd2pcm-cli`, or the release archive of the [Quick start](../README.md#quick-start)):

<!-- docs-run: image=fedora-net setup="printf 'DSD \x1c\x00\x00\x00\x00\x00\x00\x00\x5c\x20\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00fmt \x34\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x02\x00\x00\x00\x02\x00\x00\x00\x00\x11\x2b\x00\x01\x00\x00\x00\x00\x80\x00\x00\x00\x00\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00data\x0c\x20\x00\x00\x00\x00\x00\x00' > '01 - Track.dsf' && head -c 8192 /dev/zero | tr '\000' i >> '01 - Track.dsf' && curl -fsSLO https://github.com/dsd-toolbox/dsd2pcm-rs/releases/download/v0.3.5/dsd2pcm-0.3.5-x86_64-linux.tar.gz && tar xzf dsd2pcm-0.3.5-x86_64-linux.tar.gz && mkdir -p .local/bin && cp dsd2pcm-0.3.5-x86_64-linux/dsd2pcm .local/bin/" expect="Hz -> 176400 Hz, .*clipped samples: 0" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.wav"
```

It prints the input and output rates, the length of the audio, the time taken and the
number of clipped samples, in all and per channel:

```text
2822400 Hz -> 176400 Hz, 2.00 s of audio in 0.02 s (91.4x real time), clipped samples: 0 [0, 0]
```

## Choose the rate and the filter

The output is 24-bit PCM (or [32-bit float](#32-bit-float)) at 44.1, 88.2, 176.4 or 352.8 kHz (`--rate`), through one of three
linear-phase filters (`--cutoff`):

| `--cutoff` | Passband | Stopband from | Rates |
|---|---|---|---|
| `40` (default) | 40 kHz | 48 kHz | 88.2 kHz and above |
| `30` | 30 kHz | 36 kHz | 88.2 kHz and above |
| `wide` | 80 kHz | 88.2 kHz (176.4 kHz), 96 kHz (352.8 kHz) | 176.4 and 352.8 kHz |

44.1 kHz (`--rate 44100`) is for a player that takes no more than 48 kHz, such as some network
speakers. It has one response, flat to 20 kHz, and the `precise` filter only: leave `--cutoff` and
`--filter` out ([figures](pcm-quality.md#441-khz-output)). Use a higher rate if the player takes one.

For example, 88.2 kHz with the 30 kHz filter, 3 dB quieter:

<!-- docs-run: image=fedora-net expect="Hz -> 88200 Hz, .*clipped samples: 0" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.wav" --rate 88200 --cutoff 30 --gain -3
```

The filter itself is chosen with `--filter`:

| `--filter` | What it is | Quality | CPU time |
|---|---|---|---|
| `precise` (default) | Exact integer filter with at least 150 dB of stopband wherever ultrasonic content would fold into the passband | SINAD 142 to 145 dB with a very quiet DSD64 source, limited by the source and the 24-bit output | 1.3 to 1.9 times scarletbook-pcm 0.7.0's (Intel Core i9-13900H) |
| `fast` | scarletbook-pcm 0.7.0's filter, byte-identical with it; the default up to 0.1.2 | About 110 dB of stopband: SINAD 122 dB with the same source (116 dB with `wide`) | Lower: 1.11 to 1.25 times scarletbook-pcm's speed (Intel Core i9-13900H) |
| `pysacd` | pysacd's filter and dithered quantiser, computed in `f64`; 88.2 and 176.4 kHz only | See [PCM quality](pcm-quality.md#comparisons) | – |

`precise` is `Filter::Precise` in Rust and `DSD2PCM_FILTER_PRECISE` in C; `--filter
default`, `Filter::default()` and `DSD2PCM_FILTER_DEFAULT` (0) name it too. `fast` is
`Filter::Fast` and `DSD2PCM_FILTER_FAST` (3). The two share the cutoffs, rates, exact
integer arithmetic, centring and rounding; `precise` has about half the passband ripple.
On the real discs measured, the recording's own noise set the floor with either filter,
and `precise` lowered it by 1.1 dB in the quietest second; the difference shows most with sources quieter
than `fast`'s -128 dBFS floor, and in measurements
([PCM quality](pcm-quality.md#the-precise-filter), [performance](performance.md)). Use
`fast` for lower CPU time, or for output byte-identical with scarletbook-pcm 0.7.0 or with
dsd2pcm 0.1.x's default.

`--filter pysacd` (`Filter::Pysacd` in `PcmOptions` and `frames::PcmConfig`) uses pysacd's
filter instead: three Kaiser-windowed FIR stages and a TPDF-dithered quantiser, with
pysacd's response, computed in `f64` (pysacd computes in `f32`; `f64` measures 0.7 dB more
SINAD at 88.2 kHz), the same bytes on every CPU and SIMD level; 88.2 and 176.4 kHz only,
with a fixed response (leave `--cutoff` at the default). [design.md](design.md) gives the
reasons for each filter.

## Gain and clipping

The default gain, 0 dB, puts the SACD reference level at -6 dBFS and the loudest peak the
standard allows (+3.1 dB SACD) at -2.9 dBFS, so a recording within the standard converts
without clipping. Some recordings are mastered louder. Above about +6 dB SACD the samples
pass full scale: they are clamped there and counted, and the tool prints a warning. Other
converters may lower the level by 6 dB instead, so their files of the same recording can be
quieter and free of clipping.

If the tool warns, convert again with `--gain -3`; if it still warns, with `--gain -6`:

- Use one gain for all tracks of an album, or their loudness changes against each other.
- 6 dB costs one of the 24 bits. That is far below a DSD64 recording's own noise
  ([levels and headroom](pcm-quality.md#levels-and-headroom)).
- Leave the gain at 0 dB when nothing clips. A gain above 0 dB uses the headroom up.

In Rust the option is `PcmOptions::gain_db`, in C `gain_db`; both report the clipped samples per channel.

## 32-bit float

`--bits 32f` writes a WAV file of 32-bit float samples instead of 24-bit integers:

<!-- docs-run: skip="the option is newer than the released 0.3.5 that these commands run with" -->
```sh
dsd2pcm --bits 32f "01 - Track.dsf" "01 - Track.wav"
```

The samples are the filter's own: not rounded to 24 bits, not dithered, and nothing above full
scale (1.0) is cut, so the tool counts no clipped samples; a later volume control or an editor
can bring such peaks back below full scale. With a very quiet source the measured SINAD is 1.6 to 4.2 dB
higher at DSD64 and 7 to 10 dB higher at DSD128 and DSD256
([figures](pcm-quality.md#24-bits-against-32-bit-float)). The file is a third larger. For
listening 24 bits are enough: their rounding is far below the noise of a recording. Use 32-bit
float when the file is processed further or measured. FLAC has no float samples, so
`--bits 32f` with FLAC output is refused.

In Rust, `OutputOptions::bits` set to `OutputBits::F32` does the same. The C library writes 24
bits only.

## Output

Within a release, the output is deterministic: every sample of `precise` and `fast` is an
exact integer computation, and `pysacd` computes in `f64` in a fixed order without fused
multiply-adds, so the same input and settings give the same bytes on every CPU, SIMD level
and build profile. With `fast` the samples are identical to those of
scarletbook-pcm 0.7.0 for the same rate, cutoff and gain; the tests compare the two on
synthetic and real input. Between releases the output may change when measured quality
improves; the [changelog](../CHANGELOG.md) lists every such change with its measured
effect.
On x86 this assumes SSE2 floating point, as on x86_64 and Rust's i686 targets (the release
builds); targets that use the x87 unit (i586 and older) are not covered.
With the precise and fast filters the DSD idle pattern (0x69) converts to exact zeros; the pysacd filter's dither leaves ±1 LSB. On x86 the filters use AVX2 and FMA
when the CPU has them, chosen at run time, with the same output; the environment variable
`DSD2PCM_SIMD` (`generic`, `neon` on aarch64, `sse2` on x86 and x86_64, `avx2` or `avx2fma`) caps the level.
`dsd2pcm --version` prints the version and the level in use (`simd: avx2fma`); put both lines in a bug report.

One intended difference: a DSF file whose sample count is not a multiple of 8 ends in a
byte with padding bits past the last sample, usually zeros. The reader delivers those bits
as the idle pattern 0x69's bits at the same positions, so the padding converts as silence
rather than as a step of up to -7 dBFS. With `fast` the output is identical to scarletbook-pcm 0.7.0
given the same masked bytes. It differs from a conversion of the raw bytes only for such
files whose padding is not already 0x69's bits, and only in each channel's last K output
samples, with K at most `ceil(context_bytes / k) + 1` (`k` input bytes per output sample):

| Filter | Rate | Cutoff | K at most |
|---|---|---|---|
| fast | 88.2 kHz | 30 / 40 | 46 / 36 |
| fast | 176.4 kHz | 30 / 40 / wide | 91 / 71 / 62 |
| fast | 352.8 kHz | 30 / 40 / wide | 196 / 156 / 67 |
| precise | 88.2 kHz | 30 / 40 | 83 / 64 |
| precise | 176.4 kHz | 30 / 40 / wide | 164 / 126 / 113 |
| precise | 352.8 kHz | 30 / 40 / wide | 350 / 274 / 119 |
| pysacd | 88.2 kHz | 40 | 55 |
| pysacd | 176.4 kHz | 40 | 27 |

## FLAC output

The tool writes 24-bit FLAC, from 0.3.3 on in the release archives and with `cargo install dsd2pcm-cli` too:

<!-- docs-run: checkout=1 image=fedora-net group=flac-output timeout=3600 setup="dnf -y -q --setopt=install_weak_deps=False install gcc git-core python3 && .github/scripts/rust-setup.sh 1.100.0 && ~/.cargo/bin/cargo install --locked --path crates/dsd2pcm-cli --root ~/.local && python3 -I .github/scripts/make-test-dsf.py --music 2 2 '01 - Track.dsf'" expect="Hz -> 176400 Hz" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.flac"                    # the name chooses FLAC
dsd2pcm --format flac --compression 5 "01 - Track.dsf" out.flac # or say so
```

The samples are the same as the WAV's: `flac -d` of the result equals the WAV data. The
channel mask is stored as the tag `WAVEFORMATEXTENSIBLE_CHANNEL_MASK`, as the `flac` tool does.
`--compression 0` to `8` trades speed for size (default 8, the smallest files); it does not change the audio.
FLAC output is always 24-bit: `--bits 32f` and `--bits 16` are refused. A build without the feature `flac-encode`
refuses `--format flac` and a name ending in `.flac` with exit status 2 and writes nothing.
The interruption and no-clobber rules of [output files](#output-files-and-interruptions) hold.

## Salvage mode

By default damaged DSF and DFF input is refused with a clear error. `--salvage` on the command
line, `PcmOptions::salvage` (`with_salvage`) in Rust and `dsd2pcm_file_options.salvage` in C
convert as much of it as possible instead, for when most of a track is better than nothing:

- a file that ends early is converted up to its last complete block;
- a stretch in the middle that cannot be read (an I/O error) becomes silence of the same
  length, so the timing and the track length stay right;
- the damage is never hidden: `Report::gaps` lists every gap (`Gap`: position and length in input
  samples per channel, and a `GapReason`), the command-line tool prints them with a warning
  on standard error and exits with status 3 (converted, with damage) rather than 0, and the C
  call returns `DSD2PCM_SALVAGED`.

The headers must be intact: a file whose header is damaged, or that holds not one complete block,
is still refused. The bounds on memory and work are those of normal reading, and a file with
more than 65,536 damaged stretches is refused. The undamaged parts convert to the same bytes as in
a normal conversion, apart from the filter's ramp-in around each gap. With the library's readers,
`DsfReader::new_salvage` and `DffReader::new_salvage` do the same and `DsdRead::gaps` lists the gaps.

## Output files and interruptions

`convert_file` and `convert_file_with` (and the `dsd2pcm` tool) check the input, its rate,
the options, the output size and the output path before writing. They refuse an output that
is the input (by path, symbolic link or, on Unix, hard link), a directory or a path ending
in a separator, an existing device, FIFO or socket, an existing file that is not writable,
a directory that cannot be written, and an existing DSF or DFF file, recognised by its first
four bytes whatever its name. The tool also refuses every output name that ends in `.dsf` or
`.dff` (any case), with and without `--format`; the library and the C library do not judge the
name of a new file. The WAV goes to a temporary file
`.dsd2pcm-XXXXXX.tmp` (created by `tempfile`) in the output's directory, which is renamed over the output only on
success and given the permissions of the file it replaces (not its owner, ACLs or extended
attributes). On any error or cancel an existing output is left as it was and no partial
file remains. A symbolic link at the output path is replaced, not followed, unless it points to a DSF or DFF file, which is refused.

`convert_file_to` takes `OutputOptions` as well; with `no_clobber` set, anything at the
output path is refused with `Error::Io` of kind `AlreadyExists`, before converting and again
when the result is put in place, which never replaces a file that appeared meanwhile
([design](design.md#output-files)).

The `dsd2pcm` tool treats Ctrl-C, SIGINT and SIGTERM (on Windows Ctrl-C and Ctrl-Break) as a
cancel: an interrupted conversion leaves no file and an existing output as it was, and the
tool exits with status 130 (SIGINT) or 143 (SIGTERM); a second signal ends it at once. If the
process is killed outright (SIGKILL, a crash, power loss), a hidden `.dsd2pcm-XXXXXX.tmp` file
may remain next to the output; it is safe to delete. The library installs no signal handlers.

## Formats

- Reads DSF and DFF (DSDIFF, uncompressed; DST-compressed files are rejected with a clear
  error) at DSD64 to DSD1024, WAV and RF64 (16/24/32-bit integer, 32/64-bit float), AIFF and
  AIFF-C (1 to 6 channels; 8 to 32-bit big-endian integer, `sowt` little-endian integer,
  `fl32`/`fl64` IEEE float), and FLAC
  (8/12/16/20/24-bit, 1 to 6 channels, optionally after an ID3v2 tag). A WAV
  `data` size left at 0 or 0xFFFFFFFF (streaming writers, some encoders past 4 GiB) reads
  to the end of the file; if other chunks follow it, the file is rejected. FLAC and WAV of
  the same samples read identically. FLAC reading is the cargo feature `flac` (on by
  default; `--no-default-features` builds without it and its dependency, `claxon`).
  The library also provides random-access channel/bit reading of DSF and DFF (`file::DsdFile`),
  an ID3v2.2/2.3/2.4 text-frame reader and minimal v2.4 writer (`id3`), a deterministic
  requantiser (`quantize::Quantizer`, 16-bit TPDF and 24-bit rounded), and open `PcmRead` and
  `DsdWrite` traits.
- Writes DSF, DFF, WAV (including RF64 via `WavOptions::with_rf64` and plain headers via
  `HeaderStyle::Plain`) and AIFF (16, 24 or 32-bit big-endian integer). WAV files with more
  than 16 bits, float samples or more than two channels use `WAVE_FORMAT_EXTENSIBLE` with the
  channel mask of the channel count (SACD order: FL FR FC LFE BL BR), or one given to
  `WavOptions::with_mask` (`WavWriter::with_channel_mask`). `convert_file` and the CLI turn
  RF64 on automatically when a WAV output passes 4 GiB.
- Channel layouts: `DsdRead::channel_mask` gives the speakers a DSD file declares: the DSF
  channel type (specification 1.01: 1 mono C, 2 FL FR, 3 FL FR C, 4 FL FR BL BR, 5 FL FR C
  LFE, 6 FL FR C BL BR, 7 FL FR C LFE BL BR) when it matches the channel count, or the
  DSDIFF `CHNL` IDs (`SLFT`/`MLFT`, `SRGT`/`MRGT`, `C`, `LFE`, `LS`, `RS`) when each is a
  speaker, none twice, in WAV's channel order; otherwise none (numbered IDs such as `C000`,
  an order WAV cannot express). `WavReader::channel_mask` and `FlacReader::channel_mask`
  (also `PcmRead::channel_mask`) give the mask a file declares: `dwChannelMask`, or the
  `WAVEFORMATEXTENSIBLE_CHANNEL_MASK` Vorbis comment. `DsfWriter::set_channel_mask` sets the
  DSF type from a mask (the type of the count when no type has that mask). A DSD to WAV
  conversion writes the input's layout as the WAV channel mask (since 0.2), or the mask of
  the channel count when the input declares none.
- Converts DSD64, DSD128 and DSD256 to PCM (DSD128 and DSD256 with the precise filter at every
  cutoff). The command-line tool converts DSF and DFF only; WAV and FLAC
  input is read by the library.

## Use the library

`dsd2pcm::convert_file` converts a DSF or DFF file to a WAV file with `PcmOptions` (rate,
cutoff, filter, gain, threads), the same conversion as the tool. Build the options with
`PcmOptions::new(rate)` and its `with_*` methods, or set fields on that value:

```rust
use dsd2pcm::{Cutoff, PcmOptions, PcmRate, Threads};
use std::num::NonZeroUsize;

let opts = PcmOptions::new(PcmRate::Hz176400)
    .with_cutoff(Cutoff::Low)
    .with_threads(Threads::Count(NonZeroUsize::new(4).unwrap()));
```

`Threads` is `All` (the default: every core), `Single` (the calling thread) or `Count(n)`
(at most n threads, for a program that runs several conversions or must leave cores
free). The output bytes are the same with every setting.

`dsd2pcm::frames::Converter` converts SACD frames (channels interleaved byte by byte, 4704
bytes per channel per frame) a run at a time, with the frames before and after the run as
context, into interleaved 24-bit PCM, with clip counts per frame. Its interface is that of
scarletbook-pcm 0.7.0's `Converter::convert`, and with `Filter::Fast` so are its output
bytes; any run with its
neighbours gives the bytes of that run in a whole-area conversion. One converter per
thread; it sizes its buffers when it is made, so a call that succeeds allocates nothing,
whatever the run. `PcmOut::F32` and `PcmOut::F64` give floating-point samples instead, as
below.

`dsd2pcm::convert::dsd_to_f32` and `dsd_to_f64` convert a DSF or DFF reader at any supported
DSD rate and hand a player blocks of interleaved samples, with no file and no integers in
between: full scale at 1.0, no dither, nothing clamped.

To start inside a track (seeking, or a range of a stream), set `PcmOptions::start` to the first
output sample wanted: the samples are those of the whole conversion from there on, bit for bit, and
the input before them is skipped. `convert::output_samples` gives the exact number of output samples
before the conversion starts, for a length header. Both work at every DSD rate and output rate with
`precise` and `fast`; `pysacd` converts from the start only.

`convert_file_with`, `convert_file_to` and `dsd_to_pcm_with` take a `progress: &mut impl
prodash::Progress` and a `cancel: &AtomicBool` (the old `dsd64_to_pcm` and `dsd64_to_pcm_with`
names remain as deprecated aliases). Progress is initialised with the total output samples per
channel and updated before the first block and after each block on the calling thread; worker
threads update its shared counter (`Count::counter`). Setting the cancel flag stops the
conversion with `Error::Cancelled` at the next block boundary. Pass
`&mut dsd2pcm::prodash::progress::Discard` and `&AtomicBool::new(false)` for none, or use
`progress::FnProgress` to wrap a callback.

Errors: `Error::Format`, `Error::Unsupported` and `Error::InvalidArgument` carry a kind to
match on and a message for people (`FormatErrorKind`, `UnsupportedKind`, `ArgumentKind`;
`kind()` and `message()`), for example to tell a file cut short
(`FormatErrorKind::Truncated`) from one that is not audio at all
(`FormatErrorKind::NotRecognised`). `Error::format`, `Error::unsupported` and `Error::invalid`
are public so custom readers and writers can construct them. `Error`, the kinds, `Input`,
`id3::Frame` and most structs are
`#[non_exhaustive]`: match with a wildcard arm and build the structs with their
constructors, so that later versions can add to them.

From 0.2.0, default release build settings keep the crate's speed; for 0.1.2 see
[options.md](options.md#build-settings-for-consumers). The API reference is on
[docs.rs](https://docs.rs/dsd2pcm); the C library is described in [c-api.md](c-api.md).

## Windows

The tool is built for Windows 10 and later, x86_64, and tested on Windows Server 2025. It runs from PowerShell or Windows Terminal. The
[Quick start](../README.md#windows) downloads and runs it in one folder.

### Install

Unzip the release archive to a folder of your choice, for example `C:\Tools`:

<!-- docs-run: skip="Windows" -->
```powershell
Expand-Archive dsd2pcm-0.3.5-x86_64-windows.zip -DestinationPath C:\Tools
```

To run it as `dsd2pcm` from any folder, add its folder to your user `PATH` (no
administrator rights needed), then open a new PowerShell window:

<!-- docs-run: skip="Windows" -->
```powershell
[Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";C:\Tools\dsd2pcm-0.3.5-x86_64-windows", "User")
```

Each release unzips to a folder named after its version; after an update, change the `PATH`
entry to the new folder (**Settings**, **System**, **About**, **Advanced system settings**,
**Environment Variables**). `dsd2pcm.exe` is not code-signed. Windows may show a
[Microsoft Defender SmartScreen](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/)
warning for a file downloaded with a web browser.

### File names with spaces

Put each file name with spaces in quotes. In double quotes PowerShell expands `$` and the
backtick, so a name that contains either goes in single quotes:

<!-- docs-run: skip="Windows" -->
```powershell
dsd2pcm "01 - Track.dsf" "01 - Track.wav"
dsd2pcm 'Live at $Venue.dsf' 'Live at $Venue.wav'
```

To run the tool by a quoted path, put the call operator `&` first:

<!-- docs-run: skip="Windows" -->
```powershell
& "C:\Tools\dsd2pcm-0.3.5-x86_64-windows\dsd2pcm.exe" "01 - Track.dsf" "01 - Track.wav"
```

Tab completion adds the quotes, and the `&`, by itself.

### Double-click and drag-and-drop

`dsd2pcm.exe` is a command-line tool, not a window application. Explorer gives a
double-clicked console program a console window of its own, which closes when the program
ends. Started that way with no arguments, the tool (from 0.2.0) prints this and waits for
Enter before the window closes:

```text
dsd2pcm is a command-line tool. Open PowerShell or Terminal, then run: dsd2pcm IN.dsf OUT.wav (dsd2pcm --help for options).

Press Enter to close this window.
```

Dropping files onto `dsd2pcm.exe` does not convert them. The tool needs an input and an
output name; Explorer passes only the files dropped, in an order you do not choose, and the
window closes as soon as the tool ends, before its message can be read. Run it from
PowerShell instead.

### The C library

The C library for Windows is a separate archive, `libdsd2pcm-0.3.5-x86_64-windows.zip` for
MSVC (and, from 0.2.0, an archive for MinGW-w64 gcc): see
[C interface](c-api.md#binary-releases).

## Limits

Limits of this version: DSD64, DSD128 and DSD256 input for PCM output (above DSD64 only with
`--filter precise`); WAV output of any size (a WAV
over 4 GiB is written as RF64, which most current audio software reads).

Refused, with an error and no output: DSD512, DSD1024, and DSD of the 48 kHz family (3.072 MHz and
its multiples). The library can read such files, but does not convert them to PCM, and this is not planned.

## Troubleshooting

| Message | Cause |
|---|---|
| `unsupported: input is PCM, not DSD` | The input is a WAV or FLAC file: the tool converts DSF and DFF only. |
| `invalid argument: the wide filter is not available at 88.2 kHz` | `--cutoff wide` needs `--rate 176400` or `--rate 352800`. |
| `invalid argument: 44.1 kHz output has the precise filter only` | `--rate 44100` works with `--filter precise` (the default). |
| `invalid argument: 44.1 kHz output has a fixed response (passband to 20 kHz): leave the cutoff at the default` | Leave `--cutoff` out with `--rate 44100`. |
| `invalid argument: the pysacd filter has 88.2 and 176.4 kHz only` | `--filter pysacd` needs `--rate 88200` or `--rate 176400`. |
| `invalid argument: gain 30 dB is outside -120 to +24 dB` | `--gain` takes -120 to +24. |
| `unsupported: PCM output from 22579200 Hz DSD (44.1 kHz-family DSD64, DSD128 and DSD256 only; DSD512, DSD1024 and 48 kHz-family DSD are refused)` | The input is DSD512 or DSD1024, or a 48 kHz-family file (3 072 000, 6 144 000 or 12 288 000 Hz): the files are read, but only 44.1 kHz-family DSD64, DSD128 and DSD256 convert. |
| `unsupported: only the precise filter converts DSD128 and DSD256` | `--filter fast` needs DSD64 input; use `--filter precise` (the default). |
| `unsupported: the pysacd filter converts DSD64 only` | Use `--filter precise`, or DSD64 input. |
| `unsupported: DST-compressed DSDIFF; decompress it first` | The DFF file is DST-compressed; decompress it to plain DFF or DSF first. |
| `...: output is the input file. The usual cause is a wildcard ...` | The output path names the input file (also through a link); the tool exits with status 2 and shows the command for a folder. |
| `invalid argument: output path names a directory, not a file` | Give a file name, not a folder. |

A non-zero clipped count means that the recording is too loud for the gain:
see [Gain and clipping](#gain-and-clipping).

## See also

- [Options](options.md): every command-line option and its default
- [C interface](c-api.md): the C library
- [Design](design.md): the decisions behind the filters and the output
- [Performance](performance.md): speed of `precise` and `fast` against scarletbook-pcm 0.7.0

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
