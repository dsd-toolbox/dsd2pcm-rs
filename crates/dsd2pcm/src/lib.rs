//! DSD to PCM conversion with DSF, DFF and WAV reading and writing, and FLAC reading.
//!
//! - [`dsf`], [`dff`], [`wav`]: container readers and writers. Parsers are bounds-checked
//!   and return [`Error`] on bad input; nothing panics.
//! - `flac` (feature `flac`, default): FLAC reader.
//! - `flac_write` (feature `flac-encode`, off by default): FLAC writer, in Rust alone.
//! - [`decimator`]: streaming DSD to PCM at 44.1, 88.2, 176.4 or 352.8 kHz; its public
//!   [`decimator::Decimator`] has the filters of scarletbook-pcm 0.7.0 ([`Filter::Fast`])
//!   and identical output samples.
//! - [`Filter`]: the filter choice: the precise filter ([`Filter::Precise`], the default,
//!   150 dB stopbands, exact integer arithmetic), scarletbook-pcm's ([`Filter::Fast`], lower
//!   CPU, lower quality, byte-identical to scarletbook-pcm 0.7.0) or pysacd's
//!   ([`Filter::Pysacd`], 88.2 and 176.4 kHz, dithered).
//! - [`aiff`], [`id3`], [`mod@file`] (ranged reads), [`channels`] (the one channel-layout table) and
//!   [`quantize`]: the rest of the toolbox's container code.
//! - [`convert`]: whole-file conversion, and conversion to blocks of `f32` or `f64` samples
//!   ([`convert::dsd_to_f32`]).
//! - [`frames`]: Super Audio CD frame runs (with neighbour frames) to PCM, with the
//!   interface of scarletbook-pcm 0.7.0's `Converter`, single-threaded per call.
//!
//! Output is deterministic within a release: the same version, input and settings give the
//! same bytes on every CPU, SIMD level and thread count. It may change between releases
//! when measured quality improves, each change listed with its measured effect in the
//! changelog; [`Filter::Fast`] keeps scarletbook-pcm 0.7.0's bytes.
//!
//! DSD data passes between modules as one byte vector per channel, earliest sample in the
//! most significant bit, 1 = +1 (see [`io`]).
//!
//! Items marked `#[doc(hidden)]` (the SIMD level override `decimator::with_simd_level` and its
//! `SimdLevel`) are for this workspace's own tests. They are not part of the public interface:
//! any release may change or remove them. A program that must cap the level sets the environment
//! variable `DSD2PCM_SIMD`.
#![warn(missing_docs)]

pub mod aiff;
pub mod channels;
pub mod convert;
pub mod decimator;
pub mod dff;
pub mod dsf;
pub mod error;
pub mod file;
pub mod filters;
#[cfg(feature = "flac")]
pub mod flac;
#[cfg(feature = "flac-encode")]
pub mod flac_write;
pub mod frames;
pub mod id3;
pub mod io;
pub mod progress;
pub mod quantize;
pub mod wav;

pub use convert::{
    check_output_not_source, convert_file, convert_file_to, convert_file_with, open_input,
    open_input_with, output_samples, Input, OutputBits, OutputFormat, OutputOptions, PcmOptions,
    Report, Threads,
};
pub use decimator::{simd_level, Cutoff, PcmRate};
pub use error::{
    ArgumentError, ArgumentKind, Error, FormatError, FormatErrorKind, Result, UnsupportedError,
    UnsupportedKind,
};
pub use filters::Filter;
pub use prodash;
