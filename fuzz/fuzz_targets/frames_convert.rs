//! Runs `frames::Converter::convert` on arbitrary frame bytes, run shapes and
//! configurations, and checks that the output does not depend on the SIMD level or on how
//! the frames are held.
#![no_main]

use arbitrary::Arbitrary;
use dsd2pcm::decimator::{with_simd_level, SimdLevel};
use dsd2pcm::frames::{
    pack_s24le, ConvertStats, Converter, Frames, Gain, PcmConfig, PcmOut, Run,
    FRAME_BYTES_PER_CHANNEL,
};
use dsd2pcm::{Cutoff, Filter, PcmRate};
use libfuzzer_sys::fuzz_target;

#[derive(Arbitrary, Debug)]
struct Case {
    rate: u8,
    cutoff: u8,
    filter: u8,
    channels: u8,
    /// Gain in half-hundredths of a dB: reaches past the valid range on both sides.
    gain: i16,
    /// Frames in the run, 0 to 7 (a block is 6 frames, so 7 crosses a block edge).
    frames: u8,
    first_frame: u64,
    before: bool,
    after: bool,
    separate: bool,
    s24: bool,
    /// Which wrong shape to try next to the right one: 0 none.
    bad: u8,
    /// `None`: the data, repeated; otherwise every byte is this (DC: clips at high gain).
    constant: Option<u8>,
    data: Vec<u8>,
}

/// What a conversion returned, for comparing levels.
#[derive(Debug, PartialEq)]
struct Outcome {
    ok: bool,
    out: Vec<i32>,
    stats: ConvertStats,
    per_frame: Vec<u64>,
}

fn bytes(case: &Case, len: usize, variant: usize) -> Vec<u8> {
    match case.constant {
        Some(b) => vec![b; len],
        None if case.data.is_empty() => vec![0x69; len],
        None => (0..len)
            .map(|i| case.data[(i + variant * 977 + i / case.data.len()) % case.data.len()])
            .collect(),
    }
}

fn run_once(config: PcmConfig, case: &Case, separate: bool, s24: bool) -> Option<Outcome> {
    let ch = usize::from(config.channels);
    let frame = FRAME_BYTES_PER_CHANNEL * ch;
    let n = usize::from(case.frames % 8);
    let mut conv = Converter::new(config).ok()?;
    let all = bytes(case, n * frame, 0);
    let before = case.before.then(|| bytes(case, frame, 1));
    let after = case.after.then(|| bytes(case, frame, 2));
    let refs: Vec<&[u8]> = all.chunks_exact(frame).collect();
    let frames = if separate {
        Frames::Separate(&refs)
    } else {
        Frames::Contiguous(&all)
    };
    let run = Run::new(frames)
        .with_before(before.as_deref())
        .with_after(after.as_deref())
        .at_frame(case.first_frame);
    let samples = n * conv.samples_per_frame() * ch;
    let mut per_frame = vec![u64::MAX; n];
    let (result, out) = if s24 {
        let mut o = vec![0xA5u8; 3 * samples];
        let r = conv.convert(run, PcmOut::S24le(&mut o), Some(&mut per_frame));
        // The same samples as `I32` would give, as the sign-extended values.
        let v = o
            .chunks_exact(3)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], 0]) << 8 >> 8)
            .collect();
        (r, v)
    } else {
        let mut o = vec![i32::MIN; samples];
        let r = conv.convert(run, PcmOut::I32(&mut o), Some(&mut per_frame));
        (r, o)
    };
    let (ok, stats) = match result {
        Ok(s) => (true, s),
        Err(_) => (false, ConvertStats::default()),
    };
    if ok {
        assert_eq!(
            per_frame.iter().sum::<u64>(),
            stats.clipped_total(),
            "per-frame clip counts do not add up"
        );
    }
    Some(Outcome {
        ok,
        out,
        stats,
        per_frame,
    })
}

fn pick<T: Copy>(all: &[T], i: u8) -> T {
    all[usize::from(i) % all.len()]
}

fuzz_target!(|case: Case| {
    let rate = pick(
        &[
            PcmRate::Hz88200,
            PcmRate::Hz176400,
            PcmRate::Hz352800,
            PcmRate::Hz44100,
        ],
        case.rate,
    );
    let cutoff = pick(&[Cutoff::Standard, Cutoff::Low, Cutoff::Wide], case.cutoff);
    let filter = pick(
        &[Filter::Precise, Filter::Fast, Filter::Pysacd],
        case.filter,
    );
    let channels = case.channels % 8;
    let mut config = PcmConfig::new(rate, cutoff, channels).with_filter(filter);
    if let Ok(g) = Gain::from_db(f64::from(case.gain) / 200.0) {
        config = config.with_gain(g);
    }
    let ch = usize::from(channels);

    // The same bytes at every level, in either layout and sample format.
    let levels = SimdLevel::available();
    let mut first: Option<Outcome> = None;
    for &level in &levels {
        let got = with_simd_level(level, || run_once(config, &case, case.separate, case.s24))
            .expect("an available level runs");
        match (&first, got) {
            (_, None) => {
                // A configuration the converter refuses is refused at every level.
                assert!(first.is_none(), "level {level:?} refuses what another took");
            }
            (None, Some(o)) => first = Some(o),
            (Some(f), Some(o)) => assert_eq!(f, &o, "level {level:?} differs from the first"),
        }
    }
    let Some(first) = first else { return };
    // Frames held separately or back to back convert alike, as do both sample formats.
    let other = run_once(config, &case, !case.separate, case.s24).unwrap();
    assert_eq!(first, other, "separate and contiguous frames differ");
    let fmt = run_once(config, &case, case.separate, !case.s24).unwrap();
    assert_eq!(first.ok, fmt.ok);
    if first.ok {
        assert_eq!(first.out, fmt.out, "I32 and S24le output differ");
    }
    assert_eq!(first.stats, fmt.stats);

    // Bad shapes are errors and write nothing.
    let n = usize::from(case.frames % 8);
    if case.bad != 0 && n > 0 {
        let frame = FRAME_BYTES_PER_CHANNEL * ch;
        let all = bytes(&case, n * frame + 1, 0);
        let good = &all[..n * frame];
        let mut conv = Converter::new(config).unwrap();
        let samples = n * conv.samples_per_frame() * ch;
        let mut out = vec![7i32; samples];
        let mut fc = vec![9u64; n];
        let r = match case.bad % 4 {
            // Not a whole number of frames.
            0 => conv.convert(Run::new(&all[..]), PcmOut::I32(&mut out), None),
            // A neighbour of the wrong length.
            1 => conv.convert(
                Run::new(good).with_before(Some(&all[..frame - 1])),
                PcmOut::I32(&mut out),
                None,
            ),
            // An output of the wrong length.
            2 => conv.convert(Run::new(good), PcmOut::I32(&mut out[..samples - 1]), None),
            // Clip counts of the wrong length.
            _ => conv.convert(Run::new(good), PcmOut::I32(&mut out), Some(&mut fc[1..])),
        };
        assert!(r.is_err(), "a bad shape ({}) was accepted", case.bad % 4);
        assert!(out.iter().all(|&s| s == 7), "an error wrote output");
    }
    // `pack_s24le` packs the samples the converter's `S24le` output holds.
    if first.ok {
        let mut packed = vec![0u8; first.out.len() * 3];
        pack_s24le(&first.out, &mut packed);
        for (b, s) in packed.chunks_exact(3).zip(&first.out) {
            assert_eq!(i32::from_le_bytes([b[0], b[1], b[2], 0]) << 8 >> 8, *s);
        }
    }
});
