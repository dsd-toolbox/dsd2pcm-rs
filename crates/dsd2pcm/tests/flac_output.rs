//! FLAC output against WAV output (feature `flac-encode`): the same conversion written both
//! ways must hold the same samples, bit for bit, and the FLAC file's own MD5 must be right.
//!
//! Three judges that share no code with the encoder: claxon decodes every file on every
//! platform; the MD5 is computed here with the crate `md-5`; and the reference tool `flac`
//! (libFLAC) tests and decodes the files where it is installed. With `DSD2PCM_NEED_FLAC=1`, as
//! in CI and in the release builds, a missing `flac` is a failure.
#![cfg(all(not(miri), feature = "flac", feature = "flac-encode"))]

use dsd2pcm::dsf::DsfWriter;
use dsd2pcm::io::DsdWrite;
use dsd2pcm::{convert_file_to, Cutoff, Filter, OutputFormat, OutputOptions, PcmOptions, PcmRate};
use md5::{Digest as _, Md5};
use sha2::Sha256;
use std::fs;
use std::io::{BufWriter, Cursor};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

const RATES: [PcmRate; 3] = [PcmRate::Hz88200, PcmRate::Hz176400, PcmRate::Hz352800];

/// One channel of a second-order delta-sigma modulation: a tone of its own, `amp` of full scale,
/// with a pause of DSD silence in the middle.
fn channel(mult: u32, c: u32, bytes: usize, amp: f64) -> Vec<u8> {
    let step = std::f64::consts::TAU * f64::from(400 + 731 * c) / f64::from(2_822_400 * mult);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    (0..bytes)
        .map(|i| {
            if (bytes / 3..bytes / 2).contains(&i) {
                return 0x69;
            }
            (0..8).fold(0u8, |byte, k| {
                let x = amp * (step * (i * 8 + k) as f64).sin();
                let bit = b >= 0.0;
                let q = if bit { 1.0 } else { -1.0 };
                a = (a + x - q).clamp(-4.0, 4.0);
                b = (b + a - q).clamp(-8.0, 8.0);
                byte << 1 | u8::from(bit)
            })
        })
        .collect()
}

/// Writes a DSF file of `ch` channels, `bits` samples each.
fn dsf(path: &Path, mult: u32, ch: u16, bits: u64, amp: f64) {
    let bytes = bits.div_ceil(8) as usize;
    let data: Vec<Vec<u8>> = (0..u32::from(ch))
        .map(|c| channel(mult, c, bytes, amp))
        .collect();
    let f = BufWriter::new(fs::File::create(path).unwrap());
    let mut w = DsfWriter::new(f, ch, 2_822_400 * mult, None).unwrap();
    w.write_bytes(&data).unwrap();
    w.finish(bits).unwrap();
}

/// Converts `input` as WAV and as FLAC; returns the WAV's sample bytes and the FLAC file.
fn both(dir: &Path, input: &Path, opts: &PcmOptions, level: u8) -> (Vec<u8>, Vec<u8>, Vec<u64>) {
    let run = |name: &str, o: OutputOptions| {
        let out = dir.join(name);
        let mut p = prodash::progress::Discard;
        let r = convert_file_to(input, &out, opts, &o, &mut p, &AtomicBool::new(false)).unwrap();
        (fs::read(&out).unwrap(), r)
    };
    let (wav, a) = run("o.wav", OutputOptions::default());
    let flac = OutputOptions::default()
        .with_format(OutputFormat::Flac)
        .with_flac_compression(level);
    let (flac, b) = run("o.flac", flac);
    assert_eq!(a.out_samples, b.out_samples);
    assert_eq!(a.clipped, b.clipped);
    let at = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
    let len = u32::from_le_bytes(wav[at - 4..at].try_into().unwrap()) as usize;
    (wav[at..at + len].to_vec(), flac, b.clipped)
}

/// The FLAC file's samples as 24-bit little-endian bytes, decoded by claxon.
fn claxon_bytes(flac: &[u8]) -> Result<Vec<u8>, String> {
    let mut r = claxon::FlacReader::new(Cursor::new(flac)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for s in r.samples() {
        let s = s.map_err(|e| e.to_string())?;
        out.extend_from_slice(&s.to_le_bytes()[..3]);
    }
    Ok(out)
}

/// Everything one FLAC file must fulfil against the WAV samples `pcm`; an error text otherwise.
fn check(pcm: &[u8], flac: &[u8], ch: u16, rate: u32) -> Result<(), String> {
    let info = flac.get(8..42).ok_or("no STREAMINFO")?;
    if &flac[..4] != b"fLaC" || flac[4] != 0 {
        return Err("the stream header".into());
    }
    let word = u64::from_be_bytes(info[10..18].try_into().unwrap());
    let frames = pcm.len() as u64 / (3 * u64::from(ch));
    let want = u64::from(rate) << 44 | u64::from(ch - 1) << 41 | 23 << 36 | frames;
    if word != want {
        return Err(format!("STREAMINFO says {word:#x}, not {want:#x}"));
    }
    if info[18..] != Md5::digest(pcm)[..] {
        return Err("the MD5 in the header is not that of the WAV's samples".into());
    }
    if claxon_bytes(flac)? != pcm {
        return Err("claxon decodes other samples than the WAV holds".into());
    }
    reference_tool(pcm, flac)
}

/// `flac -t` and `flac -d`, where the tool is installed.
fn reference_tool(pcm: &[u8], flac: &[u8]) -> Result<(), String> {
    if Command::new("flac").arg("--version").output().is_err() {
        let need = std::env::var_os("DSD2PCM_NEED_FLAC").is_some();
        return if need {
            Err("the `flac` tool is not installed".into())
        } else {
            Ok(())
        };
    }
    let d = tempfile::tempdir().unwrap();
    let (f, raw) = (d.path().join("t.flac"), d.path().join("t.raw"));
    fs::write(&f, flac).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new("flac").args(args).arg(&f).output().unwrap();
        if o.status.success() {
            Ok(())
        } else {
            Err(format!(
                "flac {args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            ))
        }
    };
    // `-w`: a warning is an error too. A total of 0 samples means "unknown" in FLAC, so a file
    // without audio gives a warning by design.
    run(if pcm.is_empty() {
        &["-t", "-s"]
    } else {
        &["-t", "-s", "-w"]
    })?;
    let raw_s = raw.to_str().unwrap();
    let raw_args = ["--force-raw-format", "--endian=little", "--sign=signed"];
    run(&[&["-d", "-s", "-f", "-o", raw_s][..], &raw_args].concat())?;
    if fs::read(&raw).unwrap() == pcm {
        Ok(())
    } else {
        Err("libFLAC decodes other samples than the WAV holds".into())
    }
}

/// Every filter, cutoff and rate the converter takes.
fn conversions() -> Vec<PcmOptions> {
    let mut v = Vec::new();
    for rate in RATES {
        for filter in [Filter::Precise, Filter::Fast, Filter::Pysacd] {
            for cutoff in [Cutoff::Low, Cutoff::Standard, Cutoff::Wide] {
                let o = PcmOptions::new(rate)
                    .with_filter(filter)
                    .with_cutoff(cutoff);
                if dsd2pcm::convert::check_options(&o).is_ok() {
                    v.push(o);
                }
            }
        }
    }
    v
}

#[test]
fn every_filter_cutoff_and_rate() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("i.dsf");
    dsf(&input, 1, 2, 2_822_400 / 5, 0.5);
    let all = conversions();
    assert!(all.len() >= 18, "{} settings", all.len());
    for o in all {
        let (pcm, flac, _) = both(d.path(), &input, &o, 5);
        check(&pcm, &flac, 2, o.rate.hz()).unwrap_or_else(|e| panic!("{o:?}: {e}"));
    }
}

#[test]
fn every_channel_count_level_and_dsd_rate() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("i.dsf");
    for ch in 1..=6 {
        for mult in [1, 2, 4] {
            dsf(&input, mult, ch, u64::from(2_822_400 * mult) / 12, 0.5);
            let o = PcmOptions::new(RATES[usize::from(ch) % 3]);
            for level in if mult == 1 { 0..=8 } else { 5..=5 } {
                let (pcm, flac, _) = both(d.path(), &input, &o, level);
                check(&pcm, &flac, ch, o.rate.hz())
                    .unwrap_or_else(|e| panic!("{ch} ch, DSD{}, level {level}: {e}", 64 * mult));
            }
        }
    }
}

/// Around the encoder's block of 4096 samples, down to one sample and none.
#[test]
fn short_and_uneven_lengths() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("i.dsf");
    let o = PcmOptions::new(PcmRate::Hz88200);
    for frames in [
        0u64, 1, 2, 15, 16, 17, 4095, 4096, 4097, 8191, 8192, 8193, 16_385,
    ] {
        dsf(&input, 1, 2, frames * 32, 0.5);
        let (pcm, flac, _) = both(d.path(), &input, &o, 5);
        assert_eq!(pcm.len() as u64, frames * 6, "the WAV of {frames} frames");
        check(&pcm, &flac, 2, 88_200).unwrap_or_else(|e| panic!("{frames} frames: {e}"));
    }
}

#[test]
fn gain_and_clipping() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("i.dsf");
    dsf(&input, 1, 2, 2_822_400 / 5, 0.8);
    for (gain, clips) in [(-90.0, false), (-3.0, false), (6.0, true), (24.0, true)] {
        for filter in [Filter::Precise, Filter::Fast, Filter::Pysacd] {
            let o = PcmOptions::new(PcmRate::Hz176400)
                .with_filter(filter)
                .with_gain_db(gain);
            let (pcm, flac, clipped) = both(d.path(), &input, &o, 5);
            assert_eq!(
                clipped.iter().any(|&c| c > 0),
                clips,
                "{gain} dB: {clipped:?}"
            );
            check(&pcm, &flac, 2, 176_400).unwrap_or_else(|e| panic!("{gain} dB {filter:?}: {e}"));
        }
    }
}

/// The checks find a fault: another sample, a cut file, a wrong MD5, another encoder's stream
/// of other samples. Without this a check that never fails would look the same as a good file.
#[test]
fn the_checks_find_planted_faults() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("i.dsf");
    dsf(&input, 1, 2, 2_822_400 / 10, 0.5);
    let o = PcmOptions::new(PcmRate::Hz88200);
    let (pcm, flac, _) = both(d.path(), &input, &o, 5);
    check(&pcm, &flac, 2, 88_200).unwrap();
    let mut other = pcm.clone();
    other[pcm.len() / 2] ^= 1;
    assert!(
        check(&other, &flac, 2, 88_200).is_err(),
        "one bit of one sample"
    );
    assert!(reference_tool(&other, &flac).is_err() || Command::new("flac").output().is_err());
    let mut bad = flac.clone();
    bad[30] ^= 1;
    assert!(check(&pcm, &bad, 2, 88_200).is_err(), "the MD5");
    let mut bad = flac.clone();
    let at = flac.len() / 2;
    bad[at] ^= 4;
    assert!(check(&pcm, &bad, 2, 88_200).is_err(), "a byte of a frame");
    assert!(
        check(&pcm, &flac[..flac.len() - 40], 2, 88_200).is_err(),
        "a cut file"
    );
    let (_, louder, _) = both(d.path(), &input, &o.with_gain_db(0.01), 5);
    assert!(check(&pcm, &louder, 2, 88_200).is_err(), "0.01 dB louder");
}

/// The same bytes on every platform: the encoder's decisions use the crate `libm`, not the
/// system's functions, and the same code runs with and without AVX2 decisions.
#[test]
fn the_same_bytes_on_every_platform() {
    let d = tempfile::tempdir().unwrap();
    let input = d.path().join("i.dsf");
    // Integer input only, so that the test signal itself is the same everywhere.
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let data: Vec<Vec<u8>> = (0..2)
        .map(|c| {
            (0..60_000u32)
                .map(|i| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    match (i / (900 + 700 * c)) % 4 {
                        0 => 0x69,
                        1 => 0xB5 ^ (x as u8 & 0x18),
                        2 => 0x96,
                        _ => 0x4A ^ (x as u8 & 0x42),
                    }
                })
                .collect()
        })
        .collect();
    let mut w = DsfWriter::new(fs::File::create(&input).unwrap(), 2, 2_822_400, None).unwrap();
    w.write_bytes(&data).unwrap();
    w.finish(480_000).unwrap();
    let mut all = Sha256::new();
    for rate in RATES {
        for level in [0, 5, 8] {
            let (pcm, flac, _) = both(d.path(), &input, &PcmOptions::new(rate), level);
            check(&pcm, &flac, 2, rate.hz()).unwrap();
            all.update(&flac);
        }
    }
    let got: String = all.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        got,
        "d3c2f427f0271547b62266baee3dcf807d570946b167e4777aa4531fd94bf172"
    );
}
