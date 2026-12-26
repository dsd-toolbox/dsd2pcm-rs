//! Floating-point output (`WavFormat::F32` and `F64`, `PcmOut::F32` and `F64`,
//! `dsd_to_f32` and `dsd_to_f64`) against the 24-bit output that the golden hashes pin: the
//! 24-bit samples are the float samples rounded half to even and clamped, so the floats are
//! the filter's own samples; every way to get them gives the same bits, on any thread count
//! and at every SIMD level.
#![cfg(not(miri))]

use dsd2pcm::convert::{dsd_to_f32, dsd_to_f64, dsd_to_pcm_with};
use dsd2pcm::decimator::{with_simd_level, SimdLevel};
use dsd2pcm::dsf::{DsfReader, DsfWriter};
use dsd2pcm::frames::{Converter, Gain, PcmConfig, PcmOut, Run, FRAME_BYTES_PER_CHANNEL};
use dsd2pcm::io::DsdWrite;
use dsd2pcm::wav::{WavFormat, WavWriter};
use dsd2pcm::{Error, Filter, PcmOptions, PcmRate, Report, Threads, UnsupportedKind};
use std::io::Cursor;
use std::sync::atomic::AtomicBool;

const CH: usize = 2;
const FRAMES: usize = 9;
const RATES: [PcmRate; 3] = [PcmRate::Hz88200, PcmRate::Hz176400, PcmRate::Hz352800];

/// One channel: noise, then full scale (which clips in 24 bits), then the idle pattern.
fn channel(c: usize, bytes: usize) -> Vec<u8> {
    let mut s = 0x9E37_79B9_7F4A_7C15u64 ^ c as u64;
    (0..bytes)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            match i * 8 / bytes {
                5 => 0xFF,
                6 => 0x69,
                _ => s as u8,
            }
        })
        .collect()
}

fn reader(mult: usize) -> Box<DsfReader<Cursor<Vec<u8>>>> {
    let data: Vec<Vec<u8>> = (0..CH)
        .map(|c| channel(c, FRAMES * FRAME_BYTES_PER_CHANNEL * mult))
        .collect();
    let rate = 2_822_400 * mult as u32;
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), CH as u16, rate, None).unwrap();
    w.write_bytes(&data).unwrap();
    w.finish(data[0].len() as u64 * 8).unwrap();
    let file = w.into_inner().into_inner();
    Box::new(DsfReader::new(Cursor::new(file)).unwrap())
}

/// The sample bytes of a conversion into a WAV of `format`.
fn wav(mult: usize, opts: &PcmOptions, format: WavFormat) -> Result<(Vec<u8>, Report), Error> {
    let mut w = WavWriter::new(Cursor::new(Vec::new()), format, CH as u16, opts.rate.hz())?;
    let at = w.data_offset() as usize;
    let rep = dsd_to_pcm_with(
        reader(mult),
        &mut w,
        opts,
        &mut prodash::progress::Discard,
        &AtomicBool::new(false),
    )?;
    let len = rep.out_samples as usize * CH * format.bytes();
    w.finish()?;
    let file = w.into_inner().into_inner();
    Ok((file[at..at + len].to_vec(), rep))
}

fn f64s(bytes: &[u8]) -> Vec<f64> {
    bytes
        .chunks_exact(8)
        .map(|b| f64::from_le_bytes(b.try_into().unwrap()))
        .collect()
}

fn f32s(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect()
}

fn i24s(bytes: &[u8]) -> Vec<i32> {
    bytes
        .chunks_exact(3)
        .map(|b| i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8)
        .collect()
}

fn bits32(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn bits64(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// `f` holds the samples that `q` rounds: exactly, or within the dither of pysacd's quantiser.
fn check_against_24(f: &[f64], q: &[i32], filter: Filter, what: &str) {
    assert_eq!(f.len(), q.len(), "{what}");
    for (i, (&f, &q)) in f.iter().zip(q).enumerate() {
        if filter == Filter::Pysacd {
            let want = (f * 8_388_607.0).clamp(-8_388_608.0, 8_388_607.0);
            assert!((want - f64::from(q)).abs() <= 1.51, "{what}: sample {i}");
        } else {
            let want = (f * 8_388_608.0).round_ties_even();
            let want = want.clamp(-8_388_608.0, 8_388_607.0) as i32;
            assert_eq!(want, q, "{what}: sample {i}");
        }
    }
}

fn cases() -> Vec<(usize, PcmOptions)> {
    let mut v = Vec::new();
    for rate in RATES {
        for gain in [0.0, 5.5] {
            let o = PcmOptions::new(rate).with_gain_db(gain);
            v.push((1, o));
            v.push((1, o.with_filter(Filter::Fast)));
            if rate != PcmRate::Hz352800 {
                v.push((1, o.with_filter(Filter::Pysacd)));
            }
            v.push((2, o));
            v.push((4, o));
        }
    }
    v
}

#[test]
fn whole_conversions_hold_the_samples_that_24_bits_round() {
    for (mult, opts) in cases() {
        let what = format!("DSD{} {opts:?}", 64 * mult);
        let single = opts.with_threads(Threads::Single);
        let (q, q_rep) = wav(mult, &single, WavFormat::I24).unwrap();
        let (d, d_rep) = wav(mult, &single, WavFormat::F64).unwrap();
        let (s, s_rep) = wav(mult, &single, WavFormat::F32).unwrap();
        let wide = f64s(&d);
        check_against_24(&wide, &i24s(&q), opts.filter, &what);
        // `f32` is `f64` rounded once.
        let narrow: Vec<f32> = wide.iter().map(|&v| v as f32).collect();
        assert_eq!(bits32(&narrow), bits32(&f32s(&s)), "{what}");
        // Above full scale nothing is cut, and nothing is counted as cut.
        assert_eq!(d_rep.clipped, [0; CH], "{what}");
        assert_eq!(s_rep.clipped, [0; CH], "{what}");
        if opts.gain_db > 0.0 {
            assert!(q_rep.clipped.iter().all(|&n| n > 0), "{what}");
            assert!(wide.iter().any(|&v| v > 1.5), "{what}");
        }
        assert!(
            !wide.iter().any(|v| v.to_bits() == (-0.0f64).to_bits()),
            "{what}: a negative zero"
        );
        // All threads and the block interface give the same samples.
        assert!(wav(mult, &opts, WavFormat::F32).unwrap().0 == s, "{what}");
        let stop = AtomicBool::new(false);
        let none = &mut prodash::progress::Discard;
        let mut got = Vec::new();
        let rep = dsd_to_f32(reader(mult), &opts, none, &stop, |b| {
            assert!(!b.is_empty() && b.len() % CH == 0);
            got.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
        assert_eq!(bits32(&got), bits32(&f32s(&s)), "{what}");
        assert_eq!(rep.out_samples, s_rep.out_samples);
        let mut got = Vec::new();
        dsd_to_f64(reader(mult), &opts, none, &stop, |b| {
            got.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
        assert_eq!(bits64(&got), bits64(&wide), "{what}");
    }
}

#[test]
fn every_simd_level_gives_the_same_bits() {
    for (mult, opts) in cases() {
        let opts = opts.with_threads(Threads::Single);
        let want = wav(mult, &opts, WavFormat::F64).unwrap().0;
        for level in SimdLevel::available() {
            let got = with_simd_level(level, || wav(mult, &opts, WavFormat::F64).unwrap().0);
            assert!(got.unwrap() == want, "DSD{} {opts:?} {level:?}", 64 * mult);
        }
    }
}

#[test]
fn frame_runs_give_the_samples_of_the_whole_file() {
    let chans: Vec<Vec<u8>> = (0..CH)
        .map(|c| channel(c, FRAMES * FRAME_BYTES_PER_CHANNEL))
        .collect();
    let area: Vec<u8> = (0..chans[0].len() * CH)
        .map(|i| chans[i % CH][i / CH])
        .collect();
    let fb = FRAME_BYTES_PER_CHANNEL * CH;
    for (mult, opts) in cases() {
        if mult != 1 {
            continue;
        }
        let what = format!("{opts:?}");
        let single = opts.with_threads(Threads::Single);
        let want = f64s(&wav(1, &single, WavFormat::F64).unwrap().0);
        let config = PcmConfig::new(opts.rate, opts.cutoff, CH as u8)
            .with_filter(opts.filter)
            .with_gain(Gain::from_db(opts.gain_db).unwrap());
        let mut c = Converter::new(config).unwrap();
        let mut all = vec![f64::NAN; want.len()];
        let mut fc = [7u64; FRAMES];
        let stats = c
            .convert(Run::new(&area[..]), PcmOut::F64(&mut all), Some(&mut fc))
            .unwrap();
        assert_eq!(bits64(&all), bits64(&want), "{what}");
        assert_eq!((stats.clipped_total(), fc), (0, [0; FRAMES]), "{what}");
        // Frame by frame, each with its neighbours, in `f32`.
        let spf = c.samples_per_frame() * CH;
        let list: Vec<&[u8]> = area.chunks_exact(fb).collect();
        let mut one = vec![f32::NAN; spf];
        for (t, frame) in list.iter().enumerate() {
            let run = Run::new(*frame)
                .with_before(t.checked_sub(1).map(|p| list[p]))
                .with_after(list.get(t + 1).copied())
                .at_frame(t as u64);
            c.convert(run, PcmOut::F32(&mut one), None).unwrap();
            let w: Vec<f32> = want[t * spf..][..spf].iter().map(|&v| v as f32).collect();
            assert_eq!(bits32(&one), bits32(&w), "{what}: frame {t}");
        }
        // A buffer of the wrong length is refused.
        let short = PcmOut::F32(&mut one[1..]);
        assert!(c.convert(Run::new(list[0]), short, None).is_err());
    }
}

#[test]
fn an_error_of_the_block_function_ends_the_conversion() {
    let mut calls = 0;
    let e = dsd_to_f32(
        reader(1),
        &PcmOptions::new(PcmRate::Hz88200).with_threads(Threads::Single),
        &mut prodash::progress::Discard,
        &AtomicBool::new(false),
        |_| {
            calls += 1;
            Err(Error::Cancelled)
        },
    );
    assert!(matches!(e, Err(Error::Cancelled)));
    assert_eq!(calls, 1);
}

#[test]
fn other_encodings_are_refused() {
    let opts = PcmOptions::new(PcmRate::Hz88200);
    for format in [WavFormat::I16, WavFormat::I32] {
        match wav(1, &opts, format) {
            Err(Error::Unsupported(e)) => assert_eq!(e.kind(), UnsupportedKind::Encoding),
            r => panic!("{format:?}: {:?}", r.map(|_| ())),
        }
    }
}

#[test]
fn convert_file_to_writes_float_wav_and_refuses_float_flac() {
    use dsd2pcm::{convert_file_to, OutputBits, OutputFormat, OutputOptions};
    let d = tempfile::tempdir().unwrap();
    let (input, out) = (d.path().join("a.dsf"), d.path().join("a.wav"));
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), 1, 2_822_400, None).unwrap();
    let data = [channel(0, FRAME_BYTES_PER_CHANNEL)];
    w.write_bytes(&data).unwrap();
    w.finish(data[0].len() as u64 * 8).unwrap();
    std::fs::write(&input, w.into_inner().into_inner()).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz88200);
    let go = |o: OutputOptions| {
        let stop = AtomicBool::new(false);
        convert_file_to(
            &input,
            &out,
            &opts,
            &o,
            &mut prodash::progress::Discard,
            &stop,
        )
    };
    let float = OutputOptions::default().with_bits(OutputBits::F32);
    match go(float.with_format(OutputFormat::Flac)) {
        Err(Error::Unsupported(e)) => assert_eq!(e.kind(), UnsupportedKind::Encoding),
        r => panic!("{r:?}"),
    }
    assert!(!out.exists());
    go(float).unwrap();
    let b = std::fs::read(&out).unwrap();
    assert_eq!(b.len(), 68 + 1176 * 4);
    assert_eq!(b[34], 32, "bits per sample");
    assert_eq!(b[44], 3, "IEEE float");
    let riff = u32::from_le_bytes(b[4..8].try_into().unwrap());
    assert_eq!(riff as usize, b.len() - 8);
}
