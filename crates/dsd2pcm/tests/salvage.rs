//! Salvage mode: deliberately damaged DSF and DFF files give exact gap reports, and the
//! undamaged parts read the same as in a normal read.

use dsd2pcm::convert::dsd64_to_pcm;
use dsd2pcm::dff::{DffReader, DffWriter};
use dsd2pcm::dsf::{DsfReader, DsfWriter};
use dsd2pcm::io::{DsdRead, DsdWrite, Gap, GapReason};
use dsd2pcm::wav::{WavFormat, WavWriter};
use dsd2pcm::{Error, FormatErrorKind, PcmOptions, PcmRate, Threads};
use std::io::{Cursor, Read, Seek, SeekFrom};

const BLOCK: usize = 4096;
const IDLE: u8 = 0x69;

fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s as u8
        })
        .collect()
}

/// Two channels of `blocks` blocks of noise.
fn channels(blocks: usize) -> [Vec<u8>; 2] {
    [noise(blocks * BLOCK, 1), noise(blocks * BLOCK, 2)]
}

fn dsf(ch: &[Vec<u8>; 2]) -> Vec<u8> {
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), 2, 2_822_400, None).unwrap();
    w.write_bytes(ch).unwrap();
    w.finish(ch[0].len() as u64 * 8).unwrap();
    w.into_inner().into_inner()
}

fn dff(ch: &[Vec<u8>; 2]) -> Vec<u8> {
    let mut w = DffWriter::new(Cursor::new(Vec::new()), 2, 2_822_400).unwrap();
    w.write_bytes(ch).unwrap();
    w.finish(ch[0].len() as u64 * 8).unwrap();
    w.into_inner().into_inner()
}

/// A reader that fails every read touching the file bytes `bad`.
struct Failing {
    inner: Cursor<Vec<u8>>,
    bad: std::ops::Range<u64>,
}

impl Read for Failing {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let at = self.inner.position();
        if at < self.bad.end && at + buf.len() as u64 > self.bad.start {
            return Err(std::io::Error::other("injected read error"));
        }
        self.inner.read(buf)
    }
}

impl Seek for Failing {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

fn failing(file: Vec<u8>, bad: std::ops::Range<u64>) -> Failing {
    Failing {
        inner: Cursor::new(file),
        bad,
    }
}

fn read_all(r: &mut dyn DsdRead, max: usize) -> Vec<Vec<u8>> {
    let mut out = vec![Vec::new(); usize::from(r.info().channels)];
    while r.read_bytes(max, &mut out).unwrap() > 0 {}
    out
}

#[test]
fn intact_files_have_no_gaps_and_read_the_same() {
    let ch = channels(4);
    for (file, is_dsf) in [(dsf(&ch), true), (dff(&ch), false)] {
        let (mut a, mut b): (Box<dyn DsdRead>, Box<dyn DsdRead>) = if is_dsf {
            (
                Box::new(DsfReader::new(Cursor::new(file.clone())).unwrap()),
                Box::new(DsfReader::new_salvage(Cursor::new(file)).unwrap()),
            )
        } else {
            (
                Box::new(DffReader::new(Cursor::new(file.clone())).unwrap()),
                Box::new(DffReader::new_salvage(Cursor::new(file)).unwrap()),
            )
        };
        assert_eq!(read_all(&mut *a, 100_000), read_all(&mut *b, 100_000));
        assert!(b.gaps().is_empty());
    }
}

#[test]
fn dsf_truncated() {
    let ch = channels(3);
    let file = dsf(&ch);
    // Header 92 bytes; keep 2 complete block groups and 100 bytes of the third.
    let cut = 92 + 2 * 2 * BLOCK + 100;
    let damaged = file[..cut].to_vec();
    let e = DsfReader::new(Cursor::new(damaged.clone())).unwrap_err();
    assert!(matches!(&e, Error::Format(f) if f.kind() == FormatErrorKind::Truncated));
    let mut r = DsfReader::new_salvage(Cursor::new(damaged)).unwrap();
    assert_eq!(r.info().samples, 2 * BLOCK as u64 * 8);
    // Any read size gives the same bytes: the original's first two blocks.
    for max in [1, BLOCK, 3 * BLOCK, 1 << 20] {
        let mut r = DsfReader::new_salvage(Cursor::new(file[..cut].to_vec())).unwrap();
        let got = read_all(&mut r, max);
        assert_eq!(got[0], ch[0][..2 * BLOCK]);
        assert_eq!(got[1], ch[1][..2 * BLOCK]);
    }
    let want = [Gap::new(
        2 * BLOCK as u64 * 8,
        BLOCK as u64 * 8,
        GapReason::Truncated,
    )];
    assert_eq!(r.gaps(), want);
    assert_eq!(read_all(&mut r, 1 << 20)[0].len(), 2 * BLOCK);
    assert_eq!(r.gaps(), want);
}

#[test]
fn dsf_without_a_complete_block_is_refused() {
    let file = dsf(&channels(3));
    let e = DsfReader::new_salvage(Cursor::new(file[..92 + BLOCK].to_vec())).unwrap_err();
    assert!(matches!(&e, Error::Format(f) if f.kind() == FormatErrorKind::Truncated));
}

#[test]
fn dsf_unreadable_block_is_silence() {
    let ch = channels(4);
    let file = dsf(&ch);
    // A read error inside the second block group (channel 1's block of it).
    let group = (2 * BLOCK) as u64;
    let bad = 92 + group + BLOCK as u64 + 10..92 + group + BLOCK as u64 + 11;
    let e = read_all_err(DsfReader::new(failing(file.clone(), bad.clone())).unwrap());
    assert!(matches!(e, Error::Io(_)));
    for max in [1, BLOCK, 1 << 20] {
        let mut r = DsfReader::new_salvage(failing(file.clone(), bad.clone())).unwrap();
        let got = read_all(&mut r, max);
        let g = BLOCK;
        for c in 0..2 {
            assert_eq!(got[c].len(), 4 * g);
            assert_eq!(got[c][..g], ch[c][..g]);
            assert!(got[c][g..2 * g].iter().all(|&b| b == IDLE));
            assert_eq!(got[c][2 * g..], ch[c][2 * g..]);
        }
        assert_eq!(
            r.gaps(),
            [Gap::new(g as u64 * 8, g as u64 * 8, GapReason::Unreadable)]
        );
    }
}

fn read_all_err(mut r: impl DsdRead) -> Error {
    let mut out = vec![Vec::new(); usize::from(r.info().channels)];
    loop {
        match r.read_bytes(1 << 20, &mut out) {
            Err(e) => return e,
            Ok(0) => panic!("no error"),
            Ok(_) => {}
        }
    }
}

#[test]
fn dsf_neighbouring_unreadable_blocks_make_one_gap() {
    let ch = channels(4);
    let file = dsf(&ch);
    let group = (2 * BLOCK) as u64;
    let mut r = DsfReader::new_salvage(failing(file, 92 + group + 5..92 + 3 * group - 5)).unwrap();
    read_all(&mut r, 1 << 20);
    assert_eq!(
        r.gaps(),
        [Gap::new(
            BLOCK as u64 * 8,
            2 * BLOCK as u64 * 8,
            GapReason::Unreadable
        )]
    );
}

#[test]
fn dff_truncated() {
    let ch = channels(3);
    let file = dff(&ch);
    let total = ch[0].len();
    // The DSD chunk's data is the last thing in the file; cut it after 5000 turns and a
    // lone byte of the next.
    let data_start = file.len() - 2 * total;
    let cut = data_start + 2 * 5000 + 1;
    let damaged = file[..cut].to_vec();
    let e = DffReader::new(Cursor::new(damaged.clone())).unwrap_err();
    assert!(matches!(&e, Error::Format(f) if f.kind() == FormatErrorKind::Truncated));
    let mut r = DffReader::new_salvage(Cursor::new(damaged)).unwrap();
    assert_eq!(r.info().samples, 5000 * 8);
    let got = read_all(&mut r, 777);
    assert_eq!(got[0], ch[0][..5000]);
    assert_eq!(got[1], ch[1][..5000]);
    assert_eq!(
        r.gaps(),
        [Gap::new(
            5000 * 8,
            (total as u64 - 5000) * 8,
            GapReason::Truncated
        )]
    );
}

#[test]
fn dff_unreadable_piece_is_silence() {
    let ch = channels(4);
    let file = dff(&ch);
    let total = ch[0].len();
    let data_start = (file.len() - 2 * total) as u64;
    // A read error in the byte at turn 5000 (the second 4096-byte piece).
    let bad = data_start + 2 * 5000..data_start + 2 * 5000 + 1;
    for max in [1 << 20, 100, BLOCK] {
        let mut r = DffReader::new_salvage(failing(file.clone(), bad.clone())).unwrap();
        let got = read_all(&mut r, max);
        // Pieces start where the read that failed started, so the gap depends on how the
        // reads were cut; it always holds the bad byte, is at most a piece, and is
        // exactly what is silent.
        let g = r.gaps();
        assert_eq!(g.len(), 1, "{g:?}");
        assert_eq!(g[0].reason, GapReason::Unreadable);
        assert!(g[0].position <= 5000 * 8 && 5000 * 8 < g[0].position + g[0].length);
        assert!(g[0].length <= BLOCK as u64 * 8);
        let (a, b) = (
            (g[0].position / 8) as usize,
            ((g[0].position + g[0].length) / 8) as usize,
        );
        for c in 0..2 {
            assert_eq!(got[c].len(), total);
            assert_eq!(got[c][..a], ch[c][..a]);
            assert!(got[c][a..b].iter().all(|&x| x == IDLE));
            assert_eq!(got[c][b..], ch[c][b..]);
        }
    }
}

fn to_pcm(r: impl DsdRead + Send + 'static) -> Vec<u8> {
    let opts = PcmOptions::new(PcmRate::Hz176400).with_threads(Threads::Single);
    let mut w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I24, 2, opts.rate.hz()).unwrap();
    let rep = dsd64_to_pcm(Box::new(r), &mut w, &opts).unwrap();
    w.finish().unwrap();
    let off = w.data_offset() as usize;
    let _ = rep;
    w.into_inner().into_inner()[off..].to_vec()
}

#[test]
fn undamaged_parts_convert_to_the_same_pcm() {
    let ch = channels(24);
    let file = dsf(&ch);
    let whole = to_pcm(DsfReader::new(Cursor::new(file.clone())).unwrap());
    let group = (2 * BLOCK) as u64;
    // Damage the block group 12 of 24.
    let bad = 92 + 12 * group + 3..92 + 12 * group + 4;
    let salvaged = to_pcm(DsfReader::new_salvage(failing(file, bad)).unwrap());
    assert_eq!(whole.len(), salvaged.len(), "the length is kept");
    // Output bytes per DSD byte per channel: 3 bytes per 16 samples per channel, 2 channels.
    let per_block = BLOCK * 8 / 16 * 3 * 2;
    // Clear of the gap and the filter's reach on either side the bytes are identical.
    let (lo, hi) = (12 * per_block, 13 * per_block);
    let margin = 4 * per_block;
    assert_eq!(whole[..lo - margin], salvaged[..lo - margin]);
    assert_eq!(whole[hi + margin..], salvaged[hi + margin..]);
    assert_ne!(whole[lo..hi], salvaged[lo..hi]);
}

#[test]
fn convert_reports_the_gaps() {
    let ch = channels(3);
    let file = dsf(&ch);
    let group = (2 * BLOCK) as u64;
    let r = DsfReader::new_salvage(failing(file, 92 + group + 1..92 + group + 2)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400).with_threads(Threads::Single);
    let mut w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I24, 2, opts.rate.hz()).unwrap();
    let rep = dsd64_to_pcm(Box::new(r), &mut w, &opts).unwrap();
    assert_eq!(
        rep.gaps,
        [Gap::new(
            BLOCK as u64 * 8,
            BLOCK as u64 * 8,
            GapReason::Unreadable
        )]
    );
}

/// Asserts `g` is one unreadable gap followed by one truncated gap, in position order.
fn assert_unreadable_then_truncated(g: &[Gap], kept_samples: u64) {
    assert_eq!(g.len(), 2, "{g:?}");
    assert_eq!(g[0].reason, GapReason::Unreadable, "{g:?}");
    assert_eq!(g[1].reason, GapReason::Truncated, "{g:?}");
    assert_eq!(g[1].position, kept_samples, "{g:?}");
    assert!(g[0].position + g[0].length <= g[1].position, "{g:?}");
}

#[test]
fn dsf_truncated_and_unreadable_gaps_are_in_order() {
    let ch = channels(4);
    let file = dsf(&ch);
    let group = (2 * BLOCK) as u64;
    // Three complete block groups kept, and a few bytes of the fourth.
    let damaged = file[..(92 + 3 * group + 10) as usize].to_vec();
    let bad = 92 + group + 1..92 + group + 2;
    let mut r = DsfReader::new_salvage(failing(damaged.clone(), bad.clone())).unwrap();
    read_all(&mut r, 1 << 20);
    assert_unreadable_then_truncated(r.gaps(), 3 * BLOCK as u64 * 8);
    // The same through the conversion report.
    let r = DsfReader::new_salvage(failing(damaged, bad)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400).with_threads(Threads::Single);
    let mut w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I24, 2, opts.rate.hz()).unwrap();
    let rep = dsd64_to_pcm(Box::new(r), &mut w, &opts).unwrap();
    assert_unreadable_then_truncated(&rep.gaps, 3 * BLOCK as u64 * 8);
}

#[test]
fn dff_truncated_and_unreadable_gaps_are_in_order() {
    let ch = channels(4);
    let file = dff(&ch);
    let total = ch[0].len();
    let data_start = file.len() - 2 * total;
    let damaged = file[..data_start + 2 * 9000 + 1].to_vec();
    let bad = (data_start + 2 * 100) as u64..(data_start + 2 * 100 + 1) as u64;
    let mut r = DffReader::new_salvage(failing(damaged.clone(), bad.clone())).unwrap();
    read_all(&mut r, 1 << 20);
    assert_unreadable_then_truncated(r.gaps(), 9000 * 8);
    let r = DffReader::new_salvage(failing(damaged, bad)).unwrap();
    let opts = PcmOptions::new(PcmRate::Hz176400).with_threads(Threads::Single);
    let mut w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I24, 2, opts.rate.hz()).unwrap();
    let rep = dsd64_to_pcm(Box::new(r), &mut w, &opts).unwrap();
    assert_unreadable_then_truncated(&rep.gaps, 9000 * 8);
}

/// Property: on intact files of many shapes, salvage equals strict for every request size,
/// and reports no gap.
#[test]
fn intact_files_salvage_equals_strict_for_many_shapes() {
    for blocks in [1usize, 2, 3, 5] {
        let ch = channels(blocks);
        for max in [1usize, 7, 4095, 4096, 4097, 1 << 20] {
            let f = dsf(&ch);
            let mut a = DsfReader::new(Cursor::new(f.clone())).unwrap();
            let mut b = DsfReader::new_salvage(Cursor::new(f)).unwrap();
            assert_eq!(read_all(&mut a, max), read_all(&mut b, max));
            assert!(b.gaps().is_empty());
            let f = dff(&ch);
            let mut a = DffReader::new(Cursor::new(f.clone())).unwrap();
            let mut b = DffReader::new_salvage(Cursor::new(f)).unwrap();
            assert_eq!(read_all(&mut a, max), read_all(&mut b, max));
            assert!(b.gaps().is_empty());
        }
    }
}

/// Property: cutting a file at any length never panics or fails a read in salvage mode, and
/// the gaps are sorted and non-overlapping; what opens delivers the declared length.
#[test]
fn any_cut_of_a_file_salvages_with_ordered_gaps() {
    let ch = channels(3);
    for (file, is_dsf) in [(dsf(&ch), true), (dff(&ch), false)] {
        for cut in (0..file.len()).step_by(251).chain([file.len() - 1]) {
            let part = file[..cut].to_vec();
            let r: Result<Box<dyn DsdRead>, _> = if is_dsf {
                DsfReader::new_salvage(Cursor::new(part)).map(|r| Box::new(r) as Box<dyn DsdRead>)
            } else {
                DffReader::new_salvage(Cursor::new(part)).map(|r| Box::new(r) as Box<dyn DsdRead>)
            };
            let Ok(mut r) = r else { continue };
            let want = r.info().samples.div_ceil(8);
            let got = read_all(&mut *r, 5000);
            assert!(got.iter().all(|c| c.len() as u64 == want), "cut {cut}");
            let mut end = 0;
            for g in r.gaps() {
                assert!(g.position >= end, "cut {cut}: {:?}", r.gaps());
                end = g.position + g.length;
            }
        }
    }
}
