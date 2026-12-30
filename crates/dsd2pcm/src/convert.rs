//! DSD64, DSD128 and DSD256 to 24-bit or floating-point PCM (WAV) with the precise filter by default ([`Filter::Precise`]),
//! sample-identical to scarletbook-pcm 0.7.0 with [`Filter::Fast`], or with pysacd's filter
//! ([`Filter::Pysacd`]).
//!

use crate::decimator::{self, Cutoff, PcmRate, Plan, Sample, Scratch};
use crate::dff::DffReader;
use crate::dsf::DsfReader;
use crate::error::{ArgumentKind, Error, FormatErrorKind, Result, UnsupportedKind};
use crate::filters::{pysacd, Filter};
use crate::io::{DsdInfo, DsdRead, Gap, PcmRead};
use crate::wav::{WavFormat, WavOptions, WavReader, WavWriter};
use prodash::Count;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// DSD to PCM settings. Start from [`PcmOptions::new`] and set fields, or chain the
/// `with_*` methods; new fields may be added in minor versions, with defaults that keep the
/// old behaviour.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PcmOptions {
    /// Output rate.
    pub rate: PcmRate,
    /// Low-pass filter.
    pub cutoff: Cutoff,
    /// Gain in dB, -120 to +24 (0 = scarletbook-pcm's default).
    pub gain_db: f64,
    /// The threads to convert on; [`Threads::All`] by default. The output is the same
    /// with any setting.
    pub threads: Threads,
    /// The filter and quantiser: [`Filter::Precise`] by default; [`Filter::Fast`] is
    /// scarletbook-pcm's.
    pub filter: Filter,
    /// Salvage mode: convert what can be read of a damaged DSF or DFF file instead of
    /// refusing it, and report the damage in [`Report::gaps`]. Off by default (damaged input
    /// is refused). See [`crate::dsf::DsfReader::new_salvage`] and
    /// [`crate::dff::DffReader::new_salvage`] for what is salvaged. Only
    /// [`convert_file`] and its variants read this; [`dsd_to_pcm`] takes the reader you
    /// opened.
    pub salvage: bool,
    /// The first output sample to convert, 0 (the default) for all of them: the output is
    /// then the rest of the whole conversion, from this sample on, the same samples bit for
    /// bit. For a program that streams and must start inside a track. The DSD before it is
    /// skipped, not converted ([`DsdRead::skip_bytes`]). [`output_samples`] gives the length.
    /// A start past the end is refused, and so is any but 0 with [`Filter::Pysacd`], whose
    /// dither runs from the start.
    pub start: u64,
}

impl PcmOptions {
    /// Standard cutoff, unity gain, the default filter ([`Filter::Precise`]), all cores.
    pub fn new(rate: PcmRate) -> PcmOptions {
        PcmOptions {
            rate,
            cutoff: Cutoff::Standard,
            gain_db: 0.0,
            threads: Threads::All,
            filter: Filter::default(),
            salvage: false,
            start: 0,
        }
    }

    /// The same options, starting at output sample `start` ([`PcmOptions::start`]).
    pub fn with_start(self, start: u64) -> PcmOptions {
        PcmOptions { start, ..self }
    }

    /// The same options with salvage mode set to `on` ([`PcmOptions::salvage`]).
    pub fn with_salvage(self, on: bool) -> PcmOptions {
        PcmOptions {
            salvage: on,
            ..self
        }
    }

    /// The same options with cutoff `cutoff`.
    pub fn with_cutoff(self, cutoff: Cutoff) -> PcmOptions {
        PcmOptions { cutoff, ..self }
    }

    /// The same options with a gain of `gain_db` dB (checked when converting).
    pub fn with_gain_db(self, gain_db: f64) -> PcmOptions {
        PcmOptions { gain_db, ..self }
    }

    /// The same options with threads `threads`.
    pub fn with_threads(self, threads: Threads) -> PcmOptions {
        PcmOptions { threads, ..self }
    }

    /// The same options with filter `filter`.
    pub fn with_filter(self, filter: Filter) -> PcmOptions {
        PcmOptions { filter, ..self }
    }
}

/// The threads a whole-file conversion runs on. The output bytes are the same whatever
/// the setting; only the time differs.
///
/// New variants may be added in minor versions: match with a wildcard arm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Threads {
    /// As many as the system reports cores for this process
    /// ([`std::thread::available_parallelism`]), the calling thread included.
    #[default]
    All,
    /// The calling thread only: no thread is started.
    Single,
    /// At most this many, the calling thread included (1 is [`Threads::Single`]); counts
    /// above [`Threads::MAX`] are taken as `MAX`. For a program that runs several
    /// conversions at once or must leave cores free.
    Count(NonZeroUsize),
}

impl Threads {
    /// The highest thread count used ([`Threads::Count`] is capped to it).
    pub const MAX: usize = 256;

    /// The number of threads to use, at least 1.
    pub(crate) fn workers(self) -> usize {
        match self {
            Threads::All => std::thread::available_parallelism().map_or(1, |n| n.get()),
            Threads::Single => 1,
            Threads::Count(n) => n.get(),
        }
        .min(Threads::MAX)
    }
}

/// Settings for the output file of [`convert_file_to`]. Start from
/// [`OutputOptions::default`] (replace an existing output, as [`convert_file`] does) and set
/// fields; new fields may be added in minor versions, with defaults that keep the old
/// behaviour, with one exception: since 0.3.4 a FLAC file carries the tags of the input unless
/// [`OutputOptions::no_tags`] is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct OutputOptions {
    /// Refuse an existing output instead of replacing it: the conversion fails with
    /// [`Error::Io`] of kind [`std::io::ErrorKind::AlreadyExists`] if anything (a file, a
    /// symbolic link, even a dangling one) is at the output path, before converting or when
    /// the result is put in place, and that file is left as it was. Putting the result in
    /// place never replaces a file that appeared during the conversion (see
    /// [`convert_file_to`]).
    pub no_clobber: bool,
    /// The file format of the output (default: WAV).
    pub format: OutputFormat,
    /// FLAC compression level, 0 to 8, for [`OutputFormat::Flac`]; `None` is the default, 8.
    /// A level above 8 is refused with [`Error::InvalidArgument`] before anything is written.
    pub flac_compression: Option<u8>,
    /// Leave the tags of the input out of a FLAC file. By default its text and pictures (an
    /// ID3v2 tag in DSF; DSDIFF tags are not read) go into the FLAC file as Vorbis comments and
    /// PICTURE blocks. A WAV file never has them.
    pub no_tags: bool,
    /// The sample encoding of the output (default: 24-bit integers). FLAC has 24 bits only:
    /// [`OutputBits::F32`] with [`OutputFormat::Flac`] is refused with [`Error::Unsupported`]
    /// before anything is written.
    pub bits: OutputBits,
}

/// The sample encoding [`convert_file_to`] writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutputBits {
    /// 24-bit integers, clamped to full scale.
    #[default]
    I24,
    /// 32-bit IEEE float, full scale 1.0 (WAV only): the filter's samples, neither rounded to
    /// 24 bits nor dithered, and samples above full scale are kept, so [`Report::clipped`] is 0.
    F32,
}

/// The file format [`convert_file_to`] writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutputFormat {
    /// WAV, 24-bit or 32-bit float ([`OutputOptions::bits`]); RF64 above 4 GiB.
    #[default]
    Wav,
    /// 24-bit FLAC, written at the highest compression level and with the
    /// channel mask. Needs the `flac-encode` feature: without it [`convert_file_to`] fails
    /// with [`Error::Unsupported`] before anything is written.
    Flac,
}

impl OutputOptions {
    /// [`OutputOptions::format`] set to `format`.
    pub fn with_format(mut self, format: OutputFormat) -> OutputOptions {
        self.format = format;
        self
    }

    /// [`OutputOptions::flac_compression`] set to `level`.
    pub fn with_flac_compression(mut self, level: u8) -> OutputOptions {
        self.flac_compression = Some(level);
        self
    }

    /// [`OutputOptions::no_tags`] set to `on`.
    pub fn with_no_tags(mut self, on: bool) -> OutputOptions {
        self.no_tags = on;
        self
    }

    /// [`OutputOptions::bits`] set to `bits`.
    pub fn with_bits(mut self, bits: OutputBits) -> OutputOptions {
        self.bits = bits;
        self
    }

    /// [`OutputOptions::no_clobber`] set to `on`.
    pub fn with_no_clobber(mut self, on: bool) -> OutputOptions {
        self.no_clobber = on;
        self
    }
}

/// Result of a DSD to PCM conversion. New fields may be added in minor versions.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Report {
    /// Input rate (Hz).
    pub in_rate: u32,
    /// Output rate (Hz).
    pub out_rate: u32,
    /// Input duration in seconds.
    pub seconds: f64,
    /// Output samples per channel (from [`PcmOptions::start`] on).
    pub out_samples: u64,
    /// Samples clamped to 24 bits, per channel (0 with floating-point output, which clamps
    /// nothing).
    pub clipped: Vec<u64>,
    /// The damaged stretches of the input that salvage mode found, in order (empty
    /// when the input was intact or salvage mode was off). Positions are in input
    /// samples; the output holds silence for [`crate::io::GapReason::Unreadable`] gaps and
    /// ends before a [`crate::io::GapReason::Truncated`] one.
    pub gaps: Vec<Gap>,
}

/// How progress and cancellation reach a conversion (0.3.0): a [`prodash::Progress`] the
/// caller owns, and a `&AtomicBool` that, once set, stops the conversion with
/// [`Error::Cancelled`].
///
/// The progress is counted in output samples per channel: its maximum is set to the total
/// before the first block, and it is set to the samples written after each block, on the
/// calling thread. Worker threads add what they have converted to its shared counter
/// ([`prodash::Count::counter`]) as they go, so a long block shows movement; the value after
/// each block is exact. The flag is read at the same block boundaries: once before the first
/// block and after each block written. Pass [`prodash::progress::Discard`] and a flag that is
/// never set for no progress and no cancellation.
pub(crate) struct Meter<'a, P: prodash::Progress> {
    pub(crate) progress: &'a mut P,
    cancel: &'a AtomicBool,
    pub(crate) counter: prodash::progress::StepShared,
}

impl<'a, P: prodash::Progress> Meter<'a, P> {
    pub(crate) fn new(progress: &'a mut P, cancel: &'a AtomicBool, total: u64) -> Self {
        progress.init(Some(usize::try_from(total).unwrap_or(usize::MAX)), None);
        let counter = progress.counter();
        Meter {
            progress,
            cancel,
            counter,
        }
    }

    /// Sets the done count and checks the flag: [`Error::Cancelled`] when it is set.
    pub(crate) fn report(&mut self, done: u64) -> Result<()> {
        self.progress
            .set(usize::try_from(done).unwrap_or(usize::MAX));
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    /// What worker threads call after converting `n` output samples of a channel.
    pub(crate) fn add(counter: &prodash::progress::StepShared, n: usize) {
        counter.fetch_add(n, Ordering::Relaxed);
    }
}

/// An opened input file.
#[non_exhaustive]
pub enum Input {
    /// DSD input (DSF or DFF).
    Dsd(Box<dyn DsdRead + Send>),
    /// PCM input (WAV or FLAC).
    Pcm(Box<dyn PcmRead + Send>),
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Input::Dsd(r) => write!(f, "Input::Dsd({:?})", r.info()),
            Input::Pcm(r) => write!(f, "Input::Pcm({:?})", r.info()),
        }
    }
}

/// Opens a DSF, DFF, WAV or FLAC file, recognised by its first four bytes (FLAC also
/// after a leading ID3v2 tag).
pub fn open_input(path: &Path) -> Result<Input> {
    open_input_with(path, false)
}

/// [`open_input`], with `salvage` set to open a damaged DSF or DFF file in salvage mode
/// (see [`PcmOptions::salvage`]); it makes no difference for WAV and FLAC.
pub fn open_input_with(path: &Path, salvage: bool) -> Result<Input> {
    let mut f = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic)?;
    f.seek(SeekFrom::Start(0))?;
    match &magic {
        b"DSD " if salvage => Ok(Input::Dsd(Box::new(DsfReader::new_salvage(f)?))),
        b"FRM8" if salvage => Ok(Input::Dsd(Box::new(DffReader::new_salvage(f)?))),
        b"DSD " => Ok(Input::Dsd(Box::new(DsfReader::new(f)?))),
        b"FRM8" => Ok(Input::Dsd(Box::new(DffReader::new(f)?))),
        b"RIFF" => Ok(Input::Pcm(Box::new(WavReader::new(f)?))),
        #[cfg(feature = "flac")]
        b"fLaC" => Ok(Input::Pcm(Box::new(crate::flac::FlacReader::new(f)?))),
        #[cfg(feature = "flac")]
        [b'I', b'D', b'3', _] => Ok(Input::Pcm(Box::new(crate::flac::FlacReader::new(f)?))),
        #[cfg(not(feature = "flac"))]
        b"fLaC" => Err(Error::unsupported(
            UnsupportedKind::Input,
            "FLAC input (built without the `flac` feature)",
        )),
        _ => Err(Error::format(
            FormatErrorKind::NotRecognised,
            "not a DSF, DFF, WAV or FLAC file",
        )),
    }
}

/// Converts a DSF or DFF file (DSD64, DSD128 or DSD256; above DSD64 only the precise filter) to a
/// 24-bit WAV file. The output is written to a
/// temporary file and renamed into place on success; see [`convert_file_with`].
pub fn convert_file(input: &Path, output: &Path, opts: &PcmOptions) -> Result<Report> {
    convert_file_with(
        input,
        output,
        opts,
        &mut prodash::progress::Discard,
        &AtomicBool::new(false),
    )
}

/// [`convert_file`] with progress and cancellation (see the `Meter` rules in
/// [`dsd_to_pcm_with`]): `progress` is counted in output samples per channel, and `cancel`
/// stops the conversion with [`Error::Cancelled`] when set.
///
/// Before anything is written, the input, its rate and channels, the options and the output
/// size are checked, and so is `output`: a directory (or a path ending in a separator), a
/// device, FIFO or socket, an existing file that is not writable, the input file itself
/// (by path, symbolic link or hard link), and an existing DSF or DFF file (by its first four
/// bytes, whatever its name) are refused. The name alone is not judged: a new file may have
/// any name. The WAV is then written to a new
/// temporary file `.dsd2pcm-XXXXXX.tmp` in `output`'s directory (created exclusively;
/// creating it also checks that the directory is writable), synced, given the permissions
/// of the file it replaces, and renamed over `output` only when the conversion succeeds; the
/// directory is then synced too (Unix, best effort). On any error, including
/// [`Error::Cancelled`], the temporary file is removed and an existing `output` is left as
/// it was. A symbolic link at `output` is replaced by the new file, not followed, unless it points to a DSF or DFF file, which is refused. A link to a file that cannot be read is replaced as any link, and only the link goes, never the file it pointed to. The owner,
/// ACLs and extended attributes of a replaced file are not kept.
pub fn convert_file_with(
    input: &Path,
    output: &Path,
    opts: &PcmOptions,
    progress: &mut impl prodash::Progress,
    cancel: &AtomicBool,
) -> Result<Report> {
    convert_file_to(
        input,
        output,
        opts,
        &OutputOptions::default(),
        progress,
        cancel,
    )
}

/// [`convert_file_with`] with settings for the output file ([`OutputOptions`]).
///
/// With [`OutputOptions::no_clobber`], an existing output is refused before converting, and
/// the result is put in place without ever replacing a file: it is hard-linked to the
/// output path, which fails if anything is there by then, and the temporary name is
/// removed. Where the file system has no hard links (FAT and exFAT, some network and FUSE
/// file systems), the output path is first created empty with an exclusive create, which
/// fails the same way, and the result is renamed over that empty file. That fallback is
/// best effort: a crash at that moment can leave an empty output, and a file another
/// process puts there in that moment is replaced. A refusal is [`Error::Io`] of kind
/// [`std::io::ErrorKind::AlreadyExists`]; the temporary file is removed and the existing
/// file is left as it was.
pub fn convert_file_to(
    input: &Path,
    output: &Path,
    opts: &PcmOptions,
    out_opts: &OutputOptions,
    progress: &mut impl prodash::Progress,
    cancel: &AtomicBool,
) -> Result<Report> {
    let Input::Dsd(r) = open_input_with(input, opts.salvage)? else {
        return Err(Error::unsupported(
            UnsupportedKind::Input,
            "input is PCM, not DSD",
        ));
    };
    let info = r.info();
    let n_out = output_samples(&info, opts)?;
    if out_opts.format == OutputFormat::Flac && out_opts.bits != OutputBits::I24 {
        return Err(Error::unsupported(
            UnsupportedKind::Encoding,
            "FLAC has no floating-point samples: 32-bit float needs a WAV file",
        ));
    }
    // Before `check_output`, which would call the input only "a DSD file"; with `no_clobber`
    // that function refuses the input like anything else that exists.
    if !out_opts.no_clobber && same_file(input, output) {
        return Err(Error::invalid(
            ArgumentKind::Output,
            "output is the input file",
        ));
    }
    let replaced = check_output(output, out_opts.no_clobber)?;
    if out_opts.format == OutputFormat::Flac {
        #[cfg(not(feature = "flac-encode"))]
        return Err(Error::unsupported(
            UnsupportedKind::Encoding,
            "FLAC output (built without the `flac-encode` feature)",
        ));
        #[cfg(feature = "flac-encode")]
        {
            use crate::flac_write::{create_flac_file, FlacBits, FlacOptions};
            let mask = r
                .channel_mask()
                .unwrap_or_else(|| crate::wav::channel_mask(info.channels));
            let (tags, pictures) = match r.metadata() {
                Some(tag) if !out_opts.no_tags => {
                    crate::flac_write::tags_from_id3(tag, opts.gain_db != 0.0)
                }
                _ => Default::default(),
            };
            let options = FlacOptions {
                tags,
                pictures,
                mask: Some(mask),
                compression: out_opts.flac_compression.unwrap_or(8),
                ..FlacOptions::default()
            };
            let mut report = None;
            create_flac_file(
                output,
                out_opts.no_clobber,
                FlacBits::B24,
                info.channels,
                opts.rate.hz(),
                &options,
                |w| {
                    report = Some(convert_into(r, w, opts, progress, cancel)?);
                    Ok(())
                },
            )?;
            return report.ok_or_else(|| {
                Error::invalid(ArgumentKind::Output, "FLAC conversion made no report")
            });
        }
    }
    let format = match out_opts.bits {
        OutputBits::I24 => WavFormat::I24,
        OutputBits::F32 => WavFormat::F32,
    };
    let data = n_out * u64::from(info.channels) * format.bytes() as u64;
    // The RIFF size: everything after its own 8 bytes. A file that would pass the 32-bit
    // limit is written as RF64; smaller files stay plain RIFF, byte for byte as before.
    let header = crate::wav::header_len(format, info.channels);
    let rf64 = header - 8 + data + (data & 1) > u64::from(u32::MAX);
    let tmp = temp_in(output, replaced.is_some())?;
    let file = tmp.as_file().try_clone()?;
    let out = BufWriter::with_capacity(1 << 20, file);
    // The speakers the input declares (DSF channel type, DSDIFF channel IDs), else those
    // of the channel count.
    let mask = r
        .channel_mask()
        .unwrap_or_else(|| crate::wav::channel_mask(info.channels));
    let mut w = WavWriter::with_options(
        out,
        format,
        info.channels,
        opts.rate.hz(),
        &WavOptions::new().with_mask(mask).with_rf64(rf64),
    )?;
    let rep = dsd_to_pcm_with(r, &mut w, opts, progress, cancel)?;
    w.finish()?;
    let file = w.into_inner().into_inner().map_err(|e| e.into_error())?;
    if let Some(perms) = replaced {
        file.set_permissions(perms)?;
    }
    file.sync_all()?;
    drop(file);
    if out_opts.no_clobber {
        persist_new(tmp, output)?;
    } else {
        persist(tmp, output)?;
    }
    Ok(rep)
}

/// The error for an output that exists when it must not be replaced.
fn exists_error() -> Error {
    Error::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "the output exists; not replacing it (no-clobber)",
    ))
}

/// Checks the output path before converting. Returns the permissions of the regular file it
/// would replace, or `None` when there is none (or it is a symbolic link, which is replaced).
/// With `no_clobber`, anything at the path is refused; without it a DSD file is, whatever its
/// name: it is a recording, never an earlier output of this library.
pub(crate) fn check_output(
    output: &Path,
    no_clobber: bool,
) -> Result<Option<std::fs::Permissions>> {
    let ends_in_separator = output
        .as_os_str()
        .as_encoded_bytes()
        .last()
        .is_some_and(|&b| std::path::is_separator(char::from(b)));
    if ends_in_separator || output.file_name().is_none() {
        return Err(Error::invalid(
            ArgumentKind::Output,
            "output path names a directory, not a file",
        ));
    }
    let meta = match std::fs::symlink_metadata(output) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let kind = meta.file_type();
    if kind.is_dir() {
        return Err(Error::invalid(
            ArgumentKind::Output,
            "output is a directory",
        ));
    }
    if no_clobber {
        return Err(exists_error());
    }
    if kind.is_symlink() {
        // The link itself is replaced, not what it points to; but a link to a recording is
        // refused, here and not at the end (see `persist`).
        if is_regular_dsd(output) {
            return Err(Error::invalid(
                ArgumentKind::Output,
                "the output is a link to a DSD file (DSF or DFF); refusing to replace a recording's link",
            ));
        }
        return Ok(None);
    }
    if !kind.is_file() {
        return Err(Error::invalid(
            ArgumentKind::Output,
            "output exists and is not a regular file (a device, FIFO or socket); \
             refusing to replace it",
        ));
    }
    // Opening for writing (without truncating) changes nothing; it fails as writing would.
    if let Err(e) = OpenOptions::new().write(true).open(output) {
        return Err(Error::Io(std::io::Error::new(
            e.kind(),
            format!("the existing output is not writable: {e}"),
        )));
    }
    match is_dsd_file(output) {
        Ok(false) => {}
        Ok(true) => {
            return Err(Error::invalid(
                ArgumentKind::Output,
                "the existing output is a DSD file (DSF or DFF); refusing to replace a recording",
            ))
        }
        Err(e) => {
            return Err(Error::Io(std::io::Error::new(
                e.kind(),
                format!("cannot read the existing output to see whether it is a DSD file: {e}"),
            )))
        }
    }
    Ok(Some(meta.permissions()))
}

/// Whether `path` is a regular file (a link is followed) that starts as a DSF or DFF file does.
/// Anything else, a FIFO, device or socket included, is not read: opening it could wait for a
/// writer without end, and the bytes belong to somebody else. A file that cannot be read is no.
fn is_regular_dsd(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file()) && is_dsd_file(path).unwrap_or(false)
}

/// Whether the file starts as a DSF or DFF file does (the first four bytes, as in
/// [`open_input_with`]). A shorter file is not one.
fn is_dsd_file(path: &Path) -> std::io::Result<bool> {
    let mut magic = Vec::with_capacity(4);
    File::open(path)?.take(4).read_to_end(&mut magic)?;
    Ok(matches!(magic.as_slice(), b"DSD " | b"FRM8"))
}

/// Refuses an `output` that is the file `input` itself (same device and inode, so hard links
/// and symbolic links are caught) or an existing DSF or DFF file (by its first four bytes,
/// whatever its name), as [`convert_file_to`] does, and opens nothing for writing. A program
/// calls it to refuse early, with a usage error of its own. A name is not judged, and a file
/// that cannot be read, and anything that is not a regular file (a FIFO, device or socket is
/// never opened here), is left to [`convert_file_to`]. The refusal is
/// [`Error::InvalidArgument`] of kind [`ArgumentKind::Output`].
pub fn check_output_not_source(input: &Path, output: &Path) -> Result<()> {
    if same_file(input, output) {
        return Err(Error::invalid(
            ArgumentKind::Output,
            "output is the input file",
        ));
    }
    if is_regular_dsd(output) {
        return Err(Error::invalid(
            ArgumentKind::Output,
            "the existing output is a DSD file (DSF or DFF); refusing to replace a recording",
        ));
    }
    Ok(())
}

/// A new temporary file `.dsd2pcm-XXXXXX.tmp` in `target`'s directory (created exclusively
/// by the `tempfile` crate, removed on drop unless persisted). With `private` it is
/// readable and writable by the owner only (Unix) until it is given the permissions of the
/// file it replaces; otherwise it gets the mode a new file gets (`0666` less the umask).
pub(crate) fn temp_in(target: &Path, private: bool) -> Result<tempfile::NamedTempFile> {
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let mut b = tempfile::Builder::new();
    b.prefix(".dsd2pcm-").suffix(".tmp");
    #[cfg(unix)]
    if !private {
        use std::os::unix::fs::PermissionsExt;
        b.permissions(std::fs::Permissions::from_mode(0o666));
    }
    #[cfg(not(unix))]
    let _ = private;
    Ok(b.tempfile_in(dir)?)
}

/// Syncs the directory of `path` (Unix, best effort: some file systems do not support it).
fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        let _ = File::open(dir).and_then(|d| d.sync_all());
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// The last look before the rename: a regular file at `target` that is a DSD file, or that
/// cannot be read to tell, is refused, and so is a link to a DSD file. A recording that another
/// program put there during the conversion is not replaced; the window from this look to the
/// rename remains, and only `no_clobber` closes it.
fn refuse_recording_at(target: &Path) -> Result<()> {
    let regular = std::fs::symlink_metadata(target).is_ok_and(|m| m.is_file());
    if regular {
        match is_dsd_file(target) {
            Ok(false) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(true) => {
                return Err(Error::invalid(
                    ArgumentKind::Output,
                    "a DSD file appeared at the output during the conversion; refusing to replace a recording",
                ))
            }
            Err(e) => {
                return Err(Error::Io(std::io::Error::new(
                    e.kind(),
                    format!("the output cannot be read, so it is not replaced (it might be a DSD file): {e}"),
                )))
            }
        }
    } else if is_regular_dsd(target) {
        return Err(Error::invalid(
            ArgumentKind::Output,
            "the output became a link to a DSD file during the conversion; refusing to replace it",
        ));
    }
    Ok(())
}

/// Renames the temporary file over `target`, then syncs the directory.
pub(crate) fn persist(tmp: tempfile::NamedTempFile, target: &Path) -> Result<()> {
    refuse_recording_at(target)?;
    tmp.persist(target).map_err(|e| Error::Io(e.error))?;
    sync_dir(target);
    Ok(())
}

/// Puts the temporary file at `target` only if nothing is there, atomically
/// (`NamedTempFile::persist_noclobber`: a hard link or no-replace rename, which fails with
/// `AlreadyExists` if `target` exists). If the file system supports neither, `target` is
/// created empty and exclusively, failing the same way, and the file is renamed over it:
/// best effort, a crash at that moment can leave an empty output, and a file another
/// process puts there in that moment is replaced.
pub(crate) fn persist_new(tmp: tempfile::NamedTempFile, target: &Path) -> Result<()> {
    match tmp.persist_noclobber(target) {
        Ok(_) => {}
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => return Err(exists_error()),
        Err(e) => {
            match OpenOptions::new().write(true).create_new(true).open(target) {
                Ok(f) => drop(f),
                Err(x) if x.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(exists_error())
                }
                Err(x) => return Err(x.into()),
            }
            if let Err(x) = e.file.persist(target) {
                // Remove the empty file this call created, unless it has been written to.
                if std::fs::symlink_metadata(target).is_ok_and(|m| m.is_file() && m.len() == 0) {
                    let _ = std::fs::remove_file(target);
                }
                return Err(Error::Io(x.error));
            }
        }
    }
    sync_dir(target);
    Ok(())
}

/// Whether `a` and `b` name the same file. On Unix this compares device and inode numbers,
/// so hard links are caught as well; elsewhere it compares canonical paths (hard links are
/// then not caught, but the output is still written to a new file and renamed into place,
/// which leaves the input as it was).
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// The input's multiple of DSD64's rate (1, 2 or 4), or the refusal: DSD512 and DSD1024
/// (and every other rate) are read but not converted.
fn input_mult(rate: u32) -> Result<usize> {
    match rate / decimator::DSD64_RATE {
        m @ (1 | 2 | 4) if rate % decimator::DSD64_RATE == 0 => Ok(m as usize),
        _ => Err(Error::unsupported(
            UnsupportedKind::SampleRate,
            format!("PCM output from {rate} Hz DSD (44.1 kHz-family DSD64, DSD128 and DSD256 only; DSD512, DSD1024 and 48 kHz-family DSD are refused)"),
        )),
    }
}

/// [`check_options`] for an input `mult` times DSD64's rate: above DSD64 only the precise
/// filter converts.
fn check_options_in(opts: &PcmOptions, mult: usize) -> Result<()> {
    if mult > 1 && opts.filter == Filter::Pysacd {
        return Err(Error::unsupported(
            UnsupportedKind::SampleRate,
            "the pysacd filter converts DSD64 only",
        ));
    }
    check_options(opts)?;
    if mult > 1 {
        Plan::with_design_in(opts.rate, opts.cutoff, opts.filter.design(), mult)?;
    }
    Ok(())
}

/// The exact number of output samples per channel that a conversion of `info` with `opts`
/// gives, known before the first one: one for each started group of input samples (64 at
/// DSD64 for 44.1 kHz output, for example), less [`PcmOptions::start`]. It is what
/// [`Report::out_samples`] says afterwards. The errors are those of the conversion: an input
/// rate, or options, that it refuses.
pub fn output_samples(info: &DsdInfo, opts: &PcmOptions) -> Result<u64> {
    let mult = input_mult(info.sample_rate)?;
    check_options_in(opts, mult)?;
    let all = decimator::output_len_in(info.samples, opts.rate, mult);
    if opts.start > 0 && opts.filter == Filter::Pysacd {
        return Err(Error::invalid(
            ArgumentKind::Filter,
            "the pysacd filter converts from the start only",
        ));
    }
    all.checked_sub(opts.start).ok_or_else(|| {
        Error::invalid(
            ArgumentKind::Buffer,
            format!("start at output sample {} of {all}", opts.start),
        )
    })
}

/// Checks the gain range and the rate, cutoff and filter combination.
pub fn check_options(opts: &PcmOptions) -> Result<()> {
    if !opts.gain_db.is_finite() || !(-120.0..=24.0).contains(&opts.gain_db) {
        return Err(Error::invalid(
            ArgumentKind::Gain,
            format!("gain {} dB is outside -120 to +24 dB", opts.gain_db),
        ));
    }
    match opts.filter {
        Filter::Pysacd => pysacd::Pysacd::new(opts.rate, opts.cutoff).map(|_| ()),
        f => Plan::with_design(opts.rate, opts.cutoff, f.design()).map(|_| ()),
    }
}

/// Converts DSD64, DSD128 or DSD256 to PCM with `opts.filter` into `w` (for DSD64 sample-identical to
/// scarletbook-pcm 0.7.0 with [`Filter::Fast`] and 24 bits). `w` is not finished.
///
/// The samples have the encoding `w` was started with: [`WavFormat::I24`], or
/// [`WavFormat::F32`] or [`WavFormat::F64`] for the filter's samples with full scale at 1.0,
/// not rounded to a word length, not dithered and not clamped. Any other encoding is refused
/// with [`Error::Unsupported`]. For blocks of samples instead of a file see [`dsd_to_f32`].
///
/// Every output sample depends only on a fixed window of input bytes, so each block of
/// input is cut into pieces (per channel and per range of outputs) that run on all cores;
/// the output does not depend on how the work is split.
pub fn dsd_to_pcm<W: Write + Seek>(
    r: Box<dyn DsdRead + Send>,
    w: &mut WavWriter<W>,
    opts: &PcmOptions,
) -> Result<Report> {
    dsd_to_pcm_with(
        r,
        w,
        opts,
        &mut prodash::progress::Discard,
        &AtomicBool::new(false),
    )
}

/// [`dsd_to_pcm`] with progress and cancellation: `progress` ([`prodash::Progress`]) is
/// given the total in output samples per channel as its maximum before the first block and
/// the samples written after each block, on the calling thread; worker threads add to its
/// shared counter ([`prodash::Count::counter`]) while a block converts. `cancel` is read
/// once before the first block and after each block written; set, it stops the conversion
/// with [`Error::Cancelled`]. The output is the same; after a cancellation `w` holds the
/// blocks written so far.
pub fn dsd_to_pcm_with<W: Write + Seek, P: prodash::Progress>(
    r: Box<dyn DsdRead + Send>,
    w: &mut WavWriter<W>,
    opts: &PcmOptions,
    progress: &mut P,
    cancel: &AtomicBool,
) -> Result<Report> {
    convert_into(r, w, opts, progress, cancel)
}

/// Converts DSD64, DSD128 or DSD256 to blocks of interleaved `f32` samples, for a player or
/// any other program that wants no file: `block` gets them in order, on the calling thread. They are
/// the samples of [`dsd_to_pcm_with`] into a [`WavFormat::F32`] file: full scale at 1.0, no
/// rounding to integers, no dither, nothing clamped (a sample above full scale is above 1.0).
///
/// A block is a whole number of samples per channel; its length varies. An error from `block`
/// ends the conversion and is returned. [`PcmOptions::threads`], `progress` and `cancel` act as
/// in [`dsd_to_pcm_with`].
pub fn dsd_to_f32<P: prodash::Progress>(
    r: Box<dyn DsdRead + Send>,
    opts: &PcmOptions,
    progress: &mut P,
    cancel: &AtomicBool,
    block: impl FnMut(&[f32]) -> Result<()>,
) -> Result<Report> {
    let mut sink = Blocks {
        format: WavFormat::F32,
        decode: f32::from_le_bytes,
        samples: Vec::new(),
        block,
    };
    convert_into(r, &mut sink, opts, progress, cancel)
}

/// [`dsd_to_f32`] with `f64` samples.
pub fn dsd_to_f64<P: prodash::Progress>(
    r: Box<dyn DsdRead + Send>,
    opts: &PcmOptions,
    progress: &mut P,
    cancel: &AtomicBool,
    block: impl FnMut(&[f64]) -> Result<()>,
) -> Result<Report> {
    let mut sink = Blocks {
        format: WavFormat::F64,
        decode: f64::from_le_bytes,
        samples: Vec::new(),
        block,
    };
    convert_into(r, &mut sink, opts, progress, cancel)
}

/// The sink of [`dsd_to_f32`] and [`dsd_to_f64`]: `decode` reads a sample of `N` bytes.
struct Blocks<T, F, const N: usize> {
    format: WavFormat,
    decode: fn([u8; N]) -> T,
    samples: Vec<T>,
    block: F,
}

impl<T, F: FnMut(&[T]) -> Result<()>, const N: usize> RawSink for Blocks<T, F, N> {
    fn format(&self) -> WavFormat {
        self.format
    }
    fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        let decode = self.decode;
        self.samples.clear();
        self.samples.extend(bytes.chunks_exact(N).map(|b| {
            let mut a = [0; N];
            a.copy_from_slice(b);
            decode(a)
        }));
        (self.block)(&self.samples)
    }
}

/// Where the converter puts its packed little-endian samples: a WAV or a FLAC writer, or
/// [`Blocks`].
pub(crate) trait RawSink {
    /// The encoding of the samples the sink takes.
    fn format(&self) -> WavFormat;
    fn write_raw(&mut self, bytes: &[u8]) -> Result<()>;
}

impl<W: Write + Seek> RawSink for WavWriter<W> {
    fn format(&self) -> WavFormat {
        WavWriter::format(self)
    }
    fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        WavWriter::write_raw(self, bytes)
    }
}

#[cfg(feature = "flac-encode")]
impl<W: Write + Seek> RawSink for crate::flac_write::FlacWriter<W> {
    fn format(&self) -> WavFormat {
        WavFormat::I24
    }
    fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        self.write_s24le(bytes)
    }
}

/// The conversion behind [`dsd_to_pcm_with`], for any [`RawSink`].
pub(crate) fn convert_into<S: RawSink, P: prodash::Progress>(
    r: Box<dyn DsdRead + Send>,
    w: &mut S,
    opts: &PcmOptions,
    progress: &mut P,
    cancel: &AtomicBool,
) -> Result<Report> {
    match w.format() {
        WavFormat::I24 => convert_as::<i32, S, P>(r, w, opts, progress, cancel),
        WavFormat::F32 => convert_as::<f32, S, P>(r, w, opts, progress, cancel),
        WavFormat::F64 => convert_as::<f64, S, P>(r, w, opts, progress, cancel),
        f => Err(Error::unsupported(
            UnsupportedKind::Encoding,
            format!("conversion to {f:?} samples (24-bit integers and 32 or 64-bit floats only)"),
        )),
    }
}

/// [`convert_into`] with samples of type `T`, the ones the sink takes.
fn convert_as<T: Sample, S: RawSink, P: prodash::Progress>(
    mut r: Box<dyn DsdRead + Send>,
    w: &mut S,
    opts: &PcmOptions,
    progress: &mut P,
    cancel: &AtomicBool,
) -> Result<Report> {
    let info = r.info();
    let out_samples = output_samples(&info, opts)?;
    let mult = input_mult(info.sample_rate)?;
    if opts.filter == Filter::Pysacd {
        return pysacd::dsd64_to_pcm(r, w, opts, progress, cancel);
    }
    let gain = decimator::db_to_linear(opts.gain_db);
    let rate = opts.rate;
    let plan = Plan::with_design_in(rate, opts.cutoff, opts.filter.design(), mult)?;
    let ch = usize::from(info.channels);
    let n_out = opts.start + out_samples;
    let workers = opts.threads.workers();
    let chunk = if workers > 1 { CHUNK } else { CHUNK_1 };
    let mut scratch: Vec<Scratch> = (0..workers).map(|_| Scratch::default()).collect();
    let mut clipped = vec![0u64; ch];
    // Each channel's bytes from `byte_start` on.
    let mut bufs = vec![Vec::new(); ch];
    let mut byte_start = 0i64;
    let mut done = opts.start;
    let mut eof = false;
    if out_samples > 0 {
        // The first byte the first output needs (a pass starts at an even output).
        let first = plan.first_byte((done & !1) as i64).max(0) as u64;
        if first > 0 {
            byte_start = r.skip_bytes(first)?.min(first) as i64;
        }
    }
    // The samples of a block, channel by channel, and interleaved as bytes; reused.
    let mut q: Vec<T> = Vec::new();
    let mut bytes = Vec::new();
    let mut meter = Meter::new(progress, cancel, out_samples);
    meter.report(0)?;
    while done < n_out {
        let got = if eof {
            0
        } else {
            r.read_bytes(chunk, &mut bufs)?
        };
        let end = byte_start + bufs[0].len() as i64;
        if got == 0 && !eof && (end as u64).saturating_mul(8) < info.samples {
            // A source that ends before the samples it declared: refuse, instead of
            // converting the missing part as idle in one unbounded batch.
            return Err(Error::format(
                FormatErrorKind::Truncated,
                format!(
                    "input ended after {end} of {} bytes per channel",
                    info.samples.div_ceil(8)
                ),
            ));
        }
        eof |= got == 0;
        let o0 = done as i64;
        let lead = (done & 1) as usize;
        // At the end of the input, the rest is idle: every remaining output is ready.
        let ready = if eof {
            left(n_out, done).next_multiple_of(2)
        } else {
            plan.ready(o0 - lead as i64, end).saturating_sub(lead)
        };
        if ready == 0 {
            // Before a start inside the input, a reader that does not skip gives bytes that
            // no output needs.
            drop_before(
                &mut bufs,
                &mut byte_start,
                plan.first_byte(o0 - lead as i64),
            );
            continue;
        }
        let keep = left(n_out, done).min(ready);
        // Pieces: an even number of outputs each (`run_as` takes any start), about PIECE bytes
        // of input, each writing its samples straight into its part of `q` (channel `c` at
        // `c keep ..`).
        let piece = ((PIECE / plan.bytes_per_output()) as usize).max(2);
        q.resize(keep * ch, T::default());
        let pieces: Vec<(usize, i64, Mutex<&mut [T]>)> = q
            .chunks_exact_mut(keep)
            .enumerate()
            .flat_map(|(c, qc)| {
                qc.chunks_mut(piece)
                    .enumerate()
                    .map(move |(i, part)| (c, o0 + (i * piece) as i64, Mutex::new(part)))
            })
            .collect();
        let counter = &meter.counter;
        let results = run_pieces(&pieces, &mut scratch, |(c, a, part), sc| {
            let mut part = part.lock().unwrap_or_else(|e| e.into_inner());
            let clip = plan.run_as(&bufs[*c], byte_start, *a, gain, sc, &mut part);
            if *c == 0 {
                Meter::<P>::add(counter, part.len());
            }
            clip
        });
        for (&(c, _, _), clip) in pieces.iter().zip(results) {
            clipped[c] += clip;
        }
        drop(pieces);
        let per_ch: Vec<&[T]> = q.chunks_exact(keep).collect();
        bytes.resize(keep * ch * T::BYTES, 0);
        T::pack(plan.isa(), &per_ch, &mut bytes);
        w.write_raw(&bytes)?;
        done += keep as u64;
        meter.report(done - opts.start)?;
        // Drop the bytes no later output needs.
        drop_before(&mut bufs, &mut byte_start, plan.first_byte(done as i64));
    }
    Ok(Report {
        in_rate: info.sample_rate,
        out_rate: rate.hz(),
        seconds: info.samples as f64 / f64::from(info.sample_rate),
        out_samples,
        clipped,
        gaps: r.gaps().to_vec(),
    })
}

/// Drops the bytes before byte `first` from every channel's buffer; `byte_start` is the
/// position of the buffers' first byte.
fn drop_before(bufs: &mut [Vec<u8>], byte_start: &mut i64, first: i64) {
    let drop = ((first - *byte_start).max(0) as usize).min(bufs[0].len());
    for b in bufs {
        b.drain(..drop);
    }
    *byte_start += drop as i64;
}

/// The old name of [`dsd_to_pcm`], which converts DSD128 and DSD256 as well as DSD64.
#[deprecated(since = "0.3.0", note = "renamed to `dsd_to_pcm`")]
pub fn dsd64_to_pcm<W: Write + Seek>(
    r: Box<dyn DsdRead + Send>,
    w: &mut WavWriter<W>,
    opts: &PcmOptions,
) -> Result<Report> {
    dsd_to_pcm(r, w, opts)
}

/// The old name of [`dsd_to_pcm_with`].
#[deprecated(since = "0.3.0", note = "renamed to `dsd_to_pcm_with`")]
pub fn dsd64_to_pcm_with<W: Write + Seek, P: prodash::Progress>(
    r: Box<dyn DsdRead + Send>,
    w: &mut WavWriter<W>,
    opts: &PcmOptions,
    progress: &mut P,
    cancel: &AtomicBool,
) -> Result<Report> {
    dsd_to_pcm_with(r, w, opts, progress, cancel)
}

/// Outputs still to write, saturated to an even `usize` (on 32-bit targets a plain cast
/// could truncate the count to 0).
fn left(n_out: u64, done: u64) -> usize {
    usize::try_from(n_out - done).unwrap_or(usize::MAX - 1)
}

/// Input bytes per channel read at a time.
const CHUNK: usize = 1 << 20;
/// Input bytes per channel read at a time on one thread: the block stays in the cache.
const CHUNK_1: usize = 64 << 10;
/// Input bytes per piece of work.
const PIECE: i64 = 64 << 10;

/// Runs `f` on every item, on up to `scratch.len()` threads (one scratch each, the calling
/// thread being one of them), and returns the results in item order.
///
/// A worker thread that cannot be started (the system's thread or memory limit) is not an
/// error: the items are shared out as they are taken, so the threads that run, at least the
/// calling one, take the rest, and the results are the same.
pub(crate) fn run_pieces<T: Sync, R: Send, S: Send>(
    items: &[T],
    scratch: &mut [S],
    f: impl Fn(&T, &mut S) -> R + Sync,
) -> Vec<R> {
    run_pieces_with(items, scratch, f, &|_| Ok(std::thread::Builder::new()))
}

/// [`run_pieces`] with the thread builder for worker `i` (1, 2, ...) from `builder`; an
/// error from it, or from its `spawn_scoped`, ends the spawning (tests inject one).
fn run_pieces_with<T: Sync, R: Send, S: Send>(
    items: &[T],
    scratch: &mut [S],
    f: impl Fn(&T, &mut S) -> R + Sync,
    builder: &dyn Fn(usize) -> std::io::Result<std::thread::Builder>,
) -> Vec<R> {
    let workers = scratch.len().min(items.len());
    if workers <= 1 {
        return items.iter().map(|it| f(it, &mut scratch[0])).collect();
    }
    let next = AtomicUsize::new(0);
    let work = |sc: &mut S| {
        let mut mine = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(it) = items.get(i) else { break };
            mine.push((i, f(it, sc)));
        }
        mine
    };
    let (first, rest) = scratch[..workers]
        .split_first_mut()
        .expect("at least two workers");
    let parts: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
        let work = &work;
        let mut handles = Vec::with_capacity(rest.len());
        for (i, sc) in rest.iter_mut().enumerate() {
            match builder(i + 1).and_then(|b| b.spawn_scoped(s, move || work(sc))) {
                Ok(h) => handles.push(h),
                // Out of threads: the ones running (and this one) take the rest.
                Err(_) => break,
            }
        }
        let mut parts = vec![work(first)];
        parts.extend(
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))),
        );
        parts
    });
    let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    for (i, r) in parts.into_iter().flatten() {
        out[i] = Some(r);
    }
    out.into_iter()
        .map(|r| r.expect("every item ran"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error as IoError, ErrorKind};
    use std::thread::{Builder, ThreadId};

    /// Runs 1000 items on 8 scratch slots while `builder` refuses workers from `fail_from` on;
    /// returns the results and the threads that ran items.
    fn run(fail_from: usize) -> (Vec<u64>, Vec<ThreadId>) {
        let items: Vec<u64> = (0..1000).collect();
        let mut scratch = vec![0u64; 8];
        let threads = Mutex::new(Vec::new());
        let builder = |i: usize| {
            if i >= fail_from {
                Err(IoError::new(ErrorKind::WouldBlock, "no more threads"))
            } else {
                Ok(Builder::new())
            }
        };
        let out = run_pieces_with(
            &items,
            &mut scratch,
            |&x, sc| {
                *sc += 1;
                let mut t = threads.lock().unwrap();
                let id = std::thread::current().id();
                if !t.contains(&id) {
                    t.push(id);
                }
                x * x + 1
            },
            &builder,
        );
        // Every item ran once, on some scratch slot.
        assert_eq!(scratch.iter().sum::<u64>(), 1000);
        (out, threads.into_inner().unwrap())
    }

    #[test]
    fn spawn_failure_falls_back_to_fewer_threads() {
        let want: Vec<u64> = (0..1000u64).map(|x| x * x + 1).collect();
        // No worker starts: everything runs on the calling thread.
        let (out, threads) = run(1);
        assert_eq!(out, want);
        assert_eq!(threads, [std::thread::current().id()]);
        // Two of the seven workers start, then spawning fails: same results.
        let (out, threads) = run(3);
        assert_eq!(out, want);
        assert!(threads.len() <= 3);
        // All start.
        let (out, _) = run(usize::MAX);
        assert_eq!(out, want);
    }

    fn temp(target: &Path, body: &[u8]) -> tempfile::NamedTempFile {
        let mut t = temp_in(target, false).unwrap();
        t.write_all(body).unwrap();
        t
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    /// A new file goes in place; an existing one (here also a dangling symbolic link on
    /// Unix) is refused and left as it was, and no temporary file stays.
    #[test]
    #[cfg_attr(miri, ignore = "file I/O")]
    fn persist_new_refuses_an_existing_output() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path();
        let out = d.join("out.wav");
        persist_new(temp(&out, b"new"), &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
        assert_eq!(names(d), ["out.wav"]);
        let e = persist_new(temp(&out, b"newer"), &out).unwrap_err();
        assert!(
            matches!(&e, Error::Io(e) if e.kind() == ErrorKind::AlreadyExists),
            "{e}"
        );
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
        assert_eq!(names(d), ["out.wav"]);
        #[cfg(unix)]
        {
            let dangling = d.join("dangling.wav");
            std::os::unix::fs::symlink(d.join("nowhere"), &dangling).unwrap();
            let e = persist_new(temp(&dangling, b"x"), &dangling).unwrap_err();
            assert!(
                matches!(&e, Error::Io(e) if e.kind() == ErrorKind::AlreadyExists),
                "{e}"
            );
            assert!(!d.join("nowhere").exists(), "the link is not followed");
        }
    }

    /// Replacing: the temporary file goes over the output.
    #[test]
    #[cfg_attr(miri, ignore = "file I/O")]
    fn persist_replaces() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out.wav");
        std::fs::write(&out, b"old").unwrap();
        persist(temp(&out, b"new"), &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"new");
        assert_eq!(names(d.path()), ["out.wav"]);
    }
}
