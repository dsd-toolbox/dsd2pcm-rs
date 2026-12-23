//! What this crate's readers see in a DSF or DFF file, for a comparison with another reader
//! (`tools/differential/readers.py`).
//!
//! `cargo run --example dsd_dump -- strict|salvage FILE`
//!
//! Prints one line, `RATE CHANNELS SAMPLES`, then the DSD bytes of each channel in turn, the
//! earliest sample in the most significant bit. A refused file prints the reason on standard
//! error and exits with status 1; a usage error exits with status 2.

use dsd2pcm::dff::DffReader;
use dsd2pcm::dsf::DsfReader;
use dsd2pcm::io::DsdRead;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::process::ExitCode;

fn open(path: &str, salvage: bool) -> dsd2pcm::Result<Box<dyn DsdRead>> {
    let mut magic = Vec::new();
    File::open(path)?.take(4).read_to_end(&mut magic)?;
    let file = BufReader::new(File::open(path)?);
    Ok(match (magic == b"FRM8", salvage) {
        (true, false) => Box::new(DffReader::new(file)?),
        (true, true) => Box::new(DffReader::new_salvage(file)?),
        (false, false) => Box::new(DsfReader::new(file)?),
        (false, true) => Box::new(DsfReader::new_salvage(file)?),
    })
}

fn dump(path: &str, salvage: bool) -> dsd2pcm::Result<()> {
    let mut reader = open(path, salvage)?;
    let info = reader.info();
    let mut channels = vec![Vec::new(); usize::from(info.channels)];
    // An odd request size, so the reads do not line up with the file's blocks.
    while reader.read_bytes(10_007, &mut channels)? > 0 {}
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "{} {} {}",
        info.sample_rate, info.channels, info.samples
    )?;
    for channel in &channels {
        out.write_all(channel)?;
    }
    out.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (path, salvage) = match &args[..] {
        [mode, path] if mode == "strict" => (path, false),
        [mode, path] if mode == "salvage" => (path, true),
        _ => {
            eprintln!("usage: dsd_dump strict|salvage FILE");
            return ExitCode::from(2);
        }
    };
    match dump(path, salvage) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
