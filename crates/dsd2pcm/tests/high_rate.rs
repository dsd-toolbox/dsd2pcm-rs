//! DSD128 and DSD256 input (the precise filter, every cutoff).
//!
//! The decimator's plans for these rates are checked against their definition in integers
//! in `decimator` (`dsd128_plans_match_reference` and its DSD256 twin); this file checks what that cannot:
//! the level (a tone comes out at the amplitude it went in at, the same as for DSD64, which
//! catches a wrong tap scale), the same bytes with any thread count and at every SIMD level,
//! and golden hashes of whole conversions (so a later change that moves a byte is noticed).
//! Exact silence for idle input and the refusals are in `containers.rs`.

use dsd2pcm::convert::dsd_to_pcm_with;
use dsd2pcm::decimator::{with_simd_level, SimdLevel};
use dsd2pcm::dsf::{DsfReader, DsfWriter};
use dsd2pcm::io::DsdWrite;
use dsd2pcm::wav::{header_len, WavFormat, WavWriter};
use dsd2pcm::{Cutoff, PcmOptions, PcmRate, Threads};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::sync::atomic::AtomicBool;

/// A DSF file of `channels` channels at `2822400 * mult` Hz from per-channel bit streams
/// (one byte per eight samples, the first sample in bit 7).
fn dsf(mult: u32, data: &[Vec<u8>]) -> Vec<u8> {
    let mut w = DsfWriter::new(
        Cursor::new(Vec::new()),
        data.len() as u16,
        2_822_400 * mult,
        None,
    )
    .unwrap();
    w.write_bytes(data).unwrap();
    w.finish(data[0].len() as u64 * 8).unwrap();
    w.into_inner().into_inner()
}

/// The WAV file of a conversion of `file` (24-bit, `channels` channels).
fn convert(file: &[u8], channels: u16, opts: &PcmOptions) -> Vec<u8> {
    let r = DsfReader::new(Cursor::new(file.to_vec())).unwrap();
    let mut w = WavWriter::new(
        Cursor::new(Vec::new()),
        WavFormat::I24,
        channels,
        opts.rate.hz(),
    )
    .unwrap();
    dsd_to_pcm_with(
        Box::new(r),
        &mut w,
        opts,
        &mut prodash::progress::Discard,
        &AtomicBool::new(false),
    )
    .unwrap();
    w.finish().unwrap();
    w.into_inner().into_inner()
}

/// A second-order delta-sigma modulation of a sine of `freq` Hz and amplitude `amp` (1.0 =
/// 100 % modulation) at `fs` Hz, `cycles` whole periods long.
fn tone(fs: u32, freq: u32, amp: f64, cycles: u32) -> Vec<u8> {
    let n = (u64::from(fs) / u64::from(freq) * u64::from(cycles)) as usize;
    let (mut i1, mut i2, mut y) = (0.0f64, 0.0f64, 1.0f64);
    let mut out = vec![0u8; n.div_ceil(8)];
    for k in 0..n {
        let x =
            amp * (2.0 * std::f64::consts::PI * f64::from(freq) * k as f64 / f64::from(fs)).sin();
        i1 += x - y;
        i2 += i1 - y;
        y = if i2 >= 0.0 { 1.0 } else { -1.0 };
        if y > 0.0 {
            out[k / 8] |= 0x80 >> (k % 8);
        }
    }
    out
}

/// The 24-bit samples of the first channel of a stereo WAV made by `convert`.
fn first_channel(wav: &[u8], channels: usize) -> Vec<f64> {
    let data = &wav[header_len(WavFormat::I24, channels as u16) as usize..];
    data.chunks_exact(3 * channels)
        .map(|f| {
            let v = i32::from(f[0]) | i32::from(f[1]) << 8 | i32::from(f[2] as i8) << 16;
            f64::from(v)
        })
        .collect()
}

/// The amplitude of the `freq` Hz component of `x` (sampled at `fs`) over `a .. b` samples,
/// which must be whole periods.
fn amplitude(x: &[f64], fs: f64, freq: f64, a: usize, b: usize) -> f64 {
    let (mut s, mut c) = (0.0, 0.0);
    for (k, v) in x[a..b].iter().enumerate() {
        let ph = 2.0 * std::f64::consts::PI * freq * (a + k) as f64 / fs;
        s += v * ph.sin();
        c += v * ph.cos();
    }
    2.0 * (s * s + c * c).sqrt() / (b - a) as f64
}

/// A 1260 Hz tone at 0.4 of full modulation comes out at 0.4 * 2^23 (24-bit samples) within
/// 0.3 % for DSD64, DSD128 and DSD256, at every output rate and both cutoffs: the filters'
/// DC gain is 1 and the scales between the stages are right.
#[test]
fn a_tone_keeps_its_level() {
    let (freq, amp) = (1260u32, 0.4);
    for rate in [
        PcmRate::Hz44100,
        PcmRate::Hz88200,
        PcmRate::Hz176400,
        PcmRate::Hz352800,
    ] {
        for cutoff in [Cutoff::Standard, Cutoff::Low, Cutoff::Wide] {
            if cutoff == Cutoff::Wide && rate == PcmRate::Hz88200 {
                continue; // the wide filter needs 176.4 or 352.8 kHz
            }
            if cutoff != Cutoff::Standard && rate == PcmRate::Hz44100 {
                continue; // one response
            }
            for mult in [1u32, 2, 4] {
                let bits = tone(2_822_400 * mult, freq, amp, 60);
                let file = dsf(mult, &[bits.clone(), bits]);
                let mut opts = PcmOptions::new(rate);
                opts.cutoff = cutoff;
                let wav = convert(&file, 2, &opts);
                let x = first_channel(&wav, 2);
                let fs = f64::from(rate.hz());
                let period = (fs / f64::from(freq)) as usize;
                // Cycles 10 to 50: clear of the start and the end.
                let got = amplitude(&x, fs, f64::from(freq), 10 * period, 50 * period);
                let want = amp * 8_388_608.0;
                assert!(
                    (got / want - 1.0).abs() < 0.003,
                    "x{mult} {rate:?} {cutoff:?}: amplitude {got:.0}, want {want:.0}"
                );
            }
        }
    }
}

/// A pseudo-random stream with stretches of full scale and of idle, `bytes` per channel.
fn noise(channels: usize, bytes: usize, seed: u64) -> Vec<Vec<u8>> {
    let mut s = seed;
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

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The same bytes on one thread and on all cores and at every SIMD level, and the golden
/// hash of the whole output for each rate and cutoff (stereo and 6 channels of
/// pseudo-random input with stretches of full scale and idle).
#[test]
fn whole_conversions_are_the_same_everywhere_and_match_the_golden_hashes() {
    let mut got = Vec::new();
    for mult in [2u32, 4] {
        for channels in [2usize, 6] {
            let file = dsf(
                mult,
                &noise(channels, 6000, 0x9E37_79B9_7F4A_7C15 ^ u64::from(mult)),
            );
            for rate in [PcmRate::Hz88200, PcmRate::Hz176400, PcmRate::Hz352800] {
                for cutoff in [Cutoff::Standard, Cutoff::Low, Cutoff::Wide] {
                    if cutoff == Cutoff::Wide && rate == PcmRate::Hz88200 {
                        continue; // the wide filter needs 176.4 or 352.8 kHz
                    }
                    let mut hashes = Vec::new();
                    for level in SimdLevel::available() {
                        for threads in [Threads::Single, Threads::All] {
                            let mut opts = PcmOptions::new(rate);
                            opts.cutoff = cutoff;
                            opts.threads = threads;
                            let wav =
                                with_simd_level(level, || convert(&file, channels as u16, &opts))
                                    .unwrap();
                            hashes.push((level, threads, sha(&wav)));
                        }
                    }
                    for h in &hashes {
                        assert_eq!(
                            h.2, hashes[0].2,
                            "x{mult} {channels}ch {rate:?} {cutoff:?}: {:?}/{:?} differs from {:?}/{:?}",
                            h.0, h.1, hashes[0].0, hashes[0].1
                        );
                    }
                    got.push(format!(
                        "x{mult} {channels}ch {} {cutoff:?}: {}",
                        rate.hz(),
                        hashes[0].2
                    ));
                }
            }
        }
    }
    if std::env::var_os("HIGH_RATE_PRINT").is_some() {
        println!("{}", got.join("\n"));
    }
    let want = GOLDEN.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(got, want, "golden hashes of DSD128 and DSD256 conversions");
}

/// Golden hashes of the conversions above, computed on this tree (`HIGH_RATE_PRINT=1 cargo test
/// -p dsd2pcm --test high_rate whole -- --nocapture` prints them); the same at every SIMD level and
/// thread count. DSD64's are in `golden_files.rs` and must not move.
const GOLDEN: [&str; 32] = [
    "x2 2ch 88200 Standard: 7e8bf2d68580ed1978d29e090f6fde0fca30de0b684e88a31082188249989971",
    "x2 2ch 88200 Low: a6b43db788b0f097740c2e36dd442cdc7f9b3f46b6b3e98c3c2c24769a4e2bd7",
    "x2 2ch 176400 Standard: 35e7b06853b347f43b50edafc02e48091fc24b972a3cae47d92e5f463c345b87",
    "x2 2ch 176400 Low: 96aaec5c819f5fa05bf4a0c53fa1848b25fef6d1ac67dffc5198f4aa59a84873",
    "x2 2ch 176400 Wide: 8396154b968b5adf1cd5bee26c9f3608b0a963ec6733f78535b6e4cfbf4641f2",
    "x2 2ch 352800 Standard: a8af63e27a9bf6929ff69e44e45e3247b2be9d8b657aa165e1bcf55e30df9133",
    "x2 2ch 352800 Low: c63d6c9ebccbd7cee031df66eac21254769fda5fbc0e2306a0dad6732c2c35f6",
    "x2 2ch 352800 Wide: e906a7470475851993419e176f1ecc388f4f8338370065281907f0a0d3fc3b41",
    "x2 6ch 88200 Standard: 3729fdda6d672b8e952bee0d127ceea0fbebe9a0f7a1887ace121ce2bb8d4a49",
    "x2 6ch 88200 Low: 1f39ea0e742679a697fbee6531dec2e2a9f9eb75bae0f46af56eb5fde08042a4",
    "x2 6ch 176400 Standard: 08bcb399b5e5824f286e5be8312c2e1082b39a2945df8b7ae1d4e81bfd0629c9",
    "x2 6ch 176400 Low: 4e946e672a9c148465a83fb859f92096bbe1e142d7b495b56207cb352ba21b34",
    "x2 6ch 176400 Wide: 6f386d107cab4e3fa24130657f4a003d5ea732373239682e5dadf5ce029c8138",
    "x2 6ch 352800 Standard: eebfc6c9e3b1e99abc14400b9119711ff1d6a706393edbfbbc4f86c7c2543ae5",
    "x2 6ch 352800 Low: 7d29ba47874937a7c29d815b488fbabf9c48037e0242d07c37ee7052c792aa62",
    "x2 6ch 352800 Wide: 5e45979e279e6733a71a83c8e9aa3572bacbad5b177bbdaf61ae41cc2d9685db",
    "x4 2ch 88200 Standard: 2f9529c20adac881070829deb07d37e2369a5f087c8ea8146c8b7338d31ef437",
    "x4 2ch 88200 Low: e42f01d0d816711edb0cdbfab8bed36263d2e40dfe92878b4d78c25383f55553",
    "x4 2ch 176400 Standard: 9a4bd6ee331883d8464166ef739e5ed01bdeaedd680952359fe682b330a9d506",
    "x4 2ch 176400 Low: 472591a3b942e00e2ba3787faa11947ac7e2c1c6be9c18122c622f1f418a4d5d",
    "x4 2ch 176400 Wide: d17154da6e615e3584ddf6426e9e10ff5ecfa12afa2ff5943fc967cad9123bce",
    "x4 2ch 352800 Standard: 02475b2740b06ffe1b5a71b533c16cc7b1bc2308ed590db5d4a7bfd14c218963",
    "x4 2ch 352800 Low: 277709b9e6c98a373fd8fd478340f36414ec7910461174ff2fd61c42804a5cef",
    "x4 2ch 352800 Wide: c21ecbaf89465dee3f21cecf984988924079098de80ead0f47b06251d61af0e2",
    "x4 6ch 88200 Standard: a811f7c39e226471e8615851ebaaf0e734ffb6b4406bf03a53bd2a26417c7bf3",
    "x4 6ch 88200 Low: 7f7ddb133ccf236e209da85d294527afe4bef356eca99ef2e4f461df1718af3f",
    "x4 6ch 176400 Standard: 981780fd33a91ffa4c0e2b959b8e6972b81760fdb354758751ddce41d32fd6c1",
    "x4 6ch 176400 Low: 160e9fcf36a0f271c1b0c4c35d9bedb93eac7ceb84605ac390232b4c03ba9ff6",
    "x4 6ch 176400 Wide: dc66c6df638f9ade8eb1f54093f4425875df6a5c5b13ebc7ecdeef444454f227",
    "x4 6ch 352800 Standard: ed28c250a4882b242efdeedbdf0b9563bffac244652aa15f85db06babdb24097",
    "x4 6ch 352800 Low: b82101d75d4a71db0f490db28ff87ca667f137ac194d7bf68c5eba317faabf76",
    "x4 6ch 352800 Wide: 2ae05a41e3be8e163b0cafcc728a0237d5551ae5674df17a7f387cce219208c3",
];
