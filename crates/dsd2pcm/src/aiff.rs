//! AIFF and AIFF-C reader and writer (Apple "Audio Interchange File Format" 1.3 and the
//! AIFF-C draft).
//!
//! The reader takes 1 to 6 channels of big-endian integer samples of 8 to 32 bits (AIFF, and
//! AIFF-C `NONE`/`twos`), little-endian integers (`sowt`), and IEEE floats (`fl32`/`FL32`,
//! `fl64`/`FL64`), as `f64` with digital full scale at +-1.0. Chunks may come in any
//! order; the sample rate is the 80-bit extended float of the `COMM` chunk. The writer
//! writes plain AIFF with 16, 24 or 32-bit big-endian integers.

use crate::error::{
    format_err, unsupported, ArgumentKind, FormatErrorKind, Result, UnsupportedKind,
};
use crate::io::{read_exact_arr, seek_to, PcmInfo, PcmRead, MAX_CHUNKS};
use std::io::{Read, Seek, SeekFrom, Write};

/// Largest number of frames one `read_frames` call returns.
pub const MAX_CHUNK: usize = 1 << 20;

/// `v * 2^k` from exact powers of two (`powi` is not exact under Miri, which perturbs it).
fn scale2(mut v: f64, mut k: i32) -> f64 {
    let pow2 = |n: i32| f64::from_bits(((n + 1023) as u64) << 52);
    while k > 1000 {
        v *= pow2(1000);
        k -= 1000;
    }
    while k < -1000 {
        v *= pow2(-1000);
        k += 1000;
    }
    v * pow2(k)
}

/// The 80-bit IEEE extended float (as stored: sign and exponent, then the 64-bit mantissa
/// with its integer bit) as an `f64`; `None` for NaN and infinity.
pub fn ext80_to_f64(b: &[u8; 10]) -> Option<f64> {
    let se = u16::from_be_bytes([b[0], b[1]]);
    let mut m = [0u8; 8];
    m.copy_from_slice(&b[2..10]);
    let mant = u64::from_be_bytes(m);
    let exp = i32::from(se & 0x7FFF);
    if exp == 0 && mant == 0 {
        return Some(0.0);
    }
    if exp == 0x7FFF {
        return None;
    }
    let v = scale2(mant as f64, exp - 16383 - 63);
    Some(if se & 0x8000 != 0 { -v } else { v })
}

/// A positive integer sample rate as an 80-bit IEEE extended float (the form of an AIFF
/// `COMM` chunk). 0 gives zero.
pub fn ext80_from_rate(rate: u32) -> [u8; 10] {
    let mut b = [0u8; 10];
    if rate == 0 {
        return b;
    }
    let e = 31 - rate.leading_zeros();
    let exp = (16383 + e) as u16;
    let mant = u64::from(rate) << (63 - e);
    b[..2].copy_from_slice(&exp.to_be_bytes());
    b[2..].copy_from_slice(&mant.to_be_bytes());
    b
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Enc {
    /// Signed integer of this many bits (8 to 32), big endian.
    Be(u32),
    /// Signed integer, little endian (`sowt`).
    Le(u32),
    F32,
    F64,
}

impl Enc {
    fn width(self) -> usize {
        match self {
            Enc::Be(b) | Enc::Le(b) => b.div_ceil(8) as usize,
            Enc::F32 => 4,
            Enc::F64 => 8,
        }
    }

    fn sample(self, b: &[u8]) -> f64 {
        match self {
            Enc::Be(bits) | Enc::Le(bits) => {
                let w = b.len();
                let mut v: i64 = 0;
                for k in 0..w {
                    let i = if matches!(self, Enc::Le(_)) {
                        k
                    } else {
                        w - 1 - k
                    };
                    v |= i64::from(b[i]) << (8 * k);
                }
                let sign = 1i64 << (8 * w - 1);
                if v & sign != 0 {
                    v -= sign << 1;
                }
                // Samples of fewer bits than their bytes are left-justified.
                let _ = bits;
                v as f64 / sign as f64
            }
            Enc::F32 => {
                let v = f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                if v.is_finite() {
                    v
                } else {
                    0.0
                }
            }
            Enc::F64 => {
                let v = f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                if v.is_finite() {
                    v
                } else {
                    0.0
                }
            }
        }
    }
}

/// AIFF and AIFF-C reader.
#[derive(Debug)]
pub struct AiffReader<R> {
    r: R,
    info: PcmInfo,
    enc: Enc,
    remaining: u64,
    buf: Vec<u8>,
}

impl<R: Read + Seek> AiffReader<R> {
    /// Parses the headers and positions the reader at the first sample.
    pub fn new(mut r: R) -> Result<Self> {
        let file_len = r.seek(SeekFrom::End(0))?;
        r.seek(SeekFrom::Start(0))?;
        let hdr: [u8; 12] = read_exact_arr(&mut r)?;
        if &hdr[0..4] != b"FORM" || (&hdr[8..12] != b"AIFF" && &hdr[8..12] != b"AIFC") {
            return format_err(
                FormatErrorKind::NotRecognised,
                "not an AIFF file (no FORM/AIFF header)",
            );
        }
        let aifc = &hdr[8..12] == b"AIFC";
        let mut pos = 12u64;
        let mut comm: Option<(u16, u64, u16, f64, [u8; 4])> = None;
        let mut ssnd: Option<(u64, u64)> = None;
        let mut chunks = 0;
        while comm.is_none() || ssnd.is_none() {
            if chunks == MAX_CHUNKS {
                return format_err(
                    FormatErrorKind::LimitExceeded,
                    "AIFF file has too many chunks",
                );
            }
            chunks += 1;
            if pos + 8 > file_len {
                return format_err(
                    FormatErrorKind::Malformed,
                    "AIFF file has no COMM or SSND chunk",
                );
            }
            seek_to(&mut r, pos)?;
            let ck: [u8; 8] = read_exact_arr(&mut r)?;
            let size = u64::from(u32::from_be_bytes([ck[4], ck[5], ck[6], ck[7]]));
            let body = pos + 8;
            match &ck[0..4] {
                b"COMM" => {
                    let min = if aifc { 22 } else { 18 };
                    if size < min || body + size > file_len {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "AIFF COMM chunk is invalid",
                        );
                    }
                    let c: [u8; 18] = read_exact_arr(&mut r)?;
                    let rate =
                        ext80_to_f64(c[8..18].try_into().unwrap_or(&[0; 10])).filter(|v| *v >= 1.0);
                    let Some(rate) = rate else {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "AIFF sample rate is invalid",
                        );
                    };
                    let comp = if aifc {
                        read_exact_arr::<4, _>(&mut r)?
                    } else {
                        *b"NONE"
                    };
                    comm = Some((
                        u16::from_be_bytes([c[0], c[1]]),
                        u64::from(u32::from_be_bytes([c[2], c[3], c[4], c[5]])),
                        u16::from_be_bytes([c[6], c[7]]),
                        rate,
                        comp,
                    ));
                }
                b"SSND" => {
                    if size < 8 || body + 8 > file_len {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "AIFF SSND chunk is invalid",
                        );
                    }
                    let h: [u8; 8] = read_exact_arr(&mut r)?;
                    let offset = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
                    let start = body + 8 + offset;
                    let end = (body + size).min(file_len);
                    if start > end {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "AIFF SSND offset is invalid",
                        );
                    }
                    ssnd = Some((start, end - start));
                }
                _ => {}
            }
            pos = body + size + (size & 1);
        }
        let (Some((ch, frames, bits, rate, comp)), Some((start, len))) = (comm, ssnd) else {
            return format_err(
                FormatErrorKind::Malformed,
                "AIFF file has no COMM or SSND chunk",
            );
        };
        if !(1..=6).contains(&ch) {
            return unsupported(
                UnsupportedKind::Channels,
                format!("AIFF channel count {ch} is not 1..6"),
            );
        }
        let enc = match (&comp, bits) {
            (b"fl32" | b"FL32", 32) => Enc::F32,
            (b"fl64" | b"FL64", 64) => Enc::F64,
            (b"NONE" | b"twos", 1..=32) => Enc::Be(u32::from(bits)),
            (b"sowt", 1..=32) => Enc::Le(u32::from(bits)),
            _ => {
                return unsupported(
                    UnsupportedKind::Encoding,
                    format!(
                        "AIFF compression {:?} with {bits} bits",
                        String::from_utf8_lossy(&comp)
                    ),
                )
            }
        };
        let frame_bytes = enc.width() as u64 * u64::from(ch);
        let present = len / frame_bytes;
        // A declared count of 0 means "as many as the chunk holds"; a larger one is cut to
        // what is there.
        let frames = if frames == 0 {
            present
        } else {
            frames.min(present)
        };
        seek_to(&mut r, start)?;
        Ok(AiffReader {
            r,
            info: PcmInfo {
                channels: ch,
                sample_rate: rate.round().min(f64::from(u32::MAX)) as u32,
                frames,
            },
            enc,
            remaining: frames,
            buf: Vec::new(),
        })
    }
}

impl<R: Read + Seek> PcmRead for AiffReader<R> {
    fn info(&self) -> PcmInfo {
        self.info
    }

    fn read_frames(&mut self, max_frames: usize, out: &mut [Vec<f64>]) -> Result<usize> {
        let ch = usize::from(self.info.channels);
        if out.len() != ch {
            return Err(crate::Error::invalid(
                ArgumentKind::Buffer,
                "output channel count mismatch",
            ));
        }
        let n = (max_frames.clamp(1, MAX_CHUNK) as u64).min(self.remaining) as usize;
        if n == 0 {
            return Ok(0);
        }
        let w = self.enc.width();
        self.buf.resize(n * ch * w, 0);
        self.r.read_exact(&mut self.buf)?;
        for frame in self.buf.chunks_exact(ch * w) {
            for (c, o) in out.iter_mut().enumerate() {
                o.push(self.enc.sample(&frame[c * w..(c + 1) * w]));
            }
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

/// AIFF writer: plain AIFF, 16, 24 or 32-bit big-endian integers. Writes placeholder sizes,
/// then patches them in [`AiffWriter::finish`].
#[derive(Debug)]
pub struct AiffWriter<W: Write + Seek> {
    w: W,
    bytes: usize,
    channels: u16,
    data_len: u64,
    finished: bool,
}

/// Bytes before the first sample: `FORM` header, `COMM` chunk, `SSND` header.
const HEADER_LEN: u64 = 12 + 26 + 16;

impl<W: Write + Seek> AiffWriter<W> {
    /// Starts an AIFF file of `bits` (16, 24 or 32) bits, `channels` channels (1..=6).
    pub fn new(mut w: W, bits: u32, channels: u16, rate: u32) -> Result<Self> {
        if !matches!(bits, 16 | 24 | 32) {
            return Err(crate::Error::invalid(
                ArgumentKind::Buffer,
                "AIFF writer: 16, 24 or 32 bits",
            ));
        }
        if !(1..=6).contains(&channels) || rate == 0 {
            return Err(crate::Error::invalid(
                ArgumentKind::Channels,
                "AIFF writer: 1..6 channels, rate > 0",
            ));
        }
        let mut h = Vec::with_capacity(HEADER_LEN as usize);
        h.extend_from_slice(b"FORM");
        h.extend_from_slice(&0u32.to_be_bytes());
        h.extend_from_slice(b"AIFFCOMM");
        h.extend_from_slice(&18u32.to_be_bytes());
        h.extend_from_slice(&channels.to_be_bytes());
        h.extend_from_slice(&0u32.to_be_bytes());
        h.extend_from_slice(&(bits as u16).to_be_bytes());
        h.extend_from_slice(&ext80_from_rate(rate));
        h.extend_from_slice(b"SSND");
        h.extend_from_slice(&8u32.to_be_bytes());
        h.extend_from_slice(&[0u8; 8]);
        w.write_all(&h)?;
        Ok(AiffWriter {
            w,
            bytes: (bits / 8) as usize,
            channels,
            data_len: 0,
            finished: false,
        })
    }

    /// Appends interleaved samples of the file's width, big endian. Fails, writing nothing,
    /// if the file would pass the 4 GiB limit of the format.
    pub fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        let data_len = self.data_len + bytes.len() as u64;
        if HEADER_LEN - 8 + data_len + (data_len & 1) > u64::from(u32::MAX) {
            return unsupported(UnsupportedKind::OutputSize, "AIFF output over 4 GiB");
        }
        self.w.write_all(bytes)?;
        self.data_len = data_len;
        Ok(())
    }

    /// Appends interleaved samples given as integers of the file's bit depth.
    pub fn write_samples(&mut self, samples: &[i32]) -> Result<()> {
        let mut out = Vec::with_capacity(samples.len() * self.bytes);
        for v in samples {
            out.extend_from_slice(&v.to_be_bytes()[4 - self.bytes..]);
        }
        self.write_raw(&out)
    }

    /// Writes the pad byte and patches the sizes and the frame count.
    pub fn finish(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        let pad = self.data_len & 1;
        if pad == 1 {
            self.w.write_all(&[0])?;
        }
        let frames = self.data_len / (self.bytes as u64 * u64::from(self.channels));
        let form = HEADER_LEN - 8 + self.data_len + pad;
        self.w.seek(SeekFrom::Start(4))?;
        self.w.write_all(&(form as u32).to_be_bytes())?;
        self.w.seek(SeekFrom::Start(22))?;
        self.w.write_all(&(frames as u32).to_be_bytes())?;
        self.w.seek(SeekFrom::Start(42))?;
        self.w
            .write_all(&((8 + self.data_len) as u32).to_be_bytes())?;
        self.w.seek(SeekFrom::End(0))?;
        self.w.flush()?;
        self.finished = true;
        Ok(())
    }

    /// Returns the inner writer (after [`AiffWriter::finish`]).
    pub fn into_inner(self) -> W {
        self.w
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn ext80_known_values() {
        // 44100 = 0x400E AC44 0000 0000 0000 (the AIFF specification's own example).
        assert_eq!(
            ext80_from_rate(44100),
            [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]
        );
        for r in [1u32, 8000, 44100, 88200, 176_400, 352_800, u32::MAX] {
            assert_eq!(ext80_to_f64(&ext80_from_rate(r)), Some(f64::from(r)));
        }
        assert_eq!(ext80_to_f64(&[0x7F, 0xFF, 0x80, 0, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn write_then_read() {
        for bits in [16u32, 24, 32] {
            let mut w = AiffWriter::new(Cursor::new(Vec::new()), bits, 2, 176_400).unwrap();
            let max = (1i64 << (bits - 1)) - 1;
            let s: Vec<i32> = (0..11)
                .map(|i| ((i * 7919 - 40000) as i64 % max) as i32)
                .collect();
            w.write_samples(&s).unwrap();
            w.finish().unwrap();
            let bytes = w.into_inner().into_inner();
            assert_eq!(bytes.len() % 2, 0);
            let mut r = AiffReader::new(Cursor::new(bytes)).unwrap();
            assert_eq!(
                r.info(),
                PcmInfo {
                    channels: 2,
                    sample_rate: 176_400,
                    frames: 5
                }
            );
            let mut out = vec![Vec::new(), Vec::new()];
            assert_eq!(r.read_frames(100, &mut out).unwrap(), 5);
            let scale = (1i64 << (bits - 1)) as f64;
            for i in 0..5 {
                assert_eq!(out[0][i], f64::from(s[2 * i]) / scale);
                assert_eq!(out[1][i], f64::from(s[2 * i + 1]) / scale);
            }
        }
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(AiffReader::new(Cursor::new(b"FORM".to_vec())).is_err());
        assert!(AiffReader::new(Cursor::new(vec![0u8; 100])).is_err());
    }
}
