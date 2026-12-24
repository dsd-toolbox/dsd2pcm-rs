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
- `Cutoff::Low` is the 30 kHz filter. `Filter::Fast` and `Filter::Pysacd` are the other
  filters ([user guide](user-guide.md#choose-the-rate-and-the-filter)).
- `Threads` is `All`, `Single` or `Count(n)`. The output bytes are the same with each.
- The `Report` has the fields `in_rate` and `out_rate` (Hz), `seconds`, `out_samples` (for
  each channel), `clipped` (the clipped samples, one count for each channel) and `gaps` (the
  damaged parts that salvage mode found; empty otherwise).
- `PcmOptions`, `Report` and `Error` are `Send` and `Sync`.

## The other entry points

| Function | Use it when |
|---|---|
| `convert_file_with` | You want progress and a way to cancel. It takes a `prodash::Progress` and an `AtomicBool` |
| `convert_file_to` | You want output options: `no_clobber`, or FLAC output with the feature `flac-encode` |
| `dsd_to_pcm`, `dsd_to_pcm_with` | You have your own reader and writer |
| `open_input` | You want to open a DSF, DFF, WAV or FLAC file and look at its format |
| `frames::Converter` | You write a player or a file system for SACD: see below |

A conversion writes to a temporary file and renames it when it is complete. After an error
or a cancel, no partial file remains and an existing output file is as it was.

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
| `flac-encode` | off | Writing FLAC files, with libFLAC. The build needs `cmake` and a C compiler |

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
