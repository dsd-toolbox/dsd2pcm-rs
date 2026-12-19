//! RF64 output and the plain header style of `WavWriter`, and RF64 input.
//!
//! The RF64 layout is EBU Tech 3306: the form is `RF64` with size 0xFFFFFFFF, a `ds64` chunk
//! (riff size, data size and sample count as 64-bit, no table) in the place of the `JUNK`
//! chunk reserved after `WAVE`, and 0xFFFFFFFF as the size of `data`. A file past 4 GiB is
//! written through a sink that keeps the first bytes only.

use dsd2pcm::io::PcmRead;
use dsd2pcm::wav::{HeaderStyle, WavFormat, WavOptions, WavReader, WavWriter};
use std::io::{Cursor, Seek, SeekFrom, Write};

/// A writer that remembers the first `HEAD` bytes written and the length, and discards the
/// rest.
struct Sink {
    head: Vec<u8>,
    pos: u64,
    len: u64,
}

const HEAD: usize = 256;

impl Sink {
    fn new() -> Sink {
        Sink {
            head: vec![0; HEAD],
            pos: 0,
            len: 0,
        }
    }
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        for (i, b) in buf
            .iter()
            .take(HEAD.saturating_sub(self.pos as usize))
            .enumerate()
        {
            self.head[self.pos as usize + i] = *b;
        }
        self.pos += buf.len() as u64;
        self.len = self.len.max(self.pos);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for Sink {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.pos = match to {
            SeekFrom::Start(n) => n,
            SeekFrom::End(d) => (self.len as i64 + d) as u64,
            SeekFrom::Current(d) => (self.pos as i64 + d) as u64,
        };
        Ok(self.pos)
    }
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Over 4 GiB the file becomes RF64 with the sizes in `ds64`.
#[test]
fn past_4_gib_becomes_rf64() {
    let opts = WavOptions::new().with_rf64(true);
    let mut w = WavWriter::with_options(Sink::new(), WavFormat::I24, 2, 176_400, &opts).unwrap();
    assert_eq!(w.data_offset(), 44 + 36 + 24);
    let chunk = vec![0u8; 24 << 20];
    let mut data = 0u64;
    while data <= (1 << 32) {
        w.write_raw(&chunk).unwrap();
        data += chunk.len() as u64;
    }
    w.finish().unwrap();
    let s = w.into_inner();
    let h = &s.head;
    assert_eq!(&h[0..4], b"RF64");
    assert_eq!(le32(h, 4), u32::MAX);
    assert_eq!(&h[8..12], b"WAVE");
    assert_eq!(&h[12..16], b"ds64");
    assert_eq!(le32(h, 16), 28);
    let off = 12 + 8 + 28; // after ds64
    assert_eq!(&h[off..off + 4], b"fmt ");
    let data_chunk = off + 8 + 40; // extensible fmt is 40 bytes
    assert_eq!(&h[data_chunk..data_chunk + 4], b"data");
    assert_eq!(le32(h, data_chunk + 4), u32::MAX);
    assert_eq!(le64(h, 28), data); // data size
    assert_eq!(le64(h, 20), s.len - 8); // riff size
    assert_eq!(le64(h, 36), data / 6); // sample count (frames of 2 x 3 bytes)
    assert_eq!(le32(h, 44), 0); // table length
    assert_eq!(s.len, data_chunk as u64 + 8 + data);
}

/// Under 4 GiB with RF64 allowed, the file is plain RIFF and the `JUNK` chunk stays.
#[test]
fn small_files_stay_riff_with_a_junk_chunk() {
    let opts = WavOptions::new().with_rf64(true);
    let mut w =
        WavWriter::with_options(Cursor::new(Vec::new()), WavFormat::I16, 2, 44_100, &opts).unwrap();
    w.write_raw(&[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    w.finish().unwrap();
    let b = w.into_inner().into_inner();
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(le32(&b, 4) as usize, b.len() - 8);
    assert_eq!(&b[12..16], b"JUNK");
    let mut r = WavReader::new(Cursor::new(b)).unwrap();
    assert_eq!(r.info().frames, 2);
    let mut out = vec![Vec::new(), Vec::new()];
    assert_eq!(r.read_frames(10, &mut out).unwrap(), 2);
}

/// Without RF64 a file past 4 GiB is still refused, as in 0.2.
#[test]
fn without_rf64_the_limit_stands() {
    let mut w = WavWriter::new(Sink::new(), WavFormat::I24, 2, 176_400).unwrap();
    let chunk = vec![0u8; 24 << 20];
    let mut failed = false;
    for _ in 0..200 {
        if w.write_raw(&chunk).is_err() {
            failed = true;
            break;
        }
    }
    assert!(failed);
}

/// An RF64 file as the reader meets it: `ds64` gives the size of `data`, whose own size is
/// 0xFFFFFFFF.
#[test]
fn reads_rf64() {
    let samples: Vec<u8> = (0..24u8).collect(); // 4 frames of 2 x 24-bit... 6 bytes each
    let mut f = b"RF64".to_vec();
    f.extend_from_slice(&u32::MAX.to_le_bytes());
    f.extend_from_slice(b"WAVEds64");
    f.extend_from_slice(&28u32.to_le_bytes());
    f.extend_from_slice(&0u64.to_le_bytes()); // riff size (not used by the reader)
    f.extend_from_slice(&(samples.len() as u64).to_le_bytes());
    f.extend_from_slice(&4u64.to_le_bytes());
    f.extend_from_slice(&0u32.to_le_bytes());
    f.extend_from_slice(b"fmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 2] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    f.extend_from_slice(&88_200u32.to_le_bytes());
    f.extend_from_slice(&(88_200u32 * 6).to_le_bytes());
    f.extend_from_slice(&6u16.to_le_bytes());
    f.extend_from_slice(&24u16.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&u32::MAX.to_le_bytes());
    f.extend_from_slice(&samples);
    let mut r = WavReader::new(Cursor::new(f.clone())).unwrap();
    assert_eq!(r.info().frames, 4);
    assert_eq!(r.info().sample_rate, 88_200);
    let mut out = vec![Vec::new(), Vec::new()];
    assert_eq!(r.read_frames(10, &mut out).unwrap(), 4);
    // A cut file reads what is there; "RIFF" with ds64 is not special.
    f.truncate(f.len() - 6);
    assert_eq!(WavReader::new(Cursor::new(f)).unwrap().info().frames, 3);
}

/// The plain style: a 16-byte `fmt ` for integers whatever the width and channel count, and
/// for floats an 18-byte one plus a `fact` chunk with the frame count.
#[test]
fn plain_style_headers() {
    let plain = WavOptions::new().with_style(HeaderStyle::Plain);
    let mut w = WavWriter::with_options(Cursor::new(Vec::new()), WavFormat::I24, 6, 88_200, &plain)
        .unwrap();
    w.write_raw(&[0; 36]).unwrap();
    w.finish().unwrap();
    let b = w.into_inner().into_inner();
    assert_eq!(&b[12..16], b"fmt ");
    assert_eq!(le32(&b, 16), 16);
    assert_eq!(u16::from_le_bytes([b[20], b[21]]), 1);
    assert_eq!(&b[36..40], b"data");
    assert_eq!(b.len(), 44 + 36);

    let mut w = WavWriter::with_options(Cursor::new(Vec::new()), WavFormat::F32, 2, 96_000, &plain)
        .unwrap();
    w.write_raw(&[0; 24]).unwrap(); // 3 frames
    w.finish().unwrap();
    let b = w.into_inner().into_inner();
    assert_eq!(le32(&b, 16), 18);
    assert_eq!(u16::from_le_bytes([b[20], b[21]]), 3);
    assert_eq!(&b[38..42], b"fact");
    assert_eq!(le32(&b, 42), 4);
    assert_eq!(le32(&b, 46), 3);
    assert_eq!(&b[50..54], b"data");
    assert_eq!(le32(&b, 54), 24);
    assert_eq!(le32(&b, 4) as usize, b.len() - 8);
    // The reader takes it.
    let r = WavReader::new(Cursor::new(b)).unwrap();
    assert_eq!(r.info().frames, 3);
    assert_eq!(r.channel_mask(), None);
    // No mask in this style.
    assert!(WavWriter::with_options(
        Cursor::new(Vec::new()),
        WavFormat::I16,
        2,
        44_100,
        &plain.with_mask(3)
    )
    .is_err());
}
