<img src="https://raw.githubusercontent.com/dsd-toolbox/dsd2pcm-rs/main/docs/assets/icon-256.png" alt="" width="96">

# dsd2pcm-rs

[![CI](https://github.com/dsd-toolbox/dsd2pcm-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/dsd-toolbox/dsd2pcm-rs/actions/workflows/ci.yml)
[![CodeQL](https://github.com/dsd-toolbox/dsd2pcm-rs/actions/workflows/codeql.yml/badge.svg?branch=main)](https://github.com/dsd-toolbox/dsd2pcm-rs/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/dsd-toolbox/dsd2pcm-rs/badge)](https://scorecard.dev/viewer/?uri=github.com/dsd-toolbox/dsd2pcm-rs)
[![crates.io](https://img.shields.io/crates/v/dsd2pcm.svg)](https://crates.io/crates/dsd2pcm)
[![docs.rs](https://docs.rs/dsd2pcm/badge.svg)](https://docs.rs/dsd2pcm)
[![MSRV 1.83](https://img.shields.io/badge/MSRV-1.83-orange)](Cargo.toml)
[![Licence: MIT OR Apache-2.0](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue)](#licence-and-credits)

dsd2pcm turns 44.1 kHz-family DSD audio files (DSF and DFF; DSD64, DSD128 and DSD256) into
24-bit or 32-bit float PCM files (WAV or FLAC) that players without DSD support can play. It
is a command-line tool, and also a Rust crate and a C library for developers who convert DSD
in their own program.

## Platforms

| System | What is released | Guide |
|---|---|---|
| Linux | The tool and the C library for x86_64, aarch64 and 32-bit x86 (glibc 2.17 or later), and for x86_64 and aarch64 with musl. Or `cargo install dsd2pcm-cli` | [install](docs/user-guide.md#install) · [C interface](docs/c-api.md) |
| macOS 11 or later | The tool and the C library for Apple silicon and Intel, signed and notarised | [first conversion on macOS](docs/user-guide.md#first-conversion-on-macos) · [C interface](docs/c-api.md) |
| Windows 10 and 11, x64 | The tool and the C library (also for MinGW-w64 gcc). Tested by jobs on Windows Server 2025 only. Not code-signed | [first conversion on Windows](docs/user-guide.md#first-conversion-on-windows) · [C interface](docs/c-api.md) |
| Any Rust target | The `dsd2pcm` crate | [library](docs/library.md) · [docs.rs](https://docs.rs/dsd2pcm) |

What is tested, and when, is in [quality](docs/quality.md#what-is-tested).

## Quick start

dsd2pcm reads DSF and DFF (DSDIFF) files: the files that DSD download stores sell, or that
[sacdfs](https://github.com/dsd-toolbox/sacdfs) shows for a Super Audio CD image. It converts
DSD64, DSD128 and DSD256, the three common DSD rates, to PCM at 44.1, 88.2, 176.4 or 352.8 kHz.

The steps below are for Linux. On Windows, start with
[first conversion on Windows](docs/user-guide.md#first-conversion-on-windows); on a Mac, with
[first conversion on macOS](docs/user-guide.md#first-conversion-on-macos).

On Linux x86_64, with a DSF file named `01 - Track.dsf` in the current directory:

<!-- docs-run: image=fedora-net setup="printf 'DSD \x1c\x00\x00\x00\x00\x00\x00\x00\x5c\x20\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00fmt \x34\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x02\x00\x00\x00\x02\x00\x00\x00\x00\x11\x2b\x00\x01\x00\x00\x00\x00\x80\x00\x00\x00\x00\x00\x00\x00\x10\x00\x00\x00\x00\x00\x00data\x0c\x20\x00\x00\x00\x00\x00\x00' > '01 - Track.dsf' && head -c 8192 /dev/zero | tr '\000' i >> '01 - Track.dsf'" expect="Hz -> 176400 Hz, .*clipped samples: 0" -->
```sh
curl -fLO https://github.com/dsd-toolbox/dsd2pcm-rs/releases/download/v0.3.5/dsd2pcm-0.3.5-x86_64-linux.tar.gz
tar xzf dsd2pcm-0.3.5-x86_64-linux.tar.gz
./dsd2pcm-0.3.5-x86_64-linux/dsd2pcm "01 - Track.dsf" "01 - Track.wav"
```

*You should see* one line that starts with `2822400 Hz -> 176400 Hz` and ends with
`clipped samples: 0`. The WAV file is 24-bit at 176.4 kHz.

With Rust 1.85 or later installed, `cargo install dsd2pcm-cli` installs the same tool. (The
badge above says 1.83: that is for the library alone.) The other Linux files are listed under
[install](docs/user-guide.md#install).

For a FLAC file, name the output `01 - Track.flac`. A FLAC file made from a DSF file carries
its title, artist, cover and other tags (use `--no-tags` to leave them out); WAV files carry
no tags, and tags in DFF files are not read. Add `--bits 32f` for a 32-bit float WAV file.
To convert a whole folder, see [convert your music](docs/user-guide.md#convert-your-music).

## Documentation

- [User guide](docs/user-guide.md): install, convert a file or a folder, choose the rate and the filter, gain, problems
- [Options](docs/options.md): every option of the tool
- [Library](docs/library.md): the Rust crate · [C interface](docs/c-api.md): the C library
- [Quality](docs/quality.md): what was measured, under which conditions, and what is tested before a release
- [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Security policy](SECURITY.md) · [Provenance](PROVENANCE.md)
- [Documentation index](docs/README.md)

## Licence and credits

**Code** is dual-licensed under either of the Apache License, Version 2.0
([LICENSE-APACHE](LICENSE-APACHE)) or the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your
option. [NOTICE](NOTICE) holds the attributions to keep with it. Unless you state otherwise, any
code contribution you intentionally submit for inclusion in this work, as defined in the
Apache-2.0 licence, is dual-licensed as above, without any additional terms or conditions.

**Documentation, measurement data and creative assets** are licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
([LICENSES/CC-BY-4.0.txt](LICENSES/CC-BY-4.0.txt)): every README (this one included), the
pages under `docs/`, the
icons and charts under `docs/assets/`, the measurement suite `suites/`, and the signal and
decoder definitions of `tools/quality/`. Code examples and commands in these files may also be
used under the code licence. Not covered: facts and figures cited from other sources, which
keep their own terms. Suggested attribution:
"dsd2pcm documentation, the dsd2pcm-rs authors, https://github.com/dsd-toolbox/dsd2pcm-rs,
CC BY 4.0". Contributions to these files are licensed the same way.
[CITATION.cff](CITATION.cff) says how to cite the software.

Credits ([PROVENANCE.md](PROVENANCE.md) has the details):

- [scarletbook-pcm](https://crates.io/crates/scarletbook-pcm) 0.7.0 (MIT OR Apache-2.0): the
  `fast` filter, its taps and the frame-run interface are ported from it.
- [pysacd](https://github.com/dsd-toolbox/pysacd) (filter code relicensed MIT OR Apache-2.0 by its
  copyright holder): the opt-in `pysacd` filter.
- Sebastian Gesemann's dsd2pcm (BSD-3-Clause): the byte lookup-table technique of the
  `pysacd` filter's first stage; no code taken.
- [claxon](https://crates.io/crates/claxon) (Apache-2.0): FLAC decoding.

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
