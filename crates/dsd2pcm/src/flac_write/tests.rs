//! Tests of the FLAC writer: round trip through `FlacReader` (claxon), the stream header,
//! determinism, argument errors, the file path, and the reference `flac` tool when present.

use super::*;
use crate::error::ArgumentKind;
use crate::flac::FlacReader;
use crate::io::PcmRead;
use std::io::Cursor;

/// Deterministic samples that exercise the full range of `bits`.
fn samples(bits: u32, channels: usize, frames: usize) -> Vec<i32> {
    let half = 1i64 << (bits - 1);
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut v = Vec::with_capacity(frames * channels);
    for i in 0..frames {
        for c in 0..channels {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let s = match i {
                0 => -half,
                1 => half - 1,
                // A tone plus noise, so the predictors have something to do.
                _ => {
                    let t = ((i as f64) * 0.01 * (c as f64 + 1.0)).sin() * (half as f64) * 0.5;
                    t as i64 + ((x >> 40) as i64 % 64)
                }
            };
            v.push(s.clamp(-half, half - 1) as i32);
        }
    }
    v
}

fn encode(bits: FlacBits, ch: u16, rate: u32, s: &[i32], o: &FlacOptions) -> Vec<u8> {
    let mut w = FlacWriter::with_options(Cursor::new(Vec::new()), bits, ch, rate, o).unwrap();
    // In uneven pieces, to cross the chunk boundary.
    let step = 4099 * usize::from(ch);
    for p in s.chunks(step) {
        w.write_i32(p).unwrap();
    }
    w.finish().unwrap();
    w.into_inner().into_inner()
}

fn decode(bytes: &[u8]) -> (Vec<i32>, FlacReader<Cursor<Vec<u8>>>) {
    let mut r = FlacReader::new(Cursor::new(bytes.to_vec())).unwrap();
    let info = r.info();
    let ch = usize::from(info.channels);
    let bits = r.bits_per_sample();
    let scale = (1i64 << (bits - 1)) as f64;
    let mut out: Vec<Vec<f64>> = vec![Vec::new(); ch];
    while r.read_frames(8192, &mut out).unwrap() > 0 {}
    let frames = out[0].len();
    let mut v = Vec::with_capacity(frames * ch);
    for i in 0..frames {
        for c in out.iter() {
            v.push((c[i] * scale).round() as i32);
        }
    }
    (v, r)
}

#[test]
fn round_trip_every_depth_and_channel_count() {
    for (bits, b) in [(16, FlacBits::B16), (24, FlacBits::B24)] {
        for ch in 1..=6u16 {
            let s = samples(bits, usize::from(ch), 20_000);
            let f = encode(b, ch, 88_200, &s, &FlacOptions::default());
            assert_eq!(&f[..4], b"fLaC");
            let (back, r) = decode(&f);
            assert_eq!(back, s, "{bits} bit, {ch} channels");
            assert_eq!(r.info().channels, ch);
            assert_eq!(r.info().sample_rate, 88_200);
            assert_eq!(r.info().frames, 20_000);
        }
    }
}

#[test]
fn streaminfo_has_total_and_md5() {
    let s = samples(24, 2, 12_345);
    let f = encode(FlacBits::B24, 2, 176_400, &s, &FlacOptions::default());
    // "fLaC", block header (4), then STREAMINFO: rate/channels/depth/total at 18..26, MD5 at 26..42.
    assert_eq!(f[4] & 0x7F, 0, "first block is STREAMINFO");
    let total = (u64::from(f[21] & 0x0F) << 32)
        | u64::from(u32::from_be_bytes([f[22], f[23], f[24], f[25]]));
    assert_eq!(total, 12_345);
    assert!(f[26..42].iter().any(|&b| b != 0), "MD5 is set");
}

#[test]
fn eight_channels_are_written() {
    // The reader takes 1 to 6 channels; the stream header and the reference tool (below)
    // check eight.
    let s = samples(24, 8, 5_000);
    let o = FlacOptions {
        mask: Some(0x63F),
        ..FlacOptions::default()
    };
    let f = encode(FlacBits::B24, 8, 48_000, &s, &o);
    assert_eq!((f[20] >> 1) & 7, 7, "STREAMINFO: 8 channels");
}

#[test]
fn channel_mask_round_trips_and_is_left_out_for_stereo() {
    let s = samples(24, 6, 2_000);
    let f = encode(FlacBits::B24, 6, 44_100, &s, &FlacOptions::default());
    assert_eq!(
        decode(&f).1.channel_mask(),
        Some(crate::wav::channel_mask(6))
    );
    let o = FlacOptions {
        mask: Some(0x3F),
        ..FlacOptions::default()
    };
    let g = encode(FlacBits::B24, 6, 44_100, &s, &o);
    assert_eq!(decode(&g).1.channel_mask(), Some(0x3F));
    let st = samples(24, 2, 2_000);
    let h = encode(FlacBits::B24, 2, 44_100, &st, &FlacOptions::default());
    assert_eq!(decode(&h).1.channel_mask(), None);
    assert!(!h.windows(8).any(|w| w == b"WAVEFORM"));
}

#[test]
fn bytes_are_deterministic() {
    let s = samples(24, 2, 30_000);
    let o = FlacOptions {
        tags: vec![("TITLE".into(), "Gr\u{fc}n".into())],
        ..FlacOptions::default()
    };
    let a = encode(FlacBits::B24, 2, 88_200, &s, &o);
    let b = encode(FlacBits::B24, 2, 88_200, &s, &o);
    assert_eq!(a, b);
    // The encoder's own vendor string; no padding block follows the comments.
    assert!(a.windows(16).any(|w| w == b"rusty_flac 0.7.1"));
    assert!(a.windows(5).any(|w| w == b"TITLE"));
    // Verify mode changes nothing in the output.
    let v = FlacOptions {
        verify: true,
        ..o.clone()
    };
    assert_eq!(encode(FlacBits::B24, 2, 88_200, &s, &v), a);
    // Compression levels all decode to the same samples.
    for level in [0u8, 8] {
        let o = FlacOptions {
            compression: level,
            ..FlacOptions::default()
        };
        assert_eq!(decode(&encode(FlacBits::B24, 2, 88_200, &s, &o)).0, s);
    }
}

#[test]
fn s24le_equals_i32() {
    let s = samples(24, 3, 9_000);
    let mut bytes = Vec::new();
    for v in &s {
        bytes.extend_from_slice(&v.to_le_bytes()[..3]);
    }
    let mut w = FlacWriter::new(Cursor::new(Vec::new()), FlacBits::B24, 3, 44_100).unwrap();
    w.write_s24le(&bytes).unwrap();
    w.finish().unwrap();
    assert_eq!(w.frames(), 9_000);
    let a = w.into_inner().into_inner();
    assert_eq!(
        a,
        encode(FlacBits::B24, 3, 44_100, &s, &FlacOptions::default())
    );
}

#[test]
fn bad_arguments_are_errors_and_write_nothing() {
    let new = |bits, ch, rate| FlacWriter::new(Cursor::new(Vec::new()), bits, ch, rate);
    let kind = |e: Error| match e {
        Error::InvalidArgument(a) => a.kind(),
        e => panic!("{e}"),
    };
    assert_eq!(
        kind(new(FlacBits::B24, 0, 44_100).unwrap_err()),
        ArgumentKind::Channels
    );
    assert_eq!(
        kind(new(FlacBits::B24, 9, 44_100).unwrap_err()),
        ArgumentKind::Channels
    );
    assert_eq!(
        kind(new(FlacBits::B24, 2, 0).unwrap_err()),
        ArgumentKind::Rate
    );
    assert_eq!(
        kind(new(FlacBits::B24, 2, 700_000).unwrap_err()),
        ArgumentKind::Rate
    );
    // Above 65535 Hz the subset takes multiples of 10 only; the writer refuses the rest.
    assert_eq!(
        kind(new(FlacBits::B24, 2, 65_537).unwrap_err()),
        ArgumentKind::Rate
    );
    assert!(new(FlacBits::B24, 2, 65_535).is_ok());
    assert!(new(FlacBits::B24, 2, 65_540).is_ok());
    assert!(new(FlacBits::B24, 2, 655_350).is_ok());
    let mask = FlacOptions {
        mask: Some(0x7),
        ..FlacOptions::default()
    };
    let e = FlacWriter::with_options(Cursor::new(Vec::new()), FlacBits::B24, 2, 44_100, &mask);
    assert_eq!(kind(e.unwrap_err()), ArgumentKind::Channels);
    let level = FlacOptions {
        compression: 9,
        ..FlacOptions::default()
    };
    assert!(
        FlacWriter::with_options(Cursor::new(Vec::new()), FlacBits::B24, 2, 44_100, &level)
            .is_err()
    );
    for (k, v) in [
        ("", "x"),
        ("A=B", "x"),
        ("K\u{e9}y", "x"),
        ("K", "a\0b"),
        ("waveformatextensible_channel_mask", "1"),
    ] {
        let o = FlacOptions {
            tags: vec![(k.into(), v.into())],
            ..FlacOptions::default()
        };
        let e = FlacWriter::with_options(Cursor::new(Vec::new()), FlacBits::B24, 2, 44_100, &o);
        assert_eq!(kind(e.unwrap_err()), ArgumentKind::Tag, "{k:?}");
    }
    let mut w = new(FlacBits::B16, 2, 44_100).unwrap();
    assert!(w.write_i32(&[0, 0, 0]).is_err(), "not whole frames");
    assert!(
        w.write_i32(&[40_000, 0]).is_err(),
        "out of range for 16 bits"
    );
    assert!(w.write_i32(&[-32_769, 0]).is_err());
    assert!(w.write_s24le(&[0; 6]).is_err(), "16-bit writer");
    assert_eq!(w.frames(), 0);
    w.write_i32(&[-32_768, 32_767]).unwrap();
    w.finish().unwrap();
    w.finish().unwrap();
    assert!(w.write_i32(&[0, 0]).is_err(), "after finish");
    let mut w = new(FlacBits::B24, 2, 44_100).unwrap();
    assert!(w.write_s24le(&[0; 5]).is_err());
    assert!(w.write_i32(&[8_388_608, 0]).is_err());
}

/// A sink that fails after `left` bytes, or at the first seek back when `no_seek_back` is set.
struct Flaky {
    inner: Cursor<Vec<u8>>,
    left: usize,
    no_seek_back: bool,
}

impl Write for Flaky {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.left < b.len() {
            return Err(std::io::Error::other("disk full"));
        }
        self.left -= b.len();
        self.inner.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl Seek for Flaky {
    fn seek(&mut self, p: std::io::SeekFrom) -> std::io::Result<u64> {
        if self.no_seek_back && matches!(p, std::io::SeekFrom::Start(_)) {
            return Err(std::io::Error::other("cannot seek"));
        }
        self.inner.seek(p)
    }
}

/// The error comes back as `Io`, with no panic.
#[test]
fn a_failing_sink_is_an_io_error() {
    let sink = Flaky {
        inner: Cursor::new(Vec::new()),
        left: 6_000,
        no_seek_back: false,
    };
    let s = samples(24, 2, 50_000);
    let mut w = FlacWriter::new(sink, FlacBits::B24, 2, 44_100).unwrap();
    let r = w.write_i32(&s).and_then(|()| w.finish());
    assert!(matches!(r, Err(Error::Io(_))), "{r:?}");
    // Dropping a failed writer frees everything.
    drop(w);
    // And one that fails while the header is written.
    let sink = Flaky {
        inner: Cursor::new(Vec::new()),
        left: 10,
        no_seek_back: false,
    };
    assert!(matches!(
        FlacWriter::new(sink, FlacBits::B24, 2, 44_100),
        Err(Error::Io(_))
    ));
}

#[test]
fn dropped_unfinished_writer_does_not_leak_or_crash() {
    let mut w = FlacWriter::new(Cursor::new(Vec::new()), FlacBits::B24, 2, 44_100).unwrap();
    w.write_i32(&[1, 2, 3, 4]).unwrap();
    drop(w);
}

#[test]
fn create_flac_file_is_atomic_and_no_clobber() {
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("a.flac");
    let s = samples(24, 2, 4_000);
    let o = FlacOptions::default();
    let fill = |w: &mut FlacWriter<BufWriter<File>>| w.write_i32(&s);
    create_flac_file(&out, true, FlacBits::B24, 2, 44_100, &o, fill).unwrap();
    assert_eq!(decode(&std::fs::read(&out).unwrap()).0, s);
    // An existing output is refused, and left as it was.
    let before = std::fs::read(&out).unwrap();
    let e = create_flac_file(&out, true, FlacBits::B24, 2, 44_100, &o, |w| {
        w.write_i32(&[0, 0])
    })
    .unwrap_err();
    assert!(
        matches!(&e, Error::Io(x) if x.kind() == std::io::ErrorKind::AlreadyExists),
        "{e}"
    );
    assert_eq!(std::fs::read(&out).unwrap(), before);
    // A failing fill leaves no partial file and no temporary file.
    let other = d.path().join("b.flac");
    let e = create_flac_file(&other, false, FlacBits::B24, 2, 44_100, &o, |_| {
        Err(Error::Cancelled)
    });
    assert!(matches!(e, Err(Error::Cancelled)));
    assert!(!other.exists());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    // Replacing is allowed without no_clobber.
    create_flac_file(&out, false, FlacBits::B24, 2, 44_100, &o, |w| {
        w.write_i32(&[5, 6])
    })
    .unwrap();
    assert_eq!(decode(&std::fs::read(&out).unwrap()).0, vec![5, 6]);
}

/// The reference tool, where it is installed (the lab's CI image): `flac -t` checks the
/// frames and the MD5, `flac -d` gives the raw samples back.
#[test]
fn reference_flac_tool_accepts_the_file() {
    use std::process::Command;
    if Command::new("flac").arg("--version").output().is_err() {
        eprintln!("skipped: the `flac` tool is not installed");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    for (bits, b) in [(16, FlacBits::B16), (24, FlacBits::B24)] {
        for ch in [1u16, 2, 3, 6, 8] {
            let s = samples(bits, usize::from(ch), 30_000);
            let o = FlacOptions {
                mask: if ch == 8 { Some(0x63F) } else { None },
                ..FlacOptions::default()
            };
            let f = encode(b, ch, 88_200, &s, &o);
            let p = d.path().join(format!("t{bits}-{ch}.flac"));
            std::fs::write(&p, &f).unwrap();
            let t = Command::new("flac")
                .args(["-t", "-s"])
                .arg(&p)
                .output()
                .unwrap();
            assert!(
                t.status.success(),
                "flac -t {bits} {ch}: {}",
                String::from_utf8_lossy(&t.stderr)
            );
            let raw = d.path().join("o.raw");
            let t = Command::new("flac")
                .args([
                    "-d",
                    "-s",
                    "-f",
                    "--force-raw-format",
                    "--endian=little",
                    "--sign=signed",
                    "-o",
                ])
                .arg(&raw)
                .arg(&p)
                .output()
                .unwrap();
            assert!(
                t.status.success(),
                "flac -d: {}",
                String::from_utf8_lossy(&t.stderr)
            );
            let bytes = std::fs::read(&raw).unwrap();
            let w = (bits / 8) as usize;
            let back: Vec<i32> = bytes
                .chunks_exact(w)
                .map(|c| {
                    let mut b4 = [0u8; 4];
                    b4[4 - w..].copy_from_slice(c);
                    i32::from_le_bytes(b4) >> (32 - bits)
                })
                .collect();
            assert_eq!(back, s, "flac -d {bits} {ch}");
        }
    }
}

/// Settings the writer refuses. In the short Miri set, so small and without files.
#[test]
fn bad_settings_are_refused() {
    let try_new = |bits, ch, rate, o: &FlacOptions| {
        FlacWriter::with_options(Cursor::new(Vec::new()), bits, ch, rate, o).err()
    };
    let d = FlacOptions::default();
    for ch in [0u16, 9, u16::MAX] {
        assert!(
            try_new(FlacBits::B24, ch, 44_100, &d).is_some(),
            "{ch} channels"
        );
    }
    for rate in [0u32, 65_537, 655_351, u32::MAX] {
        assert!(try_new(FlacBits::B16, 2, rate, &d).is_some(), "{rate} Hz");
    }
    let level = FlacOptions {
        compression: 9,
        ..d.clone()
    };
    assert!(try_new(FlacBits::B24, 2, 44_100, &level).is_some());
    for mask in [0x1u32, 0x7, 0xFF, u32::MAX] {
        let o = FlacOptions {
            mask: Some(mask),
            ..d.clone()
        };
        assert!(
            try_new(FlacBits::B24, 2, 44_100, &o).is_some(),
            "mask {mask:#x}"
        );
    }
    let many = FlacOptions {
        tags: vec![("K".into(), "v".into()); MAX_TAGS + 1],
        ..d.clone()
    };
    assert!(try_new(FlacBits::B24, 2, 44_100, &many).is_some());
    for (k, v) in [("", "x"), ("A=B", "x"), ("K\u{e9}y", "x"), ("K", "a\0b")] {
        let o = FlacOptions {
            tags: vec![(k.into(), v.into())],
            ..d.clone()
        };
        assert!(try_new(FlacBits::B24, 2, 44_100, &o).is_some(), "{k:?}");
    }
    let big = FlacOptions {
        tags: vec![("K".into(), "v".repeat(MAX_TAG_BYTES))],
        ..d
    };
    assert!(try_new(FlacBits::B24, 2, 44_100, &big).is_some());
}

/// Two short streams, one with verify mode: small enough for the short Miri set.
#[test]
fn a_short_stream() {
    for (ch, verify) in [(1u16, true), (2, false)] {
        let s = samples(24, usize::from(ch), 40);
        let o = FlacOptions {
            verify,
            ..FlacOptions::default()
        };
        assert_eq!(decode(&encode(FlacBits::B24, ch, 88_200, &s, &o)).0, s);
    }
}

/// A stream that starts in the middle of its output: the header is patched where it is.
#[test]
fn the_output_need_not_start_at_zero() {
    let s = samples(24, 2, 5_000);
    let mut out = Cursor::new(vec![7u8; 100]);
    out.set_position(100);
    let mut w = FlacWriter::new(out, FlacBits::B24, 2, 88_200).unwrap();
    w.write_i32(&s).unwrap();
    w.finish().unwrap();
    let all = w.into_inner().into_inner();
    assert_eq!(all[..100], [7u8; 100]);
    let alone = encode(FlacBits::B24, 2, 88_200, &s, &FlacOptions::default());
    assert_eq!(all[100..], alone);
}

/// Verify mode finds a frame that is not the one of its samples.
#[test]
fn verify_mode_finds_a_planted_fault() {
    let s = samples(24, 2, 9_000);
    assert!(enc::planted_fault_is_found(&s));
}

/// After a failure the stream is broken for good: later writes and `finish` fail as well, even
/// when the output has room again, so a file with a hole is never reported as finished.
#[test]
fn a_failed_writer_stays_failed() {
    let s = samples(24, 2, 50_000);
    let sink = Flaky {
        inner: Cursor::new(Vec::new()),
        left: 6_000,
        no_seek_back: false,
    };
    let mut w = FlacWriter::new(sink, FlacBits::B24, 2, 44_100).unwrap();
    assert!(matches!(w.write_i32(&s), Err(Error::Io(_))));
    assert_eq!(w.frames(), 0, "a failed write is not counted");
    w.enc.writer_mut().left = usize::MAX;
    assert!(matches!(w.write_i32(&[1, 2]), Err(Error::Io(_))));
    assert!(matches!(w.write_s24le(&[0; 6]), Err(Error::Io(_))));
    for _ in 0..2 {
        assert!(matches!(w.finish(), Err(Error::Io(_))));
    }
}

/// The header cannot be patched: `finish` fails, and a second call does not hide that.
#[test]
fn a_header_that_cannot_be_patched_is_an_error() {
    let sink = Flaky {
        inner: Cursor::new(Vec::new()),
        left: usize::MAX,
        no_seek_back: true,
    };
    let mut w = FlacWriter::new(sink, FlacBits::B24, 2, 44_100).unwrap();
    w.write_i32(&samples(24, 2, 5_000)).unwrap();
    for _ in 0..2 {
        assert!(matches!(w.finish(), Err(Error::Io(_))));
    }
}

/// The metadata after STREAMINFO is one comment block, the last one: the vendor string, the
/// channel mask, then the tags in the order given. The first frame follows it.
#[test]
fn the_comment_block_holds_mask_and_tags_in_order() {
    let o = FlacOptions {
        mask: Some(0x0F),
        tags: vec![
            ("TITLE".into(), "Gr\u{fc}n = 1".into()),
            ("ARTIST".into(), "B".into()),
            ("ARTIST".into(), String::new()),
        ],
        ..FlacOptions::default()
    };
    let f = encode(FlacBits::B24, 4, 88_200, &samples(24, 4, 100), &o);
    assert_eq!(f[4..8], [0, 0, 0, 34], "STREAMINFO, not the last block");
    assert_eq!(f[42], 0x84, "comments, the last block");
    let len = u32::from_be_bytes([0, f[43], f[44], f[45]]) as usize;
    let (mut body, frames) = f[46..].split_at(len);
    // Takes one length-prefixed text off the front.
    let text = |n: &mut &[u8]| {
        let (len, rest) = n.split_at(4);
        let (a, b) = rest.split_at(u32::from_le_bytes(len.try_into().unwrap()) as usize);
        *n = b;
        String::from_utf8(a.to_vec()).unwrap()
    };
    // The vendor string names the version that the manifest pins.
    let vendor = text(&mut body);
    let version = vendor.strip_prefix("rusty_flac ").unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(manifest).unwrap();
    assert!(
        [
            format!("rusty_flac = {{ version = \"={version}\""),
            // As `cargo package` writes it.
            format!("[dependencies.rusty_flac]\nversion = \"={version}\""),
        ]
        .iter()
        .any(|pin| manifest.replace("\r\n", "\n").contains(pin)),
        "the manifest does not pin {vendor}"
    );
    let (count, rest) = body.split_at(4);
    assert_eq!(count, 4u32.to_le_bytes());
    body = rest;
    for want in [
        "WAVEFORMATEXTENSIBLE_CHANNEL_MASK=0x000f",
        "TITLE=Gr\u{fc}n = 1",
        "ARTIST=B",
        "ARTIST=",
    ] {
        assert_eq!(text(&mut body), want);
    }
    assert!(body.is_empty());
    assert_eq!(frames[..2], [0xFF, 0xF8], "a frame of fixed block size");
}

/// The documented three steps of the compression level (docs/options.md): 0 to 2, 3 to 5 and
/// 6 to 8 each give the same file, and the highest gives the smallest.
#[test]
fn the_compression_levels_have_three_steps() {
    let s = samples(24, 2, 20_000);
    let files: Vec<Vec<u8>> = (0..=8)
        .map(|compression| {
            let o = FlacOptions {
                compression,
                ..FlacOptions::default()
            };
            encode(FlacBits::B24, 2, 88_200, &s, &o)
        })
        .collect();
    for (level, f) in files.iter().enumerate() {
        assert!(*f == files[level / 3 * 3], "level {level}");
    }
    assert!(files[8].len() < files[0].len());
    assert!(files[8].len() <= files[3].len());
}
