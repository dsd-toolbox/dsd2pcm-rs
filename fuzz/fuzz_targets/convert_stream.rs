//! Converts arbitrary DSD64, DSD128 and DSD256 bit streams to PCM with
//! `dsd64_to_pcm_with` and checks that the bytes are the same at every SIMD level and with
//! one or three threads.
#![no_main]

use arbitrary::Arbitrary;
use dsd2pcm::convert::{dsd64_to_pcm_with, PcmOptions, Threads};
use dsd2pcm::decimator::{with_simd_level, SimdLevel};
use dsd2pcm::dsf::{DsfReader, DsfWriter};
use dsd2pcm::io::{DsdRead, DsdWrite};
use dsd2pcm::wav::{WavFormat, WavWriter};
use dsd2pcm::{Cutoff, Filter, PcmRate};
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;
use std::num::NonZeroUsize;
use std::sync::atomic::AtomicBool;

/// DSD64, DSD128 and DSD256.
const RATES: [u32; 3] = [2_822_400, 5_644_800, 11_289_600];

#[derive(Arbitrary, Debug)]
struct Case {
    dsd_rate: u8,
    rate: u8,
    cutoff: u8,
    filter: u8,
    channels: u8,
    /// In half-hundredths of a dB, as in `frames_convert`.
    gain: i16,
    /// Unused bits in the last byte, 0 to 7.
    trim: u8,
    data: Vec<u8>,
}

fn pick<T: Copy>(all: &[T], i: u8) -> T {
    all[usize::from(i) % all.len()]
}

/// The WAV file, or the error text, that one conversion gave.
fn convert(file: &[u8], opts: &PcmOptions, channels: u16) -> Result<Vec<u8>, String> {
    let r = DsfReader::new(Cursor::new(file.to_vec())).map_err(|e| e.to_string())?;
    let mut w = WavWriter::new(
        Cursor::new(Vec::new()),
        WavFormat::I24,
        channels,
        opts.rate.hz(),
    )
    .map_err(|e| e.to_string())?;
    let report = dsd64_to_pcm_with(
        Box::new(r) as Box<dyn DsdRead + Send>,
        &mut w,
        opts,
        &mut dsd2pcm::prodash::progress::Discard,
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    let mut out = w.into_inner().into_inner();
    // The clip counts, after the WAV bytes, so that they are compared too.
    out.extend(report.clipped.iter().flat_map(|c| c.to_le_bytes()));
    Ok(out)
}

fuzz_target!(|case: Case| {
    let ch = usize::from(case.channels % 3 + 1);
    let rate = RATES[usize::from(case.dsd_rate) % RATES.len()];
    let per = case.data.len() / ch;
    if per == 0 {
        return;
    }
    let chans: Vec<Vec<u8>> = (0..ch)
        .map(|c| case.data[c * per..(c + 1) * per].to_vec())
        .collect();
    let samples = (per as u64 * 8).saturating_sub(u64::from(case.trim % 8));
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), ch as u16, rate, None).unwrap();
    w.write_bytes(&chans).unwrap();
    w.finish(samples).unwrap();
    let file = w.into_inner().into_inner();

    let mut opts = PcmOptions::new(pick(
        &[
            PcmRate::Hz88200,
            PcmRate::Hz176400,
            PcmRate::Hz352800,
            PcmRate::Hz44100,
        ],
        case.rate,
    ));
    opts.cutoff = pick(&[Cutoff::Standard, Cutoff::Low, Cutoff::Wide], case.cutoff);
    opts.filter = pick(
        &[Filter::Precise, Filter::Fast, Filter::Pysacd],
        case.filter,
    );
    opts.gain_db = f64::from(case.gain) / 200.0;

    let mut first: Option<Result<Vec<u8>, String>> = None;
    for level in SimdLevel::available() {
        for threads in [
            Threads::Single,
            Threads::Count(NonZeroUsize::new(3).unwrap()),
        ] {
            opts.threads = threads;
            let got = with_simd_level(level, || convert(&file, &opts, ch as u16))
                .expect("an available level runs");
            match &first {
                None => first = Some(got),
                Some(f) => assert_eq!(
                    f, &got,
                    "level {level:?} with {threads:?} differs from the first run"
                ),
            }
        }
    }
});
