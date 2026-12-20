//! Writes random PCM frames, in random write sizes and with random settings, through
//! `FlacWriter` and decodes the result with `FlacReader`: the samples must come back
//! unchanged. Bad settings must be errors, never panics.
#![no_main]

use arbitrary::Arbitrary;
use dsd2pcm::flac::FlacReader;
use dsd2pcm::flac_write::{FlacBits, FlacOptions, FlacWriter};
use dsd2pcm::io::PcmRead;
use dsd2pcm_fuzz::read_sizes;
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

/// Most frames one input writes (the input is at most a few hundred KiB, so this is
/// seldom the limit).
const MAX_FRAMES: usize = 1 << 17;

#[derive(Arbitrary, Debug)]
struct Case {
    bits24: bool,
    /// 0 and 9 or more are refused; 1 to 8 are written (the reader takes 1 to 6).
    channels: u8,
    rate: u32,
    compression: u8,
    verify: bool,
    /// A tag, when `Some`: key and value as given (most are refused).
    tag: Option<(String, String)>,
    /// Frames per write call; 0 is an empty write.
    writes: Vec<u16>,
    /// Whether to write through `write_s24le` (24-bit only).
    bytes: bool,
    data: Vec<u8>,
}

fuzz_target!(|c: Case| {
    let bits = if c.bits24 {
        FlacBits::B24
    } else {
        FlacBits::B16
    };
    let has_tag = c.tag.is_some();
    // `FlacOptions` is non-exhaustive: start from the default and set the fields.
    let mut opts = FlacOptions::default();
    opts.compression = c.compression;
    opts.verify = c.verify;
    opts.tags = c.tag.into_iter().collect();

    let ch = usize::from(c.channels);
    let w = FlacWriter::with_options(
        Cursor::new(Vec::new()),
        bits,
        u16::from(c.channels),
        c.rate,
        &opts,
    );
    let valid = (1..=8).contains(&ch)
        && (1..=655_350).contains(&c.rate)
        && (c.rate <= 65_535 || c.rate % 10 == 0)
        && c.compression <= 8;
    let mut w = match w {
        Ok(w) => w,
        Err(_) => {
            // Only the tag can be the reason when the rest is valid.
            assert!(!valid || has_tag, "valid settings refused");
            return;
        }
    };
    assert!(valid);

    // Samples from the input: three bytes each, sign-extended; 16-bit ones keep the top 16.
    let frames = (c.data.len() / (3 * ch)).min(MAX_FRAMES);
    let raw = &c.data[..frames * 3 * ch];
    let samples: Vec<i32> = raw
        .chunks_exact(3)
        .map(|b| {
            let s = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
            if c.bits24 {
                s
            } else {
                s >> 8
            }
        })
        .collect();

    let mut at = 0usize;
    for n in c
        .writes
        .iter()
        .map(|&n| usize::from(n))
        .chain(std::iter::once(usize::MAX))
    {
        if at == frames {
            break;
        }
        let n = n.min(frames - at);
        if c.bytes && c.bits24 {
            w.write_s24le(&raw[at * 3 * ch..(at + n) * 3 * ch]).unwrap();
        } else {
            w.write_i32(&samples[at * ch..(at + n) * ch]).unwrap();
        }
        at += n;
    }
    assert_eq!(w.frames(), frames as u64);
    w.finish().unwrap();
    let out = w.into_inner().into_inner();
    assert_eq!(&out[..4], b"fLaC");

    // The reader takes 1 to 6 channels, and refuses an empty stream.
    if ch > 6 || frames == 0 {
        return;
    }
    let mut r = FlacReader::new(Cursor::new(out)).expect("the reader opens what the writer wrote");
    let info = r.info();
    assert_eq!(usize::from(info.channels), ch);
    assert_eq!(info.sample_rate, c.rate);
    assert_eq!(info.frames, frames as u64);
    let scale = (1i64 << (bits.bits() - 1)) as f64;
    let mut planes = vec![Vec::new(); ch];
    let mut back = Vec::with_capacity(samples.len());
    for max in read_sizes(&c.data) {
        match r
            .read_frames(max, &mut planes)
            .expect("the stream reads to the end")
        {
            0 => break,
            n => {
                for i in 0..n {
                    back.extend(planes.iter().map(|p| (p[i] * scale).round() as i32));
                }
                planes.iter_mut().for_each(Vec::clear);
            }
        }
    }
    assert!(back == samples, "samples differ after the round trip");
});
