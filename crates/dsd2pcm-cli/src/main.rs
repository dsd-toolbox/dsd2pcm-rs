//! `dsd2pcm [OPTIONS] [--] IN.dsf|IN.dff OUT.wav|OUT.flac` (WAV only in a build without the feature `flac-encode`)

use dsd2pcm::{
    convert_file_to, Cutoff, Filter, OutputBits, OutputFormat, OutputOptions, PcmOptions, PcmRate,
    Threads,
};
use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

#[cfg_attr(not(windows), allow(dead_code))]
#[allow(unsafe_code)]
mod windows;

// The help text names only what this build can do: a build without `flac-encode` writes WAV only.
macro_rules! usage_1 {
    () => {
        "usage: dsd2pcm [OPTIONS] [--] IN.dsf|IN.dff "
    };
}
macro_rules! usage_2 {
    () => {
        "[--rate 44100|88200|176400|352800] [--cutoff 30|40|wide] [--gain DB] [--filter precise|fast|pysacd] [--single-thread | --threads N] [-n|--no-clobber] [--salvage]
       dsd2pcm -V|--version

Converts 44.1 kHz-family DSD64, DSD128 or DSD256 (DSD512, DSD1024 and 48 kHz-family DSD, such as 3.072 MHz, are refused) to 24-bit or 32-bit float PCM "
    };
}
macro_rules! usage_3 {
    () => {
        " (DSD128 and DSD256: --filter precise only). Defaults: --rate 176400 --cutoff 40 --gain 0 --filter precise.
Cutoffs: 30 (pass 30 kHz, stop 36 kHz), 40 (pass 40 kHz, stop 48 kHz),
wide (pass 80 kHz; 176.4 and 352.8 kHz only). --rate 44100, for players that take no more
than 48 kHz, has one response (pass 20 kHz) and --filter precise only: leave --cutoff out.
Filters (figures from docs/pcm-quality.md and docs/performance.md):
  precise  the default: 150 dB stopbands, every rate and cutoff; SINAD 142 to 145 dB
           with a quiet source. `default` is another name for it.
  fast     lower CPU, lower quality: scarletbook-pcm 0.7.0's filters, the same bytes
           (dsd2pcm 0.1.x's default); SINAD about 122 dB (116 dB with wide), at about
           0.55 times precise's CPU time on one core (0.44 to 0.67).
  pysacd   pysacd's filter and dithered quantiser, computed in f64 (pysacd computes
           in f32); 88200 and 176400 only, fixed response.
"
    };
}
macro_rules! usage_4 {
    () => {
        "--single-thread: convert on the calling thread only (default: all cores).
--threads N: convert on at most N threads, the calling one included; 1 to 256 (1 is
--single-thread). The output bytes are the same with any count.
-n, --no-clobber: fail if OUT exists, and never replace a file that appears at OUT
during the conversion (default: replace OUT).
--salvage: convert as much as possible of a damaged DSF or DFF file instead of refusing
it: a file that ends early is converted up to its last complete block, an unreadable
stretch becomes silence of the same length. Every gap (position, length, reason) is listed
on standard error, and the exit status is 3 (converted with damage), not 0. Without it,
damaged input is refused. (Exit status: 0 success, 1 failure, 2 usage, 3 salvaged.)
--: every later argument is a file name, even one that starts with '-'.
File names may be in any encoding the system allows."
    };
}

#[cfg(feature = "flac-encode")]
const USAGE: &str = concat!(
    usage_1!(),
    "OUT.wav|OUT.flac
options: [--format wav|flac] [--bits 24|32f] [--compression 0-8] [--no-tags] ",
    usage_2!(),
    "WAV or FLAC",
    usage_3!(),
    "--format wav|flac: the output file format (default: flac if OUT ends in .flac in any
case, else wav; the ending of another audio format, such as .mp3, needs this option).
--bits 24|32f: the samples, 24-bit integers (the default) or, in a WAV file only, 32-bit
float: as the filter makes them, no rounding to 24 bits, no dither, nothing clipped.
--compression 0-8: FLAC compression level (default 8, the smallest files); FLAC only.
--no-tags: leave out the title, artist, cover and other tags of the DSF file, which a FLAC
file gets otherwise. A WAV file never has them, and tags of a DFF file are not read.
",
    usage_4!()
);

#[cfg(not(feature = "flac-encode"))]
const USAGE: &str = concat!(
    usage_1!(),
    "OUT.wav
options: [--format wav] [--bits 24|32f] ",
    usage_2!(),
    "WAV",
    usage_3!(),
    "--format wav: the output file format, the only one this build writes. A name ending in
.flac is refused. For FLAC output build the tool with its feature flac-encode, which
is on by default.
--bits 24|32f: the samples, 24-bit integers (the default) or 32-bit float: as the filter
makes them, no rounding to 24 bits, no dither, nothing clipped.
",
    usage_4!()
);

/// The `Err` value that asks `main` for the version output (not a message).
const VERSION_REQUEST: &str = "\0version";

/// The output of `--version`: the version and the SIMD level in use now.
fn version_text() -> String {
    format!(
        "dsd2pcm {}\nsimd: {}",
        env!("CARGO_PKG_VERSION"),
        dsd2pcm::simd_level()
    )
}

const BOTH_THREAD_OPTIONS: &str = "--single-thread and --threads cannot be used together";

/// The options that take a value. A value may start with '-' (`--gain -3`): it is checked here,
/// not by clap, so every message is the one the tool has always given.
const VALUE_OPTIONS: [&str; 8] = [
    "rate",
    "cutoff",
    "gain",
    "filter",
    "threads",
    "format",
    "bits",
    "compression",
];

/// The command line's shape for clap, which only splits the arguments; the values are
/// checked in [`parse`].
fn command() -> clap::Command {
    use clap::{Arg, ArgAction, Command};
    let mut c = Command::new("dsd2pcm")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .args_override_self(true)
        .arg(
            Arg::new("files")
                .num_args(0..)
                .value_parser(clap::value_parser!(OsString)),
        );
    for name in VALUE_OPTIONS {
        c = c.arg(
            Arg::new(name)
                .long(name)
                .num_args(1)
                .allow_hyphen_values(true)
                .value_parser(clap::value_parser!(OsString)),
        );
    }
    for (name, short) in [
        ("single-thread", None),
        ("no-clobber", Some('n')),
        ("salvage", None),
        ("no-tags", None),
        ("help", Some('h')),
        ("version", Some('V')),
    ] {
        let mut a = Arg::new(name).long(name).action(ArgAction::SetTrue);
        if let Some(c) = short {
            a = a.short(c);
        }
        c = c.arg(a);
    }
    c
}

/// The message for an argument error of clap, in the tool's words.
fn clap_message(e: &clap::Error, args: &[OsString]) -> String {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    let arg = match e.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(s)) => s.as_str(),
        _ => "",
    };
    match e.kind() {
        ErrorKind::UnknownArgument => {
            // clap names the short flag it stopped at (`-x` for `-x.dsf`); show the whole argument.
            let whole = args
                .iter()
                .filter_map(|a| a.to_str())
                .take_while(|a| *a != "--")
                .find(|a| a.starts_with(arg.split(' ').next().unwrap_or("")))
                .unwrap_or(arg);
            format!("unknown option {whole:?} (put -- before file names that start with '-')")
        }
        ErrorKind::InvalidValue | ErrorKind::WrongNumberOfValues | ErrorKind::TooFewValues => {
            let name = arg.split(' ').next().unwrap_or(arg);
            format!("{name} needs a value")
        }
        _ => format!("bad arguments: {:?}", e.kind()),
    }
}

/// Parses the arguments (without the program name). File names stay `OsString`s, so any
/// name the operating system allows works; option values must be UTF-8. Messages quote
/// argument text with `{:?}`, so control characters in it reach the terminal escaped.
/// `Err("")` asks for the usage on standard output.
fn parse(args: Vec<OsString>) -> Result<(PathBuf, PathBuf, PcmOptions, OutputOptions), String> {
    let m = command()
        .try_get_matches_from(
            std::iter::once(OsString::from("dsd2pcm")).chain(args.iter().cloned()),
        )
        .map_err(|e| clap_message(&e, &args))?;
    // The first of --help and --version on the command line wins.
    let at = |id: &str| m.get_flag(id).then(|| m.index_of(id)).flatten();
    match (at("help"), at("version")) {
        (Some(h), Some(v)) if v < h => return Err(VERSION_REQUEST.into()),
        (Some(_), _) => return Err(String::new()),
        (None, Some(_)) => return Err(VERSION_REQUEST.into()),
        (None, None) => {}
    }
    let value = |name: &str| -> Result<Option<String>, String> {
        match m.get_one::<OsString>(name) {
            None => Ok(None),
            Some(v) => v.to_str().map(|s| Some(s.to_owned())).ok_or_else(|| {
                format!(
                    "--{name}: the value {:?} is not valid UTF-8",
                    v.to_string_lossy()
                )
            }),
        }
    };
    let mut opts = PcmOptions::new(PcmRate::Hz176400);
    let out_opts = OutputOptions::default()
        .with_no_clobber(m.get_flag("no-clobber"))
        .with_no_tags(m.get_flag("no-tags"));
    opts.salvage = m.get_flag("salvage");
    if let Some(v) = value("rate")? {
        let hz: u32 = v.parse().map_err(|_| format!("bad rate {v:?}"))?;
        opts.rate = PcmRate::from_hz(hz)
            .ok_or_else(|| format!("rate {hz}: 44100, 88200, 176400 or 352800"))?;
    }
    if let Some(v) = value("cutoff")? {
        opts.cutoff = match v.as_str() {
            "30" => Cutoff::Low,
            "40" => Cutoff::Standard,
            "wide" | "80" => Cutoff::Wide,
            v => return Err(format!("cutoff {v:?}: 30, 40 or wide")),
        };
    }
    if let Some(v) = value("gain")? {
        opts.gain_db = v.parse().map_err(|_| format!("bad gain {v:?}"))?;
    }
    if let Some(v) = value("filter")? {
        opts.filter = match v.as_str() {
            // `default` is kept for scripts written for 0.1.x; like the C library's
            // DSD2PCM_FILTER_DEFAULT it names the current default, precise.
            "precise" | "default" => Filter::default(),
            "fast" => Filter::Fast,
            "pysacd" => Filter::Pysacd,
            v => return Err(format!("filter {v:?}: precise, fast or pysacd")),
        };
    }
    // `--single-thread` and `--threads N` are alternatives: giving both is a usage error.
    let threads = value("threads")?;
    if m.get_flag("single-thread") {
        if threads.is_some() {
            return Err(BOTH_THREAD_OPTIONS.into());
        }
        opts.threads = Threads::Single;
    }
    if let Some(v) = threads {
        let bad = || format!("--threads {v:?}: a whole number from 1 to {}", Threads::MAX);
        let n = v
            .parse::<usize>()
            .ok()
            .and_then(NonZeroUsize::new)
            .ok_or_else(bad)?;
        opts.threads = match n.get() {
            1 => Threads::Single,
            c if c > Threads::MAX => return Err(bad()),
            _ => Threads::Count(n),
        };
    }
    let mut pos: Vec<PathBuf> = m
        .get_many::<OsString>("files")
        .map(|f| f.map(PathBuf::from).collect())
        .unwrap_or_default();
    match pos.len() {
        2 => {}
        n if n > 2 => return Err(too_many_files(n)),
        _ => return Err(format!("need IN and OUT: {EXAMPLE}")),
    }
    let out = pos.pop().unwrap_or_default();
    let inp = pos.pop().unwrap_or_default();
    refuse_source_name(&inp, &out)?;
    let mut note = None;
    let format = match value("format")?.as_deref() {
        None => {
            let f = format_by_name(&out)?;
            if f == OutputFormat::Wav {
                note = odd_ending(&out);
            }
            f
        }
        Some("wav") => OutputFormat::Wav,
        Some("flac") => OutputFormat::Flac,
        Some(v) => return Err(format!("format {v:?}: wav or flac")),
    };
    if format == OutputFormat::Flac && !cfg!(feature = "flac-encode") {
        return Err(
            "FLAC output needs a build with the flac-encode feature, and this one is without it"
                .into(),
        );
    }
    let bits = match value("bits")?.as_deref() {
        None | Some("24") => OutputBits::I24,
        Some("32f") if format == OutputFormat::Flac => {
            return Err(
                "--bits 32f is for WAV output only: FLAC has no floating-point samples".into(),
            )
        }
        Some("32f") => OutputBits::F32,
        Some("16") => {
            return Err(
                "--bits 16: not supported, the converter writes 24 bits or 32f (32-bit float)"
                    .into(),
            )
        }
        Some(v) => return Err(format!("--bits {v:?}: 24 or 32f")),
    };
    let mut out_opts = out_opts.with_format(format).with_bits(bits);
    if let Some(v) = value("compression")? {
        if format != OutputFormat::Flac {
            return Err("--compression is for FLAC output only".into());
        }
        let level = v
            .parse::<u8>()
            .ok()
            .filter(|l| *l <= 8)
            .ok_or_else(|| format!("--compression {v:?}: a whole number from 0 to 8"))?;
        out_opts = out_opts.with_flac_compression(level);
    }
    if let Some(note) = note {
        eprintln!("dsd2pcm: {note}");
    }
    Ok((inp, out, opts, out_opts))
}

const EXAMPLE: &str = "for example dsd2pcm song.dsf song.wav";

/// What is usually behind a refused output or too many names.
const CAUSE: &str = "The usual cause is a wildcard such as *.dsf that matched several files, so that the last one was taken as the output.";

/// The tool converts one file at a time: more than two names are usually a `*.dsf`.
fn too_many_files(n: usize) -> String {
    format!("{n} file names given, but one conversion takes one input and one output file. To convert a folder:\n  {}", folder_command())
}

/// The command that converts every file of a folder, one call per file.
fn folder_command() -> &'static str {
    if cfg!(windows) {
        "Get-ChildItem *.dsf | ForEach-Object { dsd2pcm -- $_.Name ($_.BaseName + '.wav') }   (in PowerShell)"
    } else {
        "for f in *.dsf; do dsd2pcm -- \"$f\" \"${f%.dsf}.wav\"; done"
    }
}

/// Endings of audio formats that the tool does not write.
const OTHER_AUDIO: [&str; 21] = [
    "aac", "ac3", "aif", "aifc", "aiff", "alac", "ape", "caf", "dts", "m4a", "m4b", "mka", "mp3",
    "mp4", "oga", "ogg", "opus", "tak", "tta", "wma", "wv",
];

/// Refuses an output with the name of a DSD file, also with `--format`: `--format wav *.dsf`
/// in a folder with two files would replace the second recording.
fn refuse_source_name(inp: &Path, out: &Path) -> Result<(), String> {
    let source = out
        .extension()
        .is_some_and(|e| ["dsf", "dff"].iter().any(|s| e.eq_ignore_ascii_case(s)));
    if !source {
        // An existing DSD file or the input itself, whatever the name: the same refusal, as a
        // usage error and before anything is opened for writing.
        return dsd2pcm::check_output_not_source(inp, out).map_err(|e| {
            let cause = match &e {
                dsd2pcm::Error::InvalidArgument(a) => a.message().to_owned(),
                e => e.to_string(),
            };
            format!(
                "{out:?}: {cause}. {CAUSE}\nTo convert a folder:\n  {}",
                folder_command()
            )
        });
    }
    let names = if cfg!(feature = "flac-encode") {
        ".wav or .flac"
    } else {
        ".wav"
    };
    Err(format!(
        "the output name {out:?} is that of a source file (.dsf or .dff), which this tool never \
         writes, with or without --format: use {names}. One conversion takes one input and one \
         output file. {CAUSE}\nTo convert a folder:\n  {}",
        folder_command()
    ))
}

/// The format that the ending of the output's name asks for: FLAC for `.flac`, else WAV. The
/// ending of another audio format is refused, so that no `.mp3` holds a WAV file.
fn format_by_name(out: &Path) -> Result<OutputFormat, String> {
    let is = |want: &str| {
        out.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(want))
    };
    if is("flac") {
        return Ok(OutputFormat::Flac);
    }
    if OTHER_AUDIO.iter().any(|e| is(e)) {
        let (names, option) = if cfg!(feature = "flac-encode") {
            (".wav or .flac", "--format wav or --format flac")
        } else {
            (".wav", "--format wav")
        };
        return Err(format!(
            "the output name {out:?} is that of a format this tool does not write: use {names}, \
             or say what to write with {option}"
        ));
    }
    Ok(OutputFormat::Wav)
}

/// A note when a WAV file gets a name that does not say so, unless `--format` asked for it.
fn odd_ending(out: &Path) -> Option<String> {
    let ext = out.extension()?;
    let wav = ["wav", "wave"].iter().any(|w| ext.eq_ignore_ascii_case(w));
    (!wav).then(|| format!("note: {out:?} gets a WAV file; its ending does not say so"))
}

/// The message for a failed conversion, with the file it is about: the input when that cannot
/// be opened or read as DSD, else both, because an I/O error does not say which one it was.
fn failure(e: &dsd2pcm::Error, inp: &Path, out: &Path) -> String {
    use dsd2pcm::{ArgumentKind, Error};
    match e {
        Error::Io(_) => {
            // Only a regular file is opened again: a pipe would wait for its writer.
            let input = std::fs::metadata(inp).and_then(|m| match m.is_file() {
                true => std::fs::File::open(inp).map(drop),
                false => Ok(()),
            });
            match input {
                Err(open) => format!("cannot open {inp:?}: {open}"),
                Ok(()) => format!("{inp:?} to {out:?}: {e}"),
            }
        }
        Error::Format(_) => format!("{inp:?}: {e}"),
        Error::InvalidArgument(a) if a.kind() == ArgumentKind::Output => format!("{out:?}: {e}"),
        _ => e.to_string(),
    }
}

/// What to do about `clipped` samples at `gain_db`: 0 dB if the gain was raised, else 3 dB less.
fn clip_advice(clipped: u64, gain_db: f64) -> Option<String> {
    if clipped == 0 {
        return None;
    }
    let lower = if gain_db > 0.0 { 0.0 } else { gain_db - 3.0 };
    Some(format!(
        "warning: the recording is louder than full scale at this gain, and {clipped} samples were \
         clipped; convert it again with a lower gain, for example --gain {lower}"
    ))
}

fn main() -> ExitCode {
    #[cfg(windows)]
    if windows::this_process() == windows::Action::Pause {
        windows::explain_and_wait();
        return ExitCode::from(2);
    }
    let (inp, out, opts, out_opts) = match parse(std::env::args_os().skip(1).collect()) {
        Ok(v) => v,
        Err(e) if e == VERSION_REQUEST => {
            println!("{}", version_text());
            return ExitCode::SUCCESS;
        }
        Err(e) if e.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("dsd2pcm: {e}");
            eprintln!("See dsd2pcm --help for all options.");
            return ExitCode::from(2);
        }
    };
    let (signal, cancel) = watch_signals();
    let t = Instant::now();
    match convert_file_to(
        &inp,
        &out,
        &opts,
        &out_opts,
        &mut dsd2pcm::prodash::progress::Discard,
        &cancel,
    ) {
        Ok(rep) => {
            let secs = t.elapsed().as_secs_f64();
            let total: u64 = rep.clipped.iter().sum();
            eprintln!(
                "{} Hz -> {} Hz, {:.2} s of audio in {:.2} s ({:.1}x real time), clipped samples: {} {:?}",
                rep.in_rate,
                rep.out_rate,
                rep.seconds,
                secs,
                rep.seconds / secs.max(1e-9),
                total,
                rep.clipped
            );
            if let Some(advice) = clip_advice(total, opts.gain_db) {
                eprintln!("dsd2pcm: {advice}");
            }
            if rep.gaps.is_empty() {
                ExitCode::SUCCESS
            } else {
                eprintln!("{}", gap_report(&rep.gaps, rep.in_rate));
                ExitCode::from(EXIT_SALVAGED)
            }
        }
        Err(dsd2pcm::Error::Cancelled) if signal.load(Ordering::Relaxed) != 0 => {
            eprintln!("dsd2pcm: interrupted; no output written");
            ExitCode::from(exit_status(signal.load(Ordering::Relaxed)))
        }
        Err(e) => {
            eprintln!("dsd2pcm: {}", failure(&e, &inp, &out));
            ExitCode::FAILURE
        }
    }
}

/// Exit status of a conversion that finished with damage in the input (salvage mode).
const EXIT_SALVAGED: u8 = 3;

/// The warning and the list of gaps of a salvaged conversion, one gap per line, positions
/// in samples (per channel) and seconds of the input.
fn gap_report(gaps: &[dsd2pcm::io::Gap], rate: u32) -> String {
    let secs = |n: u64| n as f64 / f64::from(rate);
    let mut s = format!(
        "dsd2pcm: warning: the input is damaged; converted with {} gap(s), see below",
        gaps.len()
    );
    for g in gaps {
        s += &format!(
            "\n  gap: position {} samples ({:.3} s), length {} samples ({:.3} s), reason: {}",
            g.position,
            secs(g.position),
            g.length,
            secs(g.length),
            g.reason
        );
    }
    s
}

/// The signals that stop a conversion cleanly: SIGINT and SIGTERM (on Windows also Ctrl-Break,
/// as SIGBREAK). The first one sets the returned value to the signal number, and the cancel flag
/// (which the conversion reads at block boundaries) then cancels the conversion, which removes the temporary output file. A second one
/// ends the process at once with the same exit status. Registration failures are ignored:
/// the default action (ending the process) then applies.
fn watch_signals() -> (Arc<AtomicUsize>, Arc<AtomicBool>) {
    use signal_hook::consts::{SIGINT, SIGTERM};
    let got = Arc::new(AtomicUsize::new(0));
    let first = Arc::new(AtomicBool::new(false));
    #[cfg(windows)]
    let signals = [SIGINT, SIGTERM, signal_hook::consts::SIGBREAK];
    #[cfg(not(windows))]
    let signals = [SIGINT, SIGTERM];
    for sig in signals {
        let status = i32::from(exit_status(sig as usize));
        // Registered first, so it sees the flag the first signal sets only from the second
        // signal on.
        let _ = signal_hook::flag::register_conditional_shutdown(sig, status, first.clone());
        let _ = signal_hook::flag::register(sig, first.clone());
        let _ = signal_hook::flag::register_usize(sig, got.clone(), sig as usize);
    }
    (got, first)
}

/// The shell's status for a process ended by a signal: 128 + the signal number (130 for
/// SIGINT, 143 for SIGTERM).
fn exit_status(sig: usize) -> u8 {
    u8::try_from(128 + sig).unwrap_or(128)
}
