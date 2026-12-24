[dsd2pcm-rs](../README.md) › [Documentation](README.md) › User guide

# User guide

How to install the `dsd2pcm` tool and convert DSD files to PCM with it: one file or a whole
folder, the rate, the filter, the gain, and what to do when a conversion fails. Every option
is listed in [options](options.md).

Two things to know before you start. The tool does not copy the tags (title, artist, cover)
of the input file to the output. And the downloads write WAV files; for FLAC there is one
more step, under [FLAC output](#flac-output).

## Install

Pick one way.

- **With Rust** (any system): `cargo install dsd2pcm-cli`. It needs Rust 1.85 or later.
- **A release file.** Open the
  [latest release](https://github.com/dsd-toolbox/dsd2pcm-rs/releases/latest) and download
  the file for your system. The name of each file starts with `dsd2pcm-` and the version
  and ends as the table shows. Files that start with `libdsd2pcm-` are the
  [C library](c-api.md#binary-releases).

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

Unpack the file. The folder inside holds the tool, `dsd2pcm` (`dsd2pcm.exe` on Windows).
You run the tool in a terminal: a window in which you type commands. The steps for a first
conversion are under [first conversion on Windows](#first-conversion-on-windows) and
[first conversion on macOS](#first-conversion-on-macos).

The `PATH` is the list of folders in which the system looks for a program when you type its
name. With the tool in one of those folders, you type `dsd2pcm`. Without that, you type where
it is, for example `./dsd2pcm-0.3.2-x86_64-linux/dsd2pcm`. The commands on this page use the
short form.

The macOS tool is signed with a Developer ID and notarised by Apple. The Windows tool is not
code-signed.

Check the install:

<!-- docs-run: skip="needs the tool on the PATH; the next block installs it and runs it" -->
```sh
dsd2pcm --version
```

*You should see* two lines: `dsd2pcm` with the version, and `simd:` with the instruction set
the tool uses on your processor, for example `simd: avx2fma`. Put both lines in a bug report.

## Convert a file

`dsd2pcm` converts one DSF or DFF file to one WAV file. Without options the WAV file is
24-bit at 176.4 kHz, and the tool uses all processor cores.

<!-- docs-run: image=fedora-net setup="printf 'DSD \x1c\x00\x00\x00\x00\x00\x00\x00\x5c\x20\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00fmt \x34\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x02\x00\x00\x00\x02\x00\x00\x00\x00\x11\x2b\x00\x01\x00\x00\x00\x00\x80\x00\x00\x00\x00\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00data\x0c\x20\x00\x00\x00\x00\x00\x00' > '01 - Track.dsf' && head -c 8192 /dev/zero | tr '\000' i >> '01 - Track.dsf' && curl -fsSLO https://github.com/dsd-toolbox/dsd2pcm-rs/releases/download/v0.3.2/dsd2pcm-0.3.2-x86_64-linux.tar.gz && tar xzf dsd2pcm-0.3.2-x86_64-linux.tar.gz && mkdir -p .local/bin && cp dsd2pcm-0.3.2-x86_64-linux/dsd2pcm .local/bin/" expect="Hz -> 176400 Hz, .*clipped samples: 0" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.wav"
```

*You should see* one line like this:

```text
2822400 Hz -> 176400 Hz, 2.00 s of audio in 0.02 s (91.4x real time), clipped samples: 0 [0, 0]
```

It gives the input and output rates, the length of the audio, the time taken, and the number
of clipped samples: the total, then one number for each channel.

The tool converts one file at a time. An existing output file is replaced only when the
conversion succeeds; with `-n` it is never replaced.

## Convert a whole folder

The tool has no folder mode: a small loop runs it once for each file. The tags of the DSF
files are not copied to the WAV files; the file names are kept.

On Linux and macOS, go to the folder with the DSF files and run:

<!-- docs-run: skip="needs a folder of DSF files and the tool on the PATH; run by hand with 0.3.1 on a folder with spaces in the names" -->
<!-- docs-lint: ignore placeholder -- the loop variable stands for each file name in turn; nothing to type in its place -->
```sh
for f in *.dsf; do dsd2pcm "$f" "${f%.dsf}.wav"; done
```

*You should see* one line for each file, as above, and a `.wav` file beside each `.dsf`
file. Options go after the two names, for example `"${f%.dsf}.wav" --rate 88200`.

On Windows, in PowerShell:

<!-- docs-run: skip="Windows" -->
```powershell
Get-ChildItem *.dsf | ForEach-Object { dsd2pcm $_.FullName ($_.DirectoryName + "\" + $_.BaseName + ".wav") }
```

We have not run the PowerShell loop ourselves.

## Choose the rate and the filter

The output is 24-bit PCM at 88.2, 176.4 or 352.8 kHz (`--rate`). The default is 176.4 kHz.

- **If your player refuses the file, use `--rate 88200`.** Not every player or DAC plays
  176.4 or 352.8 kHz.
- **The files grow with the rate.** A WAV file holds 3 bytes for each sample of each
  channel. One minute of stereo is about 32 MB at 88.2 kHz, 64 MB at 176.4 kHz and 127 MB at
  352.8 kHz. The DSD64 file is about 42 MB for the same minute.

`--cutoff` sets how much of the range above 20 kHz the filter keeps.

| `--cutoff` | Keeps up to | Removes from | Rates |
|---|---|---|---|
| `40` (default) | 40 kHz | 48 kHz | all |
| `30` | 30 kHz | 36 kHz | all |
| `wide` | 80 kHz | 88.2 kHz (at 176.4 kHz), 96 kHz (at 352.8 kHz) | 176.4 and 352.8 kHz |

A DSD64 file holds strong noise above the audio band. A lower cutoff removes more of it. If
you are not sure, keep the default.

This command shows the three options together. It is an example, not a recommendation:
88.2 kHz with the 30 kHz filter, 3 dB quieter.

<!-- docs-run: image=fedora-net expect="Hz -> 88200 Hz, .*clipped samples: 0" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.wav" --rate 88200 --cutoff 30 --gain -3
```

*You should see* a line that starts with `2822400 Hz -> 88200 Hz`.

`--filter` chooses between quality and processor time. Keep `precise`. Use `fast` only if
the conversion is too slow for you.

| `--filter` | What it is | Input |
|---|---|---|
| `precise` (default) | Removes at least 150 dB of the noise above the audio band, at every rate and cutoff | DSD64, DSD128, DSD256 |
| `fast` | Takes about 0.55 times the processor time of `precise` on one core, and removes about 110 dB. The same bytes as scarletbook-pcm 0.7.0 | DSD64 |
| `pysacd` | For people who want the same filter response as the [pysacd](https://github.com/dsd-toolbox/pysacd) program gives. 88.2 and 176.4 kHz only; leave `--cutoff` at the default | DSD64 |

The measured figures of each filter, with their conditions, are on the
[quality](quality.md#measured-quality) page.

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
<!-- TODO-RELEASE: the warning is new in 0.3.2; 0.3.1 only prints the count -->

If the tool warns, convert again with `--gain -3`. If it still warns, use `--gain -6`.

- Use one gain for all tracks of an album. Otherwise the loudness of the tracks changes
  against each other.
- Lowering the gain by 6 dB lowers the finest detail a 24-bit file can hold by the same
  6 dB. That is still far below the noise of a DSD64 recording.
- Leave the gain at 0 dB when nothing clips.

## Output

- **WAV, 24-bit.** A WAV file larger than 4 GiB is written as RF64, the form of WAV for
  large files, which most current audio software reads. Files with more than two channels carry the channel layout of the input.
- **The same bytes everywhere.** Within one release, the same input and options give the same
  bytes on every processor, with any number of threads. The bytes can change from one
  release to the next; the [changelog](../CHANGELOG.md) names each such change.
- **Silence stays silence.** With `precise` and `fast`, DSD silence converts to exact digital
  zero. The `pysacd` filter adds dither of ±1 LSB.
- **The end of a DSF file.** A DSF file can end with a few unused bits. dsd2pcm converts
  them as silence, so the track does not end in a click.

## FLAC output

The release files and a plain `cargo install dsd2pcm-cli` write WAV only: they refuse a
FLAC output with `FLAC output needs a build with the flac-encode feature`.

**With the released tool: two steps.** Make the WAV file, then convert it with `flac`, a
separate free program from [xiph.org/flac](https://xiph.org/flac/) (Linux distributions have
it as the package `flac`):

<!-- docs-run: skip="needs the flac program; run by hand with flac on a WAV file that dsd2pcm 0.3.1 wrote" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.wav"
flac "01 - Track.wav"
```

*You should see* `01 - Track.flac` beside the WAV file. `flac` keeps the WAV file; delete it
when you no longer need it. The FLAC file holds the same samples and has no tags.

**With your own build: one step.** Build the tool with the feature `flac-encode`. The build
compiles libFLAC and needs Rust, `cmake` and a C compiler:

<!-- docs-run: skip="the next block builds the tool with the feature, from the checkout" -->
```sh
cargo install dsd2pcm-cli --features flac-encode
```

Then the name of the output chooses FLAC, or `--format flac` does:

<!-- docs-run: checkout=1 image=fedora-net group=flac-output timeout=3600 setup="dnf -y -q --setopt=install_weak_deps=False install gcc gcc-c++ make cmake git-core python3 && .github/scripts/rust-setup.sh 1.100.0 && ~/.cargo/bin/cargo install --locked --path crates/dsd2pcm-cli --features flac-encode --root ~/.local && python3 -I .github/scripts/make-test-dsf.py --music 2 2 '01 - Track.dsf'" expect="Hz -> 176400 Hz" -->
```sh
dsd2pcm "01 - Track.dsf" "01 - Track.flac"                    # the name chooses FLAC
dsd2pcm --format flac --compression 8 "01 - Track.dsf" out.flac # or say so
```

The samples in the FLAC file are those of the WAV file. `--compression 0` to `8` changes
the size and the speed, not the audio; the default is 5. The output is 24-bit.

## Salvage mode

By default a damaged DSF or DFF file is refused with an error. `--salvage` converts as much
of it as possible:

- A file that ends early is converted up to its last complete block.
- A part in the middle that cannot be read becomes silence of the same length, so the
  timing and the length of the track stay right.
- The damage is never hidden. The tool lists every gap with a warning and ends with exit
  status 3.

The header of the file must be intact. A file with a damaged header is still refused.

## Output files and interruptions

The tool checks the input, the options and the output path before it writes. It refuses an
output that is the input file, also through a link, and an output that is a folder.

While it works, the tool writes to a hidden file named `.dsd2pcm-XXXXXX.tmp`, with other
characters in place of the Xs, in the folder of the output. It renames that file to the
output name only when the conversion succeeded. After an error or Ctrl-C, an existing output file is as it
was and no partial file remains. Exit status 130 means interrupted by Ctrl-C.

If the process is killed or the power fails, a hidden `.dsd2pcm-XXXXXX.tmp` file can remain
next to the output. It is safe to delete.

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
   & "C:\Tools\dsd2pcm-0.3.2-x86_64-windows\dsd2pcm.exe" "01 - Track.dsf" "01 - Track.wav"
   ```

*You should see* one line that starts with `2822400 Hz -> 176400 Hz`, and the WAV file in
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

Put each file name with spaces in quotes. In double quotes PowerShell changes `$` and the
backtick, so a name that contains either goes in single quotes:

<!-- docs-run: skip="Windows" -->
```powershell
dsd2pcm "01 - Track.dsf" "01 - Track.wav"
dsd2pcm 'Live at $Venue.dsf' 'Live at $Venue.wav'
```

### Double-click and drag-and-drop

`dsd2pcm.exe` is a command-line tool. If you double-click it, it prints one line that tells
you to open PowerShell, and waits for Enter. Dropping files onto it does not convert them:
the tool needs an input name and an output name.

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
   tar xzf dsd2pcm-0.3.2-aarch64-macos.tar.gz
   ./dsd2pcm-0.3.2-aarch64-macos/dsd2pcm "/path/to/01 - Track.dsf" "/path/to/01 - Track.wav"
   ```

*You should see* one line that starts with `2822400 Hz -> 176400 Hz`.

## Limits

- Input: DSF and DFF files with DSD64, DSD128 or DSD256 of the 44.1 kHz family. DSD128 and
  DSD256 convert with `--filter precise` only.
- Refused, with an error and no output: DSD512, DSD1024, DSD of the 48 kHz family
  (3.072 MHz and its multiples), and DFF files compressed with DST. This is not planned to
  change.
- Output: 24-bit only. `--bits 16` is refused.
- One input file for each run: for a folder, see [Convert a whole folder](#convert-a-whole-folder).
- Tags of the input file are not copied to the output.

## Troubleshooting

| Message | Cause |
|---|---|
| `unsupported: input is PCM, not DSD` | The input is a WAV or FLAC file: the tool converts DSF and DFF only. |
| `invalid argument: the wide filter is not available at 88.2 kHz` | `--cutoff wide` needs `--rate 176400` or `--rate 352800`. |
| `invalid argument: the pysacd filter has 88.2 and 176.4 kHz only` | `--filter pysacd` needs `--rate 88200` or `--rate 176400`. |
| `invalid argument: gain 30 dB is outside -120 to +24 dB` | `--gain` takes -120 to +24. |
| `unsupported: PCM output from 22579200 Hz DSD (44.1 kHz-family DSD64, DSD128 and DSD256 only; DSD512, DSD1024 and 48 kHz-family DSD are refused)` | The input is DSD512 or DSD1024, or a 48 kHz-family file (3 072 000, 6 144 000 or 12 288 000 Hz): the files are read, but only 44.1 kHz-family DSD64, DSD128 and DSD256 convert. |
| `unsupported: only the precise filter converts DSD128 and DSD256` | `--filter fast` needs DSD64 input; use `--filter precise` (the default). |
| `unsupported: the pysacd filter converts DSD64 only` | Use `--filter precise`, or DSD64 input. |
| `unsupported: DST-compressed DSDIFF; decompress it first` | The DFF file is DST-compressed; decompress it to plain DFF or DSF first. |
| `invalid argument: output is the input file` | The output path names the input file (also through a link). |
| `invalid argument: output path names a directory, not a file` | Give a file name, not a folder. |
| `I/O error: No such file or directory (os error 2)` | The input file is not there. Check the name and the folder you are in. When the message ends in `at path` and a name, the folder for the output does not exist: make it first. The text after `I/O error:` comes from the system, so it differs on Windows. |
| `invalid file: not a DSF, DFF, WAV or FLAC file` | The input is not an audio file that the tool reads, whatever its name ends in. |
| `invalid file: DSF 'data' chunk runs past the end of the file` | The file is cut off, for example by a download that stopped. Get the file again, or convert what is there with [salvage mode](#salvage-mode). |
| `FLAC output needs a build with the flac-encode feature` | The tool was built without FLAC output: see [FLAC output](#flac-output). |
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
