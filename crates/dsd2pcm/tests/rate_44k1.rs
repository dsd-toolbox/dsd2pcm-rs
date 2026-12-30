//! 44.1 kHz output (the precise filter only), and starting inside a track
//! ([`PcmOptions::start`]) at every output rate.
//!
//! The 44.1 kHz plans are checked against their definition in integers in `decimator`
//! (`plans_match_reference` and the DSD128 and DSD256 twins), their level in `high_rate.rs`.
//! Here: golden hashes, the refusals, the length known before the first sample, and that a
//! conversion from any output sample, or any run of Super Audio CD frames, gives the samples
//! of the whole conversion.

use dsd2pcm::convert::{convert_file, dsd_to_f32, dsd_to_pcm, output_samples};
use dsd2pcm::decimator::{with_simd_level, SimdLevel};
use dsd2pcm::dff::{DffReader, DffWriter};
use dsd2pcm::dsf::{DsfReader, DsfWriter};
use dsd2pcm::frames::{Converter, PcmConfig, PcmOut, Run, FRAME_BYTES_PER_CHANNEL};
use dsd2pcm::io::{DsdInfo, DsdRead, DsdWrite};
use dsd2pcm::wav::{WavFormat, WavWriter};
use dsd2pcm::{ArgumentKind, Cutoff, Error, Filter, PcmOptions, PcmRate, Threads};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::num::NonZeroUsize;
use std::sync::atomic::AtomicBool;

const RATES: [PcmRate; 4] = [
    PcmRate::Hz44100,
    PcmRate::Hz88200,
    PcmRate::Hz176400,
    PcmRate::Hz352800,
];

/// `channels` channels of `bytes` pseudo-random bytes with stretches of full scale (which
/// clip in 24 bits) and of idle.
fn noise(channels: usize, bytes: usize) -> Vec<Vec<u8>> {
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    (0..channels)
        .map(|c| {
            (0..bytes)
                .map(|i| {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    match (i / 700 + c) % 6 {
                        4 => 0xFF,
                        5 => 0x69,
                        _ => s as u8,
                    }
                })
                .collect()
        })
        .collect()
}

/// The first `samples` samples of `data` at `mult` times DSD64's rate, as a DSF file.
fn dsf(mult: u32, data: &[Vec<u8>], samples: u64) -> Vec<u8> {
    let out = Cursor::new(Vec::new());
    let mut w = DsfWriter::new(out, data.len() as u16, 2_822_400 * mult, None).unwrap();
    w.write_bytes(data).unwrap();
    w.finish(samples).unwrap();
    w.into_inner().into_inner()
}

/// `data` as a DFF file (whole bytes).
fn dff(mult: u32, data: &[Vec<u8>]) -> Vec<u8> {
    let out = Cursor::new(Vec::new());
    let mut w = DffWriter::new(out, data.len() as u16, 2_822_400 * mult).unwrap();
    w.write_bytes(data).unwrap();
    w.finish(data[0].len() as u64 * 8).unwrap();
    w.into_inner().into_inner()
}

/// A reader of somebody else's: it has no `skip_bytes` of its own.
struct Plain(DsfReader<Cursor<Vec<u8>>>);

impl DsdRead for Plain {
    fn info(&self) -> DsdInfo {
        self.0.info()
    }
    fn read_bytes(&mut self, max: usize, out: &mut [Vec<u8>]) -> dsd2pcm::Result<usize> {
        self.0.read_bytes(max, out)
    }
}

/// The interleaved `f32` samples of a conversion, and its report's length.
fn floats(r: Box<dyn DsdRead + Send>, opts: &PcmOptions) -> (Vec<f32>, u64) {
    let mut v = Vec::new();
    let mut done = prodash::progress::Discard;
    let stop = AtomicBool::new(false);
    let rep = dsd_to_f32(r, opts, &mut done, &stop, |b| {
        v.extend_from_slice(b);
        Ok(())
    })
    .unwrap();
    (v, rep.out_samples)
}

/// The 24-bit sample bytes of a conversion and its clip counts.
fn pcm(r: Box<dyn DsdRead + Send>, opts: &PcmOptions) -> (Vec<u8>, Vec<u64>) {
    let ch = r.info().channels;
    let out = Cursor::new(Vec::new());
    let mut w = WavWriter::new(out, WavFormat::I24, ch, opts.rate.hz()).unwrap();
    let at = w.data_offset() as usize;
    let rep = dsd_to_pcm(r, &mut w, opts).unwrap();
    let samples = rep.out_samples as usize * usize::from(ch) * 3;
    w.finish().unwrap();
    let mut file = w.into_inner().into_inner();
    file.truncate(at + samples);
    (file.split_off(at), rep.clipped)
}

fn sha(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// The same bytes on one thread and on three and at every SIMD level, and their golden hash,
/// for DSD64, DSD128 and DSD256.
#[test]
fn golden_hashes_at_44k1() {
    let mut got = Vec::new();
    for mult in [1u32, 2, 4] {
        // Long enough at every input rate for passes in lanes (4096 outputs).
        let bytes = 40_000 * mult as usize;
        let file = dsf(mult, &noise(2, bytes), bytes as u64 * 8);
        let mut first: Option<String> = None;
        for level in SimdLevel::available() {
            for threads in [
                Threads::Single,
                Threads::Count(NonZeroUsize::new(3).unwrap()),
            ] {
                let opts = PcmOptions::new(PcmRate::Hz44100).with_threads(threads);
                let r = Box::new(DsfReader::new(Cursor::new(file.clone())).unwrap());
                let h = sha(&with_simd_level(level, || pcm(r, &opts).0).unwrap());
                let want = first.get_or_insert_with(|| h.clone());
                assert_eq!(&h, want, "x{mult} {level:?} {threads:?}");
            }
        }
        got.push(first.unwrap());
    }
    assert_eq!(got, GOLDEN, "golden hashes of DSD64, DSD128 and DSD256");
}

/// Computed on the tree that added the rate; the same at every SIMD level and thread count.
const GOLDEN: [&str; 3] = [
    "ea7d86f77a90761260abac16e23d2ee7ca6ba9110fda3fbf621214c68e1be843",
    "b4d6ddbf300f7c8b490d6dd6121d1df47ae0386bd63420a3e92d0cbd4a1f0c7d",
    "0857c362cb5a60a59b6457abef958c352440f521dcb2996dda99362d9c79c265",
];

/// From any output sample on, a conversion gives the samples of the whole one bit for bit, and
/// exactly as many as `output_samples` says beforehand: every input and output rate, DSF and
/// DFF (with and without salvage mode) and a reader that cannot skip, on one thread and three.
#[test]
fn a_start_inside_gives_the_samples_of_the_whole() {
    let ch = 2;
    for mult in [1u32, 2, 4] {
        // More than two blocks as one thread reads them (64 KiB per channel), and not a
        // whole number of bytes, DSF blocks or output samples.
        let bytes = 150_001;
        let data = noise(ch, bytes);
        let samples = bytes as u64 * 8;
        let short = samples - 3;
        let dsf = dsf(mult, &data, short);
        let dff = dff(mult, &data);
        for rate in RATES {
            let single = PcmOptions::new(rate).with_threads(Threads::Single);
            let threads = Threads::Count(NonZeroUsize::new(3).unwrap());
            let open = |kind: usize| -> Box<dyn DsdRead + Send> {
                let (dsf, dff) = (Cursor::new(dsf.clone()), Cursor::new(dff.clone()));
                match kind {
                    0 => Box::new(DsfReader::new(dsf).unwrap()),
                    1 => Box::new(DsfReader::new_salvage(dsf).unwrap()),
                    2 => Box::new(Plain(DsfReader::new(dsf).unwrap())),
                    3 => Box::new(DffReader::new(dff).unwrap()),
                    _ => Box::new(DffReader::new_salvage(dff).unwrap()),
                }
            };
            for kind in 0..5 {
                let (whole, n) = floats(open(kind), &single);
                let declared = if kind < 3 { short } else { samples };
                assert_eq!(
                    n,
                    declared.div_ceil(64 * u64::from(mult) * 44_100 / u64::from(rate.hz()))
                );
                assert_eq!(whole.len() as u64, n * ch as u64);
                for start in [0, 1, 2, 77, n / 3, n / 2 + 1, n - 2, n - 1, n] {
                    for t in [Threads::Single, threads] {
                        let opts = single.with_threads(t).with_start(start);
                        let r = open(kind);
                        let len = output_samples(&r.info(), &opts).unwrap();
                        let (got, told) = floats(r, &opts);
                        assert_eq!((len, told), (n - start, n - start));
                        assert!(
                            got == whole[start as usize * ch..],
                            "x{mult} {rate:?} reader {kind} start {start} {t:?}"
                        );
                    }
                }
            }
        }
    }
}

/// The 24-bit output from a start, and its clip counts, which are those of its own samples.
#[test]
fn a_start_inside_counts_its_own_clipped_samples() {
    let bytes = 30_000;
    let file = dsf(1, &noise(1, bytes), bytes as u64 * 8);
    let open = || Box::new(DsfReader::new(Cursor::new(file.clone())).unwrap());
    let opts = PcmOptions::new(PcmRate::Hz44100).with_gain_db(6.0);
    let (whole, clipped) = pcm(open(), &opts);
    assert!(clipped[0] > 0);
    let at =
        |v: &[u8], i: usize| i32::from_le_bytes([0, v[3 * i], v[3 * i + 1], v[3 * i + 2]]) >> 8;
    // An odd start right after a sample at full scale: that one is computed, not counted.
    let n = whole.len() / 3;
    let start = (1..n)
        .step_by(2)
        .find(|&i| at(&whole, i - 1) == 8_388_607)
        .unwrap();
    let (rest, c) = pcm(open(), &opts.with_start(start as u64));
    assert!(rest == whole[3 * start..]);
    // One sample earlier, it is counted.
    let (_, before) = pcm(open(), &opts.with_start(start as u64 - 1));
    assert_eq!(before[0], c[0] + 1);
}

/// Runs of frames with their neighbours, from any frame on, give the bytes of the whole area,
/// and the whole area those of the file conversion.
#[test]
fn frame_runs_at_44k1_give_the_bytes_of_the_whole() {
    let (ch, frames) = (2usize, 9usize);
    let data = noise(ch, frames * FRAME_BYTES_PER_CHANNEL);
    let area: Vec<u8> = (0..data[0].len())
        .flat_map(|i| data.iter().map(move |c| c[i]))
        .collect();
    let file = dsf(1, &data, data[0].len() as u64 * 8);
    let r = Box::new(DsfReader::new(Cursor::new(file)).unwrap());
    let (whole, _) = pcm(r, &PcmOptions::new(PcmRate::Hz44100));
    let list: Vec<&[u8]> = area.chunks_exact(FRAME_BYTES_PER_CHANNEL * ch).collect();
    for level in SimdLevel::available() {
        let cfg = PcmConfig::new(PcmRate::Hz44100, Cutoff::Standard, ch as u8);
        let mut conv = with_simd_level(level, || Converter::new(cfg))
            .unwrap()
            .unwrap();
        assert_eq!(conv.samples_per_frame(), 588);
        assert!(conv.context_bytes() < FRAME_BYTES_PER_CHANNEL);
        let size = 588 * ch * 3;
        for first in 0..frames {
            for n in 1..=frames - first {
                let run = Run::new(&list[first..first + n])
                    .with_before(first.checked_sub(1).map(|p| list[p]))
                    .with_after(list.get(first + n).copied());
                let mut out = vec![0u8; n * size];
                conv.convert(run, PcmOut::S24le(&mut out), None).unwrap();
                assert!(
                    out == whole[first * size..(first + n) * size],
                    "{level:?} frames {first} + {n}"
                );
            }
        }
    }
}

/// Idle input is exact silence at 44.1 kHz too.
#[test]
fn idle_is_exact_zero_at_44k1() {
    for mult in [1u32, 2, 4] {
        let file = dsf(mult, &[vec![0x69u8; 20_000]], 160_000);
        let r = Box::new(DsfReader::new(Cursor::new(file)).unwrap());
        let (v, _) = floats(r, &PcmOptions::new(PcmRate::Hz44100));
        assert!(!v.is_empty() && v.iter().all(|&x| x == 0.0), "x{mult}");
    }
}

fn kind(e: Error) -> ArgumentKind {
    match e {
        Error::InvalidArgument(a) => a.kind(),
        e => panic!("{e}"),
    }
}

/// 44.1 kHz has one filter and one response; a start is refused past the end and with the
/// pysacd filter, before a file is written.
#[test]
#[cfg_attr(miri, ignore = "file I/O")]
fn refusals() {
    let info = DsdInfo::new(2, 2_822_400, 6400);
    let o = PcmOptions::new(PcmRate::Hz44100);
    assert_eq!(output_samples(&info, &o).unwrap(), 100);
    assert_eq!(output_samples(&info, &o.with_start(100)).unwrap(), 0);
    let bad = |o: &PcmOptions| kind(output_samples(&info, o).unwrap_err());
    assert_eq!(bad(&o.with_filter(Filter::Fast)), ArgumentKind::Filter);
    assert_eq!(bad(&o.with_filter(Filter::Pysacd)), ArgumentKind::Filter);
    assert_eq!(bad(&o.with_cutoff(Cutoff::Low)), ArgumentKind::Filter);
    assert_eq!(bad(&o.with_cutoff(Cutoff::Wide)), ArgumentKind::Filter);
    assert_eq!(bad(&o.with_start(101)), ArgumentKind::Buffer);
    let py = PcmOptions::new(PcmRate::Hz88200).with_filter(Filter::Pysacd);
    assert_eq!(output_samples(&info, &py).unwrap(), 200);
    assert_eq!(bad(&py.with_start(1)), ArgumentKind::Filter);

    let d = tempfile::tempdir().unwrap();
    let (i, out) = (d.path().join("in.dsf"), d.path().join("out.wav"));
    std::fs::write(&i, dsf(1, &noise(1, 800), 6400)).unwrap();
    assert_eq!(
        kind(convert_file(&i, &out, &o.with_start(101)).unwrap_err()),
        ArgumentKind::Buffer
    );
    assert!(!out.exists());
    // From a start, the file holds the rest of the samples and says so.
    let rep = convert_file(&i, &out, &o.with_start(40)).unwrap();
    assert_eq!(rep.out_samples, 60);
    let len = std::fs::metadata(&out).unwrap().len();
    assert_eq!(len, dsd2pcm::wav::header_len(WavFormat::I24, 1) + 60 * 3);
}
