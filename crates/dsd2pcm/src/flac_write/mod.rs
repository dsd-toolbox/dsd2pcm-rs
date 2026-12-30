//! FLAC writer (feature `flac-encode`, off by default in the library), encoding with `rusty_flac`,
//! in Rust alone.
//!
//! [`FlacWriter`] is the sibling of [`crate::wav::WavWriter`]: it takes interleaved
//! samples, 16 or 24 bits, one to eight channels, and writes a native FLAC stream with
//! STREAMINFO (total samples and MD5) patched in by [`FlacWriter::finish`], which is why
//! the output must be `Write + Seek`. The channel mask goes in the Vorbis comment
//! `WAVEFORMATEXTENSIBLE_CHANNEL_MASK`, as the reference `flac` tool writes it and
//! [`crate::flac::FlacReader`] reads it. The vendor string names the encoder and its version,
//! fixed by the exact pin; no padding block is written. The encoder runs on one thread and takes
//! its mathematical functions from the crate `libm`, so the same input and settings give the same
//! bytes on every platform within a release ([user guide](https://github.com/dsd-toolbox/dsd2pcm-rs/blob/main/docs/user-guide.md#flac-output)).
//!
//! [`create_flac_file`] writes a file the way `convert_file` writes a WAV: into a temporary
//! file in the target's directory, renamed into place on success, and with
//! `no_clobber` refusing an existing output atomically.

mod enc;
mod picture;
mod tags;

use crate::error::{unsupported, ArgumentKind, Error, Result, UnsupportedKind};
use crate::id3::Picture;
use enc::{Config, Encoder, Failure};
use std::fs::File;
use std::io::{BufWriter, Seek, Write};
use std::path::Path;
pub use tags::tags_from_id3;

/// Frames given to the encoder in one call.
const CHUNK_FRAMES: usize = 1 << 14;
/// STREAMINFO holds at most 2^36 - 1 samples per channel.
const MAX_FRAMES: u64 = (1 << 36) - 1;
/// Most bytes of Vorbis comments (all entries together) the writer accepts.
const MAX_TAG_BYTES: usize = 1 << 20;
/// Most Vorbis comments.
const MAX_TAGS: usize = 4096;
/// Most pictures.
const MAX_PICTURES: usize = 64;
const MASK_KEY: &str = "WAVEFORMATEXTENSIBLE_CHANNEL_MASK";

/// Sample size of a FLAC output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlacBits {
    /// 16-bit samples.
    B16,
    /// 24-bit samples (what the converter writes).
    B24,
}

impl FlacBits {
    /// Bits per sample.
    pub fn bits(self) -> u32 {
        match self {
            FlacBits::B16 => 16,
            FlacBits::B24 => 24,
        }
    }
}

/// Settings of a [`FlacWriter`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FlacOptions {
    /// Compression level, 0 to 8 (default 8). The encoder has three
    /// steps: 0 to 2, 3 to 5 and 6 to 8 each give the same file. The highest costs little more time.
    pub compression: u8,
    /// Channel mask (`WAVE_FORMAT_EXTENSIBLE` bits, one per channel), or 0 for none.
    /// `None` is [`crate::wav::channel_mask`] of the channel count.
    pub mask: Option<u32>,
    /// Vorbis comments `(key, value)`, in order. Keys are printable ASCII without `=`.
    pub tags: Vec<(String, String)>,
    /// Pictures, in order, each at most 16 MiB; at most one each of the kinds 1 and 2 (the file
    /// icons), as FLAC asks.
    pub pictures: Vec<Picture>,
    /// Decodes every frame before it is written and compares it with the samples given; slower. A
    /// difference is an error.
    pub verify: bool,
}

impl Default for FlacOptions {
    fn default() -> Self {
        FlacOptions {
            compression: 8,
            mask: None,
            tags: Vec::new(),
            pictures: Vec::new(),
            verify: false,
        }
    }
}

/// FLAC writer for interleaved samples. See the [module](self) documentation.
///
/// A writer dropped without [`FlacWriter::finish`] leaves a stream whose STREAMINFO has no
/// total and no MD5: not a finished file.
pub struct FlacWriter<W: Write + Seek> {
    enc: Encoder<W>,
    channels: u16,
    bits: FlacBits,
    frames: u64,
    finished: bool,
    scratch: Vec<i32>,
}

impl<W: Write + Seek> std::fmt::Debug for FlacWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlacWriter")
            .field("channels", &self.channels)
            .field("bits", &self.bits)
            .field("frames", &self.frames)
            .field("finished", &self.finished)
            .finish()
    }
}

fn failure(f: Failure) -> Error {
    match f {
        Failure::Io(e) => Error::Io(e),
        Failure::Encoder(e) => Error::Io(std::io::Error::other(format!("FLAC encoder: {e}"))),
        Failure::Verify => Error::Io(std::io::Error::other(
            "FLAC encoder: a frame does not decode to its samples (verify mode)",
        )),
    }
}

fn tag_line(key: &str, value: &str) -> Result<Vec<u8>> {
    let bad = |m: &'static str| Err(Error::invalid(ArgumentKind::Tag, m));
    if key.is_empty() || !key.bytes().all(|b| (0x20..=0x7D).contains(&b) && b != b'=') {
        return bad("FLAC tag key: printable ASCII without '=', not empty");
    }
    if value.contains('\0') {
        return bad("FLAC tag value has a NUL character");
    }
    if key.eq_ignore_ascii_case(MASK_KEY) {
        return bad("FLAC tag key is the channel mask's: use FlacOptions::mask");
    }
    Ok(format!("{key}={value}").into_bytes())
}

impl<W: Write + Seek> FlacWriter<W> {
    /// Starts a FLAC stream with the default [`FlacOptions`].
    pub fn new(w: W, bits: FlacBits, channels: u16, rate: u32) -> Result<Self> {
        Self::with_options(w, bits, channels, rate, &FlacOptions::default())
    }

    /// Starts a FLAC stream with `options`. The stream header is written at once.
    pub fn with_options(
        w: W,
        bits: FlacBits,
        channels: u16,
        rate: u32,
        options: &FlacOptions,
    ) -> Result<Self> {
        if !(1..=8).contains(&channels) {
            return Err(Error::invalid(
                ArgumentKind::Channels,
                "FLAC writer: 1..8 channels",
            ));
        }
        // FLAC stores the rate in 20 bits. The subset, which every decoder reads, allows up to
        // 655350 Hz, and above 65535 Hz only a multiple of 10.
        if rate == 0 || rate > 655_350 || (rate > 65_535 && rate % 10 != 0) {
            return Err(Error::invalid(
                ArgumentKind::Rate,
                "FLAC writer: rate 1..655350 Hz, a multiple of 10 above 65535 Hz",
            ));
        }
        if options.compression > 8 {
            return Err(Error::invalid(
                ArgumentKind::Buffer,
                "FLAC writer: compression level 0..8",
            ));
        }
        let default_mask = crate::wav::channel_mask(channels);
        let mask = options.mask.unwrap_or(default_mask);
        if mask != 0 && mask.count_ones() != u32::from(channels) {
            return Err(Error::invalid(
                ArgumentKind::Channels,
                format!("FLAC writer: channel mask {mask:#x} does not have {channels} speakers"),
            ));
        }
        if options.tags.len() > MAX_TAGS {
            return Err(Error::invalid(ArgumentKind::Tag, "too many FLAC tags"));
        }
        let mut lines = Vec::with_capacity(options.tags.len() + 1);
        let mut total = 0usize;
        // FLAC defines mono and stereo by order: the mask is left out when it is the default.
        if mask != 0 && !(channels <= 2 && mask == default_mask) {
            lines.push(format!("{MASK_KEY}={mask:#06x}").into_bytes());
        }
        for (k, v) in &options.tags {
            let l = tag_line(k, v)?;
            total += l.len();
            if total > MAX_TAG_BYTES {
                return Err(Error::invalid(ArgumentKind::Tag, "FLAC tags too large"));
            }
            lines.push(l);
        }
        let icons = |k: u8| options.pictures.iter().filter(|p| p.kind == k).count();
        if options.pictures.len() > MAX_PICTURES || icons(1) > 1 || icons(2) > 1 {
            return Err(Error::invalid(
                ArgumentKind::Tag,
                "too many FLAC pictures, or a file icon twice",
            ));
        }
        let pictures = options.pictures.iter().map(picture::block);
        let pictures = pictures.collect::<Result<Vec<_>>>()?;
        let cfg = Config {
            bits: bits.bits(),
            channels: u32::from(channels),
            rate,
            compression: u32::from(options.compression),
            verify: options.verify,
            comments: &lines,
            pictures: &pictures,
        };
        let enc = Encoder::new(w, &cfg).map_err(failure)?;
        Ok(FlacWriter {
            enc,
            channels,
            bits,
            frames: 0,
            finished: false,
            scratch: Vec::new(),
        })
    }

    /// Appends interleaved samples. Each must fit the bit depth (a 16-bit writer takes
    /// -32768 to 32767, a 24-bit one -8388608 to 8388607) and the count must be a whole
    /// number of frames; nothing is written otherwise.
    pub fn write_i32(&mut self, samples: &[i32]) -> Result<()> {
        let ch = usize::from(self.channels);
        if samples.len() % ch != 0 {
            return Err(Error::invalid(
                ArgumentKind::Buffer,
                "FLAC writer: samples are not a whole number of frames",
            ));
        }
        let half = 1i64 << (self.bits.bits() - 1);
        if samples
            .iter()
            .any(|&s| !(-half..half).contains(&i64::from(s)))
        {
            return Err(Error::invalid(
                ArgumentKind::Buffer,
                "FLAC writer: a sample is out of range for the bit depth",
            ));
        }
        self.check_room((samples.len() / ch) as u64)?;
        for chunk in samples.chunks(CHUNK_FRAMES * ch) {
            self.enc.process(chunk).map_err(failure)?;
        }
        self.frames += (samples.len() / ch) as u64;
        Ok(())
    }

    /// Appends interleaved 24-bit little-endian samples (the converter's `S24le`), three
    /// bytes each. Only for a [`FlacBits::B24`] writer.
    pub fn write_s24le(&mut self, bytes: &[u8]) -> Result<()> {
        if self.bits != FlacBits::B24 {
            return Err(Error::invalid(
                ArgumentKind::Buffer,
                "FLAC writer: write_s24le needs a 24-bit writer",
            ));
        }
        let ch = usize::from(self.channels);
        if bytes.len() % (3 * ch) != 0 {
            return Err(Error::invalid(
                ArgumentKind::Buffer,
                "FLAC writer: bytes are not a whole number of frames",
            ));
        }
        let frames = (bytes.len() / (3 * ch)) as u64;
        self.check_room(frames)?;
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut res = Ok(());
        for chunk in bytes.chunks(CHUNK_FRAMES * ch * 3) {
            scratch.clear();
            scratch.extend(chunk.chunks_exact(3).map(|b| {
                // Sign-extend the 24-bit value.
                i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8
            }));
            if let Err(f) = self.enc.process(&scratch) {
                res = Err(failure(f));
                break;
            }
        }
        self.scratch = scratch;
        res?;
        self.frames += frames;
        Ok(())
    }

    fn check_room(&self, more: u64) -> Result<()> {
        if self.finished {
            return Err(Error::invalid(
                ArgumentKind::Buffer,
                "FLAC writer: already finished",
            ));
        }
        if self.frames + more > MAX_FRAMES {
            return unsupported(UnsupportedKind::OutputSize, "FLAC output over 2^36 samples");
        }
        Ok(())
    }

    /// Frames written so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Ends the stream and patches STREAMINFO (total samples, MD5), then flushes. Calling it
    /// again does nothing.
    pub fn finish(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        self.enc.finish().map_err(failure)?;
        self.finished = true;
        self.enc.writer_mut().flush()?;
        Ok(())
    }

    /// Returns the inner writer (after [`FlacWriter::finish`]).
    pub fn into_inner(self) -> W {
        self.enc.into_writer()
    }
}

/// Writes a FLAC file the way `convert_file` writes a WAV: `fill` writes into a temporary
/// file in `output`'s directory, which is renamed to `output` after a clean `finish`, so a
/// failure or a cancellation leaves no partial file and an existing output as it was. An
/// existing DSF or DFF file (by its first four bytes) is refused, never replaced. With
/// `no_clobber` an existing output (any file type, a dangling link included) is refused
/// with an `AlreadyExists` error, also when it appears while writing.
pub fn create_flac_file<F>(
    output: &Path,
    no_clobber: bool,
    bits: FlacBits,
    channels: u16,
    rate: u32,
    options: &FlacOptions,
    fill: F,
) -> Result<()>
where
    F: FnOnce(&mut FlacWriter<BufWriter<File>>) -> Result<()>,
{
    let replaced = crate::convert::check_output(output, no_clobber)?;
    let tmp = crate::convert::temp_in(output, replaced.is_some())?;
    let file = tmp.as_file().try_clone()?;
    let mut w = FlacWriter::with_options(
        BufWriter::with_capacity(1 << 20, file),
        bits,
        channels,
        rate,
        options,
    )?;
    fill(&mut w)?;
    w.finish()?;
    let file = w.into_inner().into_inner().map_err(|e| e.into_error())?;
    if let Some(perms) = replaced {
        file.set_permissions(perms)?;
    }
    file.sync_all()?;
    drop(file);
    if no_clobber {
        crate::convert::persist_new(tmp, output)
    } else {
        crate::convert::persist(tmp, output)
    }
}

#[cfg(all(test, feature = "flac"))]
mod tests;
