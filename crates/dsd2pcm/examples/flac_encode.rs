//! Speed and size of this crate's FLAC writer against the `flac` command-line tool at the
//! same compression level, file to file, on the 24-bit PCM of one DSD64 file.
//!
//! `cargo run --release --features flac-encode --example flac_encode -- FILE.dsf`: converts
//! FILE to a WAV at 88.2, 176.4 and 352.8 kHz, then encodes each WAV at levels 0, 5 and 8 with
//! both, each reading the WAV and writing a FLAC file, on one thread, without padding or seek
//! table. It checks that both files declare the same format, length and audio MD5, and
//! prints the speed as a multiple of real time (best of three runs) and the file sizes.
//! The tool's time includes starting its process. With `BENCH_OURS_FIRST=1` in the
//! environment, dsd2pcm is timed first. Needs `flac` on the PATH; the files are in a
//! temporary directory (`TMPDIR`), removed at the end.

#[cfg(feature = "flac-encode")]
mod bench {
    use dsd2pcm::convert::dsd_to_pcm;
    use dsd2pcm::dsf::DsfReader;
    use dsd2pcm::flac_write::{create_flac_file, FlacBits, FlacOptions};
    use dsd2pcm::io::DsdRead;
    use dsd2pcm::wav::{WavFormat, WavWriter};
    use dsd2pcm::{PcmOptions, PcmRate};
    use std::fs::File;
    use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom};
    use std::path::Path;
    use std::process::Command;
    use std::time::Instant;

    /// Frames read from the WAV and given to the writer at a time.
    const READ_FRAMES: usize = 1 << 14;

    fn best(f: impl Fn()) -> f64 {
        (0..3)
            .map(|_| {
                let s = Instant::now();
                f();
                s.elapsed().as_secs_f64()
            })
            .fold(f64::MAX, f64::min)
    }

    /// Rate, channels, bits, length and audio MD5 from STREAMINFO, and the file's size.
    fn stream(path: &Path) -> ([u8; 24], u64) {
        let mut head = [0u8; 42];
        let mut f = File::open(path).unwrap();
        f.read_exact(&mut head).unwrap();
        assert_eq!(&head[..4], b"fLaC");
        assert!(head[26..].iter().any(|&b| b != 0), "no MD5 in {path:?}");
        (head[18..].try_into().unwrap(), f.metadata().unwrap().len())
    }

    pub fn main() {
        let input = std::env::args_os()
            .nth(1)
            .expect("usage: flac_encode FILE.dsf");
        let ours_first = std::env::var_os("BENCH_OURS_FIRST").is_some_and(|v| v == "1");
        let version = Command::new("flac")
            .arg("--version")
            .output()
            .expect("the `flac` tool must be on the PATH");
        let version = String::from_utf8_lossy(&version.stdout).trim().to_owned();
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("in.wav");
        let tool_out = dir.path().join("tool.flac");
        let ours_out = dir.path().join("ours.flac");

        println!(
            "{}: against {version}; speed in x real time (best of 3)",
            Path::new(&input).display()
        );
        println!("rate    level       flac-tool           ours  flac-tool-bytes     ours-bytes");
        for rate in [PcmRate::Hz88200, PcmRate::Hz176400, PcmRate::Hz352800] {
            let r = DsfReader::new(BufReader::new(File::open(&input).unwrap())).unwrap();
            let ch = r.info().channels;
            let out = BufWriter::new(File::create(&wav).unwrap());
            let mut w = WavWriter::new(out, WavFormat::I24, ch, rate.hz()).unwrap();
            dsd_to_pcm(Box::new(r), &mut w, &PcmOptions::new(rate)).unwrap();
            w.finish().unwrap();
            let offset = w.data_offset();
            drop(w);
            let frame = usize::from(ch) * 3;
            // A RIFF pad byte may follow the data: whole frames only.
            let frames = (std::fs::metadata(&wav).unwrap().len() - offset) / frame as u64;
            let audio = frames as f64 / f64::from(rate.hz());

            for level in [0u8, 5, 8] {
                let tool = || {
                    let status = Command::new("flac")
                        .args(["--silent", "--force", "--no-padding", "--no-seektable"])
                        .arg(format!("-{level}"))
                        .arg("-o")
                        .args([&tool_out, &wav])
                        .status()
                        .unwrap();
                    assert!(status.success(), "flac: {status}");
                };
                let mut options = FlacOptions::default();
                options.compression = level;
                let ours = || {
                    let mut f = File::open(&wav).unwrap();
                    f.seek(SeekFrom::Start(offset)).unwrap();
                    let mut left = frames as usize * frame;
                    let mut buf = vec![0u8; READ_FRAMES * frame];
                    let (bits, hz) = (FlacBits::B24, rate.hz());
                    create_flac_file(&ours_out, false, bits, ch, hz, &options, |w| {
                        while left > 0 {
                            let n = left.min(buf.len());
                            f.read_exact(&mut buf[..n])?;
                            w.write_s24le(&buf[..n])?;
                            left -= n;
                        }
                        Ok(())
                    })
                    .unwrap();
                };
                let (t_tool, t_ours) = if ours_first {
                    let o = best(ours);
                    (best(tool), o)
                } else {
                    let t = best(tool);
                    (t, best(ours))
                };
                let (tool_info, tool_len) = stream(&tool_out);
                let (ours_info, ours_len) = stream(&ours_out);
                assert_eq!(tool_info, ours_info, "stream differs: {rate:?} -{level}");
                println!(
                    "{:<7} {:<5} {:>15.1} {:>14.1} {:>16} {:>14}",
                    rate.hz(),
                    format!("-{level}"),
                    audio / t_tool,
                    audio / t_ours,
                    tool_len,
                    ours_len
                );
            }
        }
    }
}

#[cfg(feature = "flac-encode")]
fn main() {
    bench::main();
}

#[cfg(not(feature = "flac-encode"))]
fn main() {
    eprintln!("flac_encode: build with --features flac-encode");
    std::process::exit(2);
}
