[dsd2pcm-rs](../README.md) › [Documentation](README.md) › Library

# Library

How to convert DSD to PCM from a Rust program with the `dsd2pcm` crate: where to start, one
example, the feature flags and the interface for players. The full reference is on
[docs.rs](https://docs.rs/dsd2pcm).

## Add the crate

<!-- docs-run: skip="needs a cargo project to add the crate to" -->
```sh
cargo add dsd2pcm
```

The crate needs Rust 1.83 or later. The licence is MIT OR Apache-2.0, at your option.

## Convert a file

`convert_file` does what the command-line tool does: it reads a DSF or DFF file and writes a
24-bit WAV file.

```rust
use dsd2pcm::{convert_file, Cutoff, PcmOptions, PcmRate, Threads};
use std::num::NonZeroUsize;
use std::path::Path;

fn main() -> Result<(), dsd2pcm::Error> {
    let options = PcmOptions::new(PcmRate::Hz176400)
        .with_cutoff(Cutoff::Low)
        .with_threads(Threads::Count(NonZeroUsize::new(4).unwrap()));
    let report = convert_file(Path::new("track.dsf"), Path::new("track.wav"), &options)?;
    println!("{} Hz -> {} Hz, {:.2} s", report.in_rate, report.out_rate, report.seconds);
    Ok(())
}
```

- `PcmOptions::new(rate)` has the defaults of the tool: the 40 kHz cutoff, the `precise`
  filter, 0 dB gain, all cores. The `with_` methods change one setting each.
- `PcmRate::Hz44100` takes only the default cutoff and the `precise` filter.
- `Cutoff::Low` is the 30 kHz filter. `Filter::Fast` and `Filter::Pysacd` are the other
  filters ([user guide](user-guide.md#rate-cutoff-and-filter)).
- `Threads` is `All`, `Single` or `Count(n)`. The output bytes are the same with each.
- The `Report` has the fields `in_rate` and `out_rate` (Hz), `seconds`, `out_samples` (for
  each channel), `clipped` (the clipped samples, one count for each channel) and `gaps` (the
  damaged parts that salvage mode found; empty otherwise).
- `PcmOptions`, `Report` and `Error` are `Send` and `Sync`.

## The other entry points

| Function | Use it when |
|---|---|
| `convert_file_with` | You want progress and a way to cancel. It takes a `prodash::Progress` and an `AtomicBool` |
| `convert_file_to` | You want output options: `no_clobber`, `no_tags`, `bits` (`OutputBits::I24` or `OutputBits::F32` for WAV), or FLAC output with the feature `flac-encode` |
| `check_output_not_source` | You want to refuse an output that is the input or an existing DSF/DFF file before converting |
| `dsd_to_pcm`, `dsd_to_pcm_with` | You have your own reader and writer (follows `WavWriter::format`: 24-bit integer, or 32- or 64-bit float; 16- and 32-bit integer writers return `Error::Unsupported`) |
| `convert::dsd_to_f32`, `convert::dsd_to_f64` | You want blocks of floating-point samples for a player at DSD64, DSD128 or DSD256 |
| `open_input` | You want to open a DSF, DFF, WAV or FLAC file and look at its format |
| `frames::Converter` | You write a player or a file system for SACD: see below |

A conversion writes to a temporary file and renames it when it is complete. After an error
or a cancel, no partial file remains and an existing output file is as it was. Existing DSF
and DFF files (recognised by their first four bytes, including through a symbolic link) are
refused with `Error::InvalidArgument`; the library does not judge the name of a new file.

## Errors

Functions return `dsd2pcm::Error`. `Error::Format`, `Error::Unsupported` and
`Error::InvalidArgument` carry a kind to match on (`kind()`) and a message for people. No
function panics on bad input.

```rust
use dsd2pcm::{convert_file, Error, FormatErrorKind, PcmOptions, PcmRate};
use std::path::Path;

fn main() {
    let options = PcmOptions::new(PcmRate::Hz176400);
    match convert_file(Path::new("track.dsf"), Path::new("track.wav"), &options) {
        Ok(report) => println!("clipped, by channel: {:?}", report.clipped),
        Err(Error::Io(e)) => eprintln!("cannot read or write: {e}"),
        Err(Error::Format(e)) if e.kind() == FormatErrorKind::Truncated => {
            eprintln!("the file ends early: {e}")
        }
        Err(Error::Format(e)) => eprintln!("not a valid DSD file: {e}"),
        Err(Error::Unsupported(e)) => eprintln!("valid, but not converted: {e}"),
        Err(e) => eprintln!("{e}"),
    }
}
```

- `Error`, the kinds and most structs are `#[non_exhaustive]`: match with a wildcard arm, as
  the last arm above does, and build the structs with their constructors.
- With `convert_file_with`, a cancel gives `Error::Cancelled`.

## Feature flags

| Feature | Default | What it adds |
|---|---|---|
| `flac` | on | Reading FLAC files, with the crate `claxon` |
| `flac-encode` | off | Writing FLAC files, with the crate `rusty_flac`, in Rust alone. Needs Rust 1.85 |

## For players: frame runs

`frames::Converter` converts SACD frames without a file. A frame is 1/75 of a second of
DSD64: 4704 bytes for each channel, with the channels interleaved byte by byte. You pass a
frame, or a run of frames, with one neighbour frame on each side: the frame before and the
frame after. `None` marks the start or the end of the area. You get interleaved 24-bit PCM
and the count of clipped samples.

```rust
use dsd2pcm::frames::{Converter, PcmConfig, FRAME_BYTES_PER_CHANNEL};
use dsd2pcm::{Cutoff, PcmRate};

fn main() -> Result<(), dsd2pcm::Error> {
    let channels = 2;
    let mut conv = Converter::new(PcmConfig::new(PcmRate::Hz176400, Cutoff::Standard, channels))?;
    // Three frames of DSD silence (the byte 0x69): the one to convert and its neighbours.
    let frame = vec![0x69u8; usize::from(channels) * FRAME_BYTES_PER_CHANNEL];
    let mut pcm = vec![0i32; conv.samples_per_frame() * usize::from(channels)];
    let stats = conv.convert_frame(Some(&frame), &frame, Some(&frame), &mut pcm)?;
    println!("{} samples, clipped: {}", pcm.len(), stats.clipped_total());
    Ok(())
}
```

It prints `4704 samples, clipped: 0`. `convert_run` takes several frames in one buffer, and
`convert` also writes packed 3-byte samples and a clipped count for each frame.

- Any run, converted with its neighbours, gives the same bytes as that part of a conversion
  of the whole area. So a player can convert from any position.
- Make one converter for each thread: the calls take `&mut self`. A converter is `Send` and
  `Sync`. It allocates its buffers when it is made; a call that succeeds allocates nothing.
- With `Filter::Fast`, the interface and the output bytes are those of scarletbook-pcm 0.7.0.

## Start inside a track

To seek, or to answer a request for a range of a stream, set `PcmOptions::start` to the first
output sample wanted (for each channel). The samples are those of the whole conversion from there
on, bit for bit. The DSF and DFF readers seek past the input before them; a reader of your own can
do the same with `DsdRead::skip_bytes`, and without it is read through.

`convert::output_samples` gives the exact number of output samples before the conversion starts,
for a length header.

Both work at every DSD rate and output rate with `precise` and `fast`. `Filter::Pysacd` refuses a
start, because its dither runs from the beginning.

## Floating-point output

For files, set `OutputOptions::bits` to `OutputBits::F32` (WAV only; refused with FLAC). For
a player, `dsd2pcm::convert::dsd_to_f32` and `dsd2pcm::convert::dsd_to_f64` convert a DSF or
DFF reader at any supported DSD rate and hand out blocks of interleaved samples: full scale at
1.0, no rounding to 24 bits, no dither, and nothing clamped. `frames::Converter` also offers
`PcmOut::F32` and `PcmOut::F64`. `WavWriter::format` reports the format a `WavWriter` was
opened with.

## Output that does not change

Within one release, the same input and options give the same bytes on every processor, at
every SIMD level and with any number of threads. The bytes can change from one release to
the next. If you store converted audio, store the crate version with it.

The `precise` and `fast` filters compute with integers only, so the order of the sums cannot
change the result. `Filter::Pysacd` has a different basis: it computes in 64-bit floating
point, in a fixed order and without fused multiply-add, and seeds its dither from the
position of the frame. The [quality](quality.md#how-it-works) page has the details.

## See also

- [C interface](c-api.md): the same conversion from C
- [Options](options.md): what each setting means
- [Quality](quality.md): measured figures and how they are checked

Part of the [DSD Toolbox](https://github.com/dsd-toolbox/dsd-toolbox).
