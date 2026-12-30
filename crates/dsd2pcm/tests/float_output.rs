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

/// A quiet 1-bit modulator, 8th order in error-feedback form, as `tools/quality/modulator.py`
/// designs it (`design(fs, 1.45, 8)`: `c` is the numerator minus the denominator of the noise
/// transfer function, `d` its denominator), fed with a sine of amplitude `amp`.
fn quiet_modulator(mult: usize, amp: f64, bytes: usize) -> Vec<u8> {
    let (c, d) = match mult {
        1 => (
            [
                -0.740358667362325,
                4.9121518575956,
                -13.990173554506107,
                22.170439814665848,
                -21.111769989106847,
                12.079557178855051,
                -3.8451017607083404,
                0.5252549827170454,
            ],
            [
                -7.255941362384132,
                23.065652552000742,
                -41.95434381463624,
                47.755586163919155,
                -34.832747380035485,
                15.898247230741287,
                -4.151198269038117,
                0.4747450172829549,
            ],
        ),
        2 => (
            [
                -0.7417509259477422,
                4.920131333340702,
                -14.008463990256246,
                22.191003065848065,
                -21.121967669318757,
                12.07922148028427,
                -3.842769125733372,
                0.5245956958821306,
            ],
            [
                -7.257323999792347,
                23.074318485587973,
                -41.97766095377382,
                47.79049703583489,
                -34.8641572747113,
                15.915228338644399,
                -4.156305800006715,
                0.47540430411786916,
            ],
        ),
        _ => (
            [
                -0.7420990832970364,
                4.922127216678238,
                -14.013039458373363,
                22.196146880694002,
                -21.124517561124733,
                12.079136279917796,
                -3.8421851501864683,
                0.5244307402741468,
            ],
            [
                -7.257669643031701,
                23.076485157825374,
                -41.983491502682064,
                47.799227745067114,
                -34.872013399930694,
                15.919476094585809,
                -4.157583576142266,
                0.475569259725853,
            ],
        ),
    };
    let step = 2.0 * std::f64::consts::PI * TONE_HZ / (2_822_400 * mult) as f64;
    let (mut e, mut r) = ([0.0f64; 8], [0.0f64; 8]);
    let mut n = 0u32;
    (0..bytes)
        .map(|_| {
            (0..8).fold(0u8, |byte, _| {
                let acc: f64 = (0..8).map(|k| c[k] * e[k] - d[k] * r[k]).sum();
                let u = amp * (step * f64::from(n)).sin() + acc;
                n += 1;
                assert!(u.abs() < 50.0, "the modulator is unstable");
                let v = if u >= 0.0 { 1.0 } else { -1.0 };
                e.rotate_right(1);
                e[0] = v - u;
                r.rotate_right(1);
                r[0] = acc;
                byte << 1 | u8::from(v > 0.0)
            })
        })
        .collect()
}

const TONE_HZ: f64 = 1050.0;

/// The modulator's output at 88.2 kHz (`precise`, 40 kHz) in 24-bit steps, as 24-bit integers
/// and as floats, without the frames at the edges.
fn quiet(mult: usize, amp_steps: f64) -> (Vec<f64>, Vec<f64>) {
    const N: usize = 18;
    let bits = quiet_modulator(
        mult,
        amp_steps / 8_388_608.0,
        N * FRAME_BYTES_PER_CHANNEL * mult,
    );
    let rate = 2_822_400 * mult as u32;
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), 1, rate, None).unwrap();
    let len = bits.len() as u64 * 8;
    w.write_bytes(&[bits]).unwrap();
    w.finish(len).unwrap();
    let file = w.into_inner().into_inner();
    let run = |format| {
        let r = Box::new(DsfReader::new(Cursor::new(file.clone())).unwrap());
        let mut w = WavWriter::new(Cursor::new(Vec::new()), format, 1, 88_200).unwrap();
        let at = w.data_offset() as usize;
        let opts = PcmOptions::new(PcmRate::Hz88200);
        let none = &mut prodash::progress::Discard;
        dsd_to_pcm_with(r, &mut w, &opts, none, &AtomicBool::new(false)).unwrap();
        w.finish().unwrap();
        let file = w.into_inner().into_inner();
        file[at..at + N * 1176 * format.bytes()].to_vec()
    };
    let inner = 1176..(N - 1) * 1176;
    let int = i24s(&run(WavFormat::I24));
    let float = f64s(&run(WavFormat::F64));
    (
        int[inner.clone()].iter().map(|&v| f64::from(v)).collect(),
        float[inner].iter().map(|v| v * 8_388_608.0).collect(),
    )
}

/// The amplitude of the tone in `x` (whole periods: 16 frames of 1/75 s hold 224 of them).
fn tone(x: &[f64]) -> f64 {
    let w = 2.0 * std::f64::consts::PI * TONE_HZ / 88_200.0;
    let (s, c) = x.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, v)| {
        let p = w * i as f64;
        (s + v * p.sin(), c + v * p.cos())
    });
    2.0 * f64::hypot(s, c) / x.len() as f64
}

/// What 24 bits, rounded without dither, do to a very quiet recording, by DSD rate. The
/// modulator's noise in the output is far above a 24-bit step at DSD64 and above one at DSD128:
/// it dithers the rounding, and a tone of 0.4 steps survives it. At DSD256 the noise is far
/// below half a step: modulated silence becomes exact zeros and the tone is gone. The float
/// output keeps both. (docs/pcm-quality.md, "24 bits against 32-bit float".)
#[test]
fn quiet_dsd256_vanishes_in_24_bits_and_not_in_float() {
    let peak = |x: &[f64]| x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    for mult in [1, 2, 4] {
        let (int, float) = quiet(mult, 0.0);
        let (int_tone, float_tone) = quiet(mult, 0.4);
        let (t24, t64) = (tone(&int_tone), tone(&float_tone));
        println!(
            "DSD{}: silence peaks at {} (24 bits) and {:.4} (float) steps; a tone of 0.4 steps \
             measures {t24:.3} and {t64:.3}",
            64 * mult,
            peak(&int),
            peak(&float)
        );
        assert!((t64 - 0.4).abs() < 0.04, "{t64}");
        if mult == 4 {
            // Not silent, and below the half step at which 24 bits round to 1.
            assert!(peak(&float) > 0.0 && peak(&float) < 0.5);
            assert!(int.iter().chain(&int_tone).all(|&v| v == 0.0));
        } else {
            assert!(peak(&float) > 1.0 && peak(&int) >= 1.0);
            assert!((t24 - 0.4).abs() < 0.1, "{t24}");
        }
    }
}
