[dsd2pcm-rs](../README.md) › [Documentation](README.md) › User guide

# User guide

How to convert DSD files (DSF, DFF) to WAV or FLAC files with the `dsd2pcm` tool. The first
part is all a listener needs. Every option is listed in [options](options.md).

## Convert your music

1. **Get the tool.** Open the
   [latest release](https://github.com/dsd-toolbox/dsd2pcm-rs/releases/latest), download the
   file for your system and unpack it. The steps are under
   [Windows](#first-conversion-on-windows), [macOS](#first-conversion-on-macos) and
   [Install](#install). With Rust 1.85 or later, `cargo install dsd2pcm-cli` does the same.
2. **Convert one file.** Go to the folder with your files first (`cd "My Music/Album One"`, with
   your own folder). The name of the output chooses the format: `.flac` gives FLAC, every other
   name gives WAV, so type the ending with care.

   <!-- docs-run: checkout=1 image=fedora-net group=flac-output timeout=3600 setup="dnf -y -q --setopt=install_weak_deps=False install gcc git-core python3 && .github/scripts/rust-setup.sh 1.100.0 && ~/.cargo/bin/cargo install --locked --path crates/dsd2pcm-cli --root ~/.local && python3 -I .github/scripts/make-test-dsf.py --music 2 2 '01 - Track.dsf'" expect="Hz -> 176400 Hz" -->
   ```sh
   dsd2pcm "01 - Track.dsf" "01 - Track.flac"
   ```

   *You should see* one line like this, and the new file beside the old one:

   ```text
   2822400 Hz -> 176400 Hz, 4.01 s of audio in 0.06 s (62.4x real time), clipped samples: 0 [0, 0]
   ```

3. **Convert a whole folder.** The tool converts one file at a time. This loop runs it for
   every DSF file in the current folder; the new files appear beside the old ones, and an
   existing output file is overwritten. On Linux and macOS:

   <!-- docs-run: skip="needs a folder of DSF files; run with care, an existing output file is overwritten" -->
   <!-- docs-lint: ignore placeholder -- the loop variable stands for each file name in turn; nothing to type in its place -->
   ```sh
   for f in *.dsf; do dsd2pcm -- "$f" "${f%.dsf}.flac"; done
   ```

   On Windows, in PowerShell (not run by us):

   <!-- docs-run: skip="Windows" -->
   ```powershell
   Get-ChildItem *.dsf | ForEach-Object { dsd2pcm $_.FullName ($_.DirectoryName + "\" + $_.BaseName + ".flac") }
   ```

   Options go after the two names, for example `"${f%.dsf}.flac" --rate 88200`.


What to know:

- **FLAC or WAV.** Both hold the same 24-bit samples. A FLAC file is smaller. Add
  `--bits 32f` for a [32-bit float](#32-bit-float) WAV file.
- **Tags are copied from DSF to FLAC.** Since 0.3.4, a FLAC file made from a DSF file carries
  its title, artist, cover and other tags ([which ones](options.md#tags-in-flac-files)),
  unless you pass `--no-tags`. Tags in DFF files are not read, and WAV files carry no tags.
- **If your player refuses the file, add `--rate 88200`.** The default is 176.4 kHz, which
  not every player or DAC plays. `--rate 352800` is a higher choice. For a player that takes no
  more than 48 kHz, such as some network speakers, use `--rate 44100`.
- **Size.** One minute of stereo as WAV is about 16 MB at 44.1 kHz, 32 MB at 88.2 kHz, 64 MB at 176.4 kHz and
  127 MB at 352.8 kHz. The DSD64 file is about 42 MB for the same minute.
- **Leave the other options alone.** `--filter`, `--cutoff`, `--compression` and `--threads`
  have defaults that fit.
- **If the tool warns about clipping,** convert the album again with `--gain -3`
  ([Gain and clipping](#gain-and-clipping)).
- **If it fails,** find the message under [Troubleshooting](#troubleshooting).

## Install

The name of each release file starts with `dsd2pcm-` and the version and ends as the table
shows. Files that start with `libdsd2pcm-` are the [C library](c-api.md#binary-releases).

| System | The name ends in |
|---|---|
| Linux x86_64, glibc 2.17 or later | `-x86_64-linux.tar.gz` |
| Linux x86_64, any libc (static) | `-x86_64-linux-musl.tar.gz` |
| Linux aarch64, glibc 2.17 or later | `-aarch64-linux.tar.gz` |
| Linux aarch64, any libc (static) | `-aarch64-linux-musl.tar.gz` |
| Linux 32-bit x86 | `-i686-linux.tar.gz` |
| macOS 11 or later, Apple silicon | `-aarch64-macos.tar.gz` |
| macOS 11 or later, Intel | `-x86_64-macos.tar.gz` |
| Windows x64 | `-x86_64-windows.zip` |

Unpack the file. The folder inside holds the tool, `dsd2pcm` (`dsd2pcm.exe` on Windows). You
run it in a terminal: a window in which you type commands.

The `PATH` is the list of folders in which the system looks for a program when you type its
name. With the tool in one of those folders, you type `dsd2pcm`. Without that, you type where
it is, for example `./dsd2pcm-0.3.5-x86_64-linux/dsd2pcm`. The commands on this page use the
short form.

The macOS files of a release follow after the others, usually within hours; until they are
there, the release page says so. The macOS tool is signed with a Developer ID and notarised
by Apple. The Windows tool is not code-signed.

Check the install:

<!-- docs-run: skip="needs the tool on the PATH; the next block installs it and runs it" -->
```sh
dsd2pcm --version
```

*You should see* two lines: `dsd2pcm` with the version, and `simd:` with the instruction set
the tool uses on your processor, for example `simd: avx2fma`. Put both lines in a bug report.

## What the output line says

<!-- docs-run: image=fedora-net setup="printf 'DSD \x1c\x00\x00\x00\x00\x00\x00\x00\x5c\x20\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00fmt \x34\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x02\x00\x00\x00\x02\x00\x00\x00\x00\x11\x2b\x00\x01\x00\x00\x00\x00\x80\x00\x00\x00\x00\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00data\x0c\x20\x00\x00\x00\x00\x00\x00' > '01 - Track.dsf' && head -c 8192 /dev/zero | tr '\000' i >> '01 - Track.dsf' && curl -fsSLO https://github.com/dsd-toolbox/dsd2pcm-rs/releases/download/v0.3.5/dsd2pcm-0.3.5-x86_64-linux.tar.gz && tar xzf dsd2pcm-0.3.5-x86_64-linux.tar.gz && mkdir -p .local/bin && cp dsd2pcm-0.3.5-x86_64-linux/dsd2pcm .local/bin/" expect="Hz -> 176400 Hz, .*clipped samples: 0" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.wav"
```

```text
2822400 Hz -> 176400 Hz, 2.00 s of audio in 0.02 s (91.4x real time), clipped samples: 0 [0, 0]
```

The line gives the input and output rates, the length of the audio, the time taken, and the
number of clipped samples: the total, then one number for each channel. An existing output
file is overwritten, and only when the conversion succeeds. Add `-n` to stop that.

## Rate, cutoff and filter

The output is 24-bit PCM (or [32-bit float](#32-bit-float) WAV) at 44.1, 88.2, 176.4 or
352.8 kHz (`--rate`).

`--cutoff` sets how much of the range above 20 kHz the filter keeps. A DSD64 file holds
strong noise above the audio band; a lower cutoff removes more of it.

| `--cutoff` | Keeps up to | Removes from | Rates |
|---|---|---|---|
| `40` (default) | 40 kHz | 48 kHz | 88.2 kHz and above |
| `30` | 30 kHz | 36 kHz | 88.2 kHz and above |
| `wide` | 80 kHz | 88.2 kHz (at 176.4 kHz), 96 kHz (at 352.8 kHz) | 176.4 and 352.8 kHz |

44.1 kHz (`--rate 44100`) is for a player that takes no more than 48 kHz. It has one response,
flat to 20 kHz, and the `precise` filter only: leave `--cutoff` and `--filter` out
([figures](quality.md#441-khz-output)). Use a higher rate if the player takes one.


`--filter` chooses between quality and processor time.

| `--filter` | What it is | Input |
|---|---|---|
| `precise` (default) | Removes at least 150 dB of the noise above the audio band, at every rate and cutoff | DSD64, DSD128, DSD256 |
| `fast` | Not at 44.1 kHz. Takes about 0.55 times the processor time of `precise` on one core, and removes about 110 dB. The same bytes as scarletbook-pcm 0.7.0 | DSD64 |
| `pysacd` | For people who want the same filter response as the [pysacd](https://github.com/dsd-toolbox/pysacd) program gives. 88.2 and 176.4 kHz only; leave `--cutoff` at the default | DSD64 |


The measured figures of each filter, with their conditions, are on the
[quality](quality.md#measured-quality) page.

This command shows three options together. It is an example, not a recommendation:

<!-- docs-run: image=fedora-net expect="Hz -> 88200 Hz, .*clipped samples: 0" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.wav" --rate 88200 --cutoff 30 --gain -3
```

*You should see* a line that starts with `2822400 Hz -> 88200 Hz`.

## Gain and clipping

Full scale is the loudest value a PCM file can hold; dBFS counts down from it. With the
default gain of 0 dB, the SACD reference level becomes -6 dBFS. The loudest peak that the
SACD standard allows (+3.1 dB SACD) becomes -2.9 dBFS. So a recording within the standard
converts without clipping.

Some recordings are louder than the standard allows. A sample above full scale is clipped:
it is set to full scale, and counted. The tool then prints a warning like this one:

```text
dsd2pcm: warning: the recording is louder than full scale at this gain, and 7892 samples were clipped; convert it again with a lower gain, for example --gain -3
```

If the tool warns, convert again with `--gain -3`. If it still warns, use `--gain -6`. Use
one gain for all tracks of an album, so that the tracks keep their loudness against each
other.

## 32-bit float

`--bits 32f` writes a WAV file of 32-bit float samples instead of 24-bit integers:

<!-- docs-run: skip="the option is newer than the released 0.3.5 that these commands run with" -->
```sh
dsd2pcm --bits 32f "01 - Track.dsf" "01 - Track.wav"
```

The samples are the filter's own: not rounded to 24 bits, not dithered (also with
`--filter pysacd`), and nothing above full scale (1.0) is cut, so the tool counts no clipped
samples; a later volume control or an editor can bring such peaks back below full scale. With
a very quiet source the measured SINAD is 1.6 to 4.2 dB higher at DSD64 and 7 to 10 dB higher
at DSD128 and DSD256 ([figures](quality.md#24-bits-against-32-bit-float)). The file is a
third larger. For listening 24 bits are enough: their rounding is far below the noise of a
recording. Use 32-bit float when the file is processed further or measured. FLAC has no float
samples, so `--bits 32f` with FLAC output is refused (exit status 2).

In Rust, `OutputOptions::bits` set to `OutputBits::F32` does the same, in C `output_bits`
set to `DSD2PCM_BITS_F32` ([C interface](c-api.md#32-bit-float)).

## FLAC output

A FLAC file holds the 24-bit samples of the WAV file. Since 0.3.4, a FLAC file made from a
DSF file carries its title, artist, cover and other tags
([which ones](options.md#tags-in-flac-files)), unless `--no-tags` is given. Tags in DFF files
are not read, and WAV files carry no tags. A FLAC file with more than two channels also has
`WAVEFORMATEXTENSIBLE_CHANNEL_MASK` for the channel layout. `--compression 0` to `8` changes
the size and the time, not the audio; the default, 8, gives the smallest file. `--format flac`
chooses FLAC whatever the name of the output, except a name ending in `.dsf` or `.dff`.
`--bits 32f` is refused with FLAC output.

## Output

- **WAV, 24-bit or 32-bit float.** A WAV file larger than 4 GiB is written as RF64, the form
  of WAV for large files. Files with more than two channels carry the channel layout of the
  input.
- **The same bytes everywhere.** Within one release, the same input and options give the same
  bytes on every processor, with any number of threads. The bytes can change from one
  release to the next; the [changelog](../CHANGELOG.md) names each such change.
- **Silence stays silence.** With `precise` and `fast`, DSD silence converts to exact digital
  zero. The `pysacd` filter adds dither of ±1 LSB (except with `--bits 32f`).
- **Source files are protected.** Since 0.3.5, the tool refuses any output name that ends in
  `.dsf` or `.dff` (any case), with or without `--format`, and refuses an existing output that
  is a DSF or DFF file by its first four bytes or is the input file itself (exit status 2).
- **No half-written files.** The tool writes to a hidden file named `.dsd2pcm-XXXXXX.tmp`,
  with other characters in place of the Xs, beside the output, and renames it only when the
  conversion succeeded. After an error or Ctrl-C an existing output file is as it was. A
  symbolic link at the output path is replaced, not followed, unless it points to a DSF or
  DFF file, which is refused. If the process is killed or the power fails, such a hidden file
  can remain; it is safe to delete.

## Salvage mode

By default a damaged DSF or DFF file is refused with an error. `--salvage` converts as much
of it as possible:

- A file that ends early is converted up to its last complete block.
- A part in the middle that cannot be read becomes silence of the same length, so the
  timing and the length of the track stay right.
- The damage is never hidden. The tool lists every gap with a warning and ends with exit
  status 3.

The header of the file must be intact. A file with a damaged header is still refused.

## First conversion on Windows

The tool is built for 64-bit Windows. The release workflow tests it on Windows Server 2025;
Windows 10 and Windows 11 desktop systems are not tested by any job, and we have not walked
through these steps on a desktop ourselves.

1. Download the file whose name ends in `-x86_64-windows.zip` from the
   [latest release](https://github.com/dsd-toolbox/dsd2pcm-rs/releases/latest).
2. Unzip it into a folder of your choice, for example `C:\Tools`. The zip holds one folder;
   its name starts with `dsd2pcm-` and ends in `-x86_64-windows`. `dsd2pcm.exe` is in it.
3. Open PowerShell or Windows Terminal: press the Windows key, type `powershell`, press
   Enter.
4. Go to the folder with your DSF files with `cd` and the path of the folder in quotes.
5. Run the tool by its full path, with `&` in front because the path is in quotes. Type your
   own folder and file names:

   <!-- docs-run: skip="Windows" -->
   ```powershell
   cd "D:\Music\My Album"
   & "C:\Tools\dsd2pcm-0.3.5-x86_64-windows\dsd2pcm.exe" "01 - Track.dsf" "01 - Track.flac"
   ```

*You should see* one line that starts with `2822400 Hz -> 176400 Hz`, and the FLAC file in
the folder.

`dsd2pcm.exe` is not code-signed. Windows may show a
[Microsoft Defender SmartScreen](https://learn.microsoft.com/en-us/windows/security/operating-system-security/virus-and-threat-protection/microsoft-defender-smartscreen/)
warning for a file downloaded with a web browser.

### Put the tool on the PATH

To run the tool as `dsd2pcm` from any folder, add its folder to your `PATH`:

1. Open **Settings**, **System**, **About**, **Advanced system settings**, **Environment
   Variables**.
2. Under "User variables" select `Path`, then choose **Edit**, **New**.
3. Enter the folder that holds `dsd2pcm.exe`.
4. Open a new PowerShell window.

After an update the folder name is different: change the entry. If PowerShell says that
`dsd2pcm` is not recognised, the folder is not on the `PATH` yet, or the window was open
before you changed it.

### File names with spaces

Put each file name with spaces in quotes. A name that contains `$` or a backtick goes in
single quotes. If you double-click `dsd2pcm.exe`, it prints one line that tells you to open
PowerShell, and waits for Enter.

## First conversion on macOS

The release workflow unpacks these files on macOS, checks the signature and converts a test
file with them. We have not walked through these steps on a Mac by hand.

1. Download the file for your Mac from the
   [latest release](https://github.com/dsd-toolbox/dsd2pcm-rs/releases/latest): the name ends
   in `-aarch64-macos.tar.gz` for Apple silicon and in `-x86_64-macos.tar.gz` for Intel.
2. Open the Terminal app.
3. Go to the folder with the download, unpack it, and run the tool by its path. Type your
   own file names; the folder name holds the version you downloaded:

   <!-- docs-run: skip="macOS" -->
   ```sh
   cd ~/Downloads
   tar xzf dsd2pcm-0.3.5-aarch64-macos.tar.gz
   ./dsd2pcm-0.3.5-aarch64-macos/dsd2pcm "/path/to/01 - Track.dsf" "/path/to/01 - Track.flac"
   ```

*You should see* one line that starts with `2822400 Hz -> 176400 Hz`.

## Limits

- Input: DSF and DFF files with DSD64, DSD128 or DSD256 of the 44.1 kHz family. DSD128 and
  DSD256 convert with `--filter precise` only.
- Refused, with an error and no output: DSD512, DSD1024, DSD of the 48 kHz family
  (3.072 MHz and its multiples), and DFF files compressed with DST. This is not planned to
  change.
- Output: 24-bit PCM (default), or 32-bit float WAV with `--bits 32f`. FLAC is 24-bit only.
  `--bits 16` is refused.
- One input file for each run: for a folder, see [Convert your music](#convert-your-music).
- Tags: copied from DSF files into FLAC files unless `--no-tags` is given. DFF tags are not
  read, and WAV files carry no tags.

## Troubleshooting

| Message | Cause |
|---|---|
| `unsupported: input is PCM, not DSD` | The input is a WAV or FLAC file: the tool converts DSF and DFF only. |
| `invalid argument: the wide filter is not available at 88.2 kHz` | `--cutoff wide` needs `--rate 176400` or `--rate 352800`. |
| `invalid argument: the pysacd filter has 88.2 and 176.4 kHz only` | `--filter pysacd` needs `--rate 88200` or `--rate 176400`. |
| `invalid argument: 44.1 kHz output has the precise filter only` | `--rate 44100` works with `--filter precise` (the default). |
| `invalid argument: 44.1 kHz output has a fixed response (passband to 20 kHz): leave the cutoff at the default` | Leave `--cutoff` out with `--rate 44100`. |
| `invalid argument: gain 30 dB is outside -120 to +24 dB` | `--gain` takes -120 to +24. |
| `unsupported: PCM output from 22579200 Hz DSD (44.1 kHz-family DSD64, DSD128 and DSD256 only; DSD512, DSD1024 and 48 kHz-family DSD are refused)` | The input is DSD512 or DSD1024, or a 48 kHz-family file (3 072 000, 6 144 000 or 12 288 000 Hz): the files are read, but only 44.1 kHz-family DSD64, DSD128 and DSD256 convert. |
| `unsupported: only the precise filter converts DSD128 and DSD256` | `--filter fast` needs DSD64 input; use `--filter precise` (the default). |
| `unsupported: the pysacd filter converts DSD64 only` | Use `--filter precise`, or DSD64 input. |
| `unsupported: DST-compressed DSDIFF; decompress it first` | The DFF file is DST-compressed; decompress it to plain DFF or DSF first. |
| `...: output is the input file. The usual cause is a wildcard ...` | The output path names the input file (also through a link); the tool exits with status 2 and shows the command for a folder. |
| `invalid argument: output path names a directory, not a file` | Give a file name, not a folder. |
| `I/O error: No such file or directory (os error 2)` | The input file is not there. Check the name and the folder you are in. When the message ends in `at path` and a name, the folder for the output does not exist: make it first. The text after `I/O error:` comes from the system, so it differs on Windows. |
| `invalid file: not a DSF, DFF, WAV or FLAC file` | The input is not an audio file that the tool reads, whatever its name ends in. |
| `invalid file: DSF 'data' chunk runs past the end of the file` | The file is cut off, for example by a download that stopped. Get the file again, or convert what is there with [salvage mode](#salvage-mode). |
| `FLAC output needs a build with the flac-encode feature` | The tool is 0.3.2 or older, or was built without FLAC output. Get the latest release. |
| `--compression is for FLAC output only` | The output name ends in `.wav`. Leave `--compression` out, or name the output `.flac`. |
| `I/O error: the output exists; not replacing it (no-clobber)` | You gave `-n` and the output file exists. |

A failed conversion ends with exit status 1 and writes no output file. A clipped count above
zero means that the recording is too loud for the gain: convert again with `--gain -3`
([Gain and clipping](#gain-and-clipping)).

To report a problem, open an
[issue](https://github.com/dsd-toolbox/dsd2pcm-rs/issues) with the command, its output and
the two lines of `dsd2pcm --version`.

## See also

- [Options](options.md): every command-line option and its default
- [Quality](quality.md): the measured figures and how they are checked
- [Library](library.md): the same conversion from Rust
- [C interface](c-api.md): the C library

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
