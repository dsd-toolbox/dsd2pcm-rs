//! The native FLAC stream around the frames of `rusty_flac`: the stream header with
//! STREAMINFO, the Vorbis comments and the pictures, the frames as they are encoded, and at the end the
//! final STREAMINFO written over the first one.

use rusty_flac::{EncodeError, EncodedFrame, FrameDecoder, StreamInfo};
use std::collections::VecDeque;
use std::io::{self, Seek, SeekFrom, Write};

/// The vendor string of the Vorbis comment block: the encoder and the version that the
/// manifest pins, as the FLAC format asks (it names the library, not the program).
const VENDOR: &str = "rusty_flac 0.7.1";
/// Samples per channel in every frame but the last.
const BLOCK: u32 = 4096;
/// Where STREAMINFO's 34 bytes start, from the start of the stream: `fLaC` and a block header.
const INFO_AT: u64 = 8;

/// What the encoder stopped on.
#[derive(Debug)]
pub(super) enum Failure {
    /// The output failed.
    Io(io::Error),
    /// `rusty_flac` refused what it was given.
    Encoder(EncodeError),
    /// Verify mode: a frame does not decode to the samples it was made from.
    Verify,
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Failure::Io(e)
    }
}

/// Settings of one encoder, all checked by the caller.
pub(super) struct Config<'a> {
    pub bits: u32,
    pub channels: u32,
    pub rate: u32,
    pub compression: u32,
    pub verify: bool,
    /// `KEY=value` entries, in order.
    pub comments: &'a [Vec<u8>],
    /// The bodies of the PICTURE blocks, in order.
    pub pictures: &'a [Vec<u8>],
}

/// Verify mode: the samples given and not yet compared, one queue for each channel.
struct Verify {
    dec: FrameDecoder,
    want: Vec<VecDeque<i32>>,
    got: Vec<Vec<i32>>,
}

impl Verify {
    fn keep(&mut self, interleaved: &[i32]) {
        let ch = self.want.len();
        for (c, q) in self.want.iter_mut().enumerate() {
            q.extend(interleaved[c..].iter().step_by(ch));
        }
    }

    fn check(&mut self, frame: &EncodedFrame) -> Result<(), Failure> {
        self.got.iter_mut().for_each(Vec::clear);
        let n = frame.samples as usize;
        let ok = match self.dec.decode_frame(&frame.data, &mut self.got) {
            Ok((block, len)) => block == n && len == frame.data.len(),
            Err(_) => false,
        };
        let same = self.want.iter_mut().zip(&self.got).all(|(want, got)| {
            got.len() == n && want.len() >= n && want.drain(..n).eq(got.iter().copied())
        });
        if ok && same {
            Ok(())
        } else {
            Err(Failure::Verify)
        }
    }
}

/// A FLAC stream encoder writing to `W`.
pub(super) struct Encoder<W: Write + Seek> {
    /// `None` once the stream is finished or has failed.
    enc: Option<rusty_flac::Encoder>,
    verify: Option<Verify>,
    w: W,
    /// Where the stream starts in `w`.
    start: u64,
}

/// A metadata block header: type, whether it is the last block, and the length of its body.
fn block_header(kind: u8, last: bool, len: usize) -> [u8; 4] {
    let n = u32::try_from(len).unwrap_or(u32::MAX).to_be_bytes();
    [kind | if last { 0x80 } else { 0 }, n[1], n[2], n[3]]
}

/// The body of a VORBIS_COMMENT block: little-endian lengths, the vendor string first.
fn vorbis_comment(comments: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    let mut put = |s: &[u8]| {
        b.extend_from_slice(&(s.len() as u32).to_le_bytes());
        b.extend_from_slice(s);
    };
    put(VENDOR.as_bytes());
    let vendor = 4 + VENDOR.len();
    comments.iter().for_each(|c| put(c));
    let count = (comments.len() as u32).to_le_bytes();
    b.splice(vendor..vendor, count);
    b
}

impl<W: Write + Seek> Encoder<W> {
    /// Writes the stream header to `w` at once, with the totals unknown.
    pub(super) fn new(mut w: W, cfg: &Config<'_>) -> Result<Self, Failure> {
        let mut enc =
            rusty_flac::Encoder::new(cfg.rate, cfg.channels, cfg.bits).map_err(Failure::Encoder)?;
        enc.set_block_size(BLOCK).map_err(Failure::Encoder)?;
        enc.set_compression_level(cfg.compression);
        let info = enc.stream_info_placeholder();
        let comment = vorbis_comment(cfg.comments);
        let mut head = Vec::with_capacity(50 + comment.len());
        head.extend_from_slice(b"fLaC");
        head.extend_from_slice(&block_header(0, false, 34));
        head.extend_from_slice(&info.to_bytes());
        head.extend_from_slice(&block_header(4, cfg.pictures.is_empty(), comment.len()));
        head.extend_from_slice(&comment);
        let start = w.stream_position()?;
        w.write_all(&head)?;
        for (i, p) in cfg.pictures.iter().enumerate() {
            w.write_all(&block_header(6, i + 1 == cfg.pictures.len(), p.len()))?;
            w.write_all(p)?;
        }
        let ch = cfg.channels as usize;
        let verify = if cfg.verify {
            Some(Verify {
                dec: FrameDecoder::new(info).map_err(|_| Failure::Verify)?,
                want: vec![VecDeque::new(); ch],
                got: vec![Vec::new(); ch],
            })
        } else {
            None
        };
        Ok(Encoder {
            enc: Some(enc),
            verify,
            w,
            start,
        })
    }

    fn write(&mut self, frames: &[EncodedFrame]) -> Result<(), Failure> {
        for f in frames {
            if let Some(v) = &mut self.verify {
                v.check(f)?;
            }
            self.w.write_all(&f.data)?;
        }
        Ok(())
    }

    /// Encodes interleaved samples, whole frames, each within the bit depth. After a failure
    /// the stream is broken: every later call fails too.
    pub(super) fn process(&mut self, interleaved: &[i32]) -> Result<(), Failure> {
        let mut enc = self.enc.take().ok_or_else(broken)?;
        enc.push_interleaved(interleaved)
            .map_err(Failure::Encoder)?;
        if let Some(v) = &mut self.verify {
            v.keep(interleaved);
        }
        let frames = enc.take_frames();
        self.write(&frames)?;
        self.enc = Some(enc);
        Ok(())
    }

    /// Encodes the rest and writes the final STREAMINFO (total, MD5, frame sizes).
    pub(super) fn finish(&mut self) -> Result<(), Failure> {
        let enc = self.enc.take().ok_or_else(broken)?;
        let (frames, info): (_, StreamInfo) = enc.finish_frames();
        self.write(&frames)?;
        let end = self.w.stream_position()?;
        self.w.seek(SeekFrom::Start(self.start + INFO_AT))?;
        self.w.write_all(&info.to_bytes())?;
        self.w.seek(SeekFrom::Start(end))?;
        Ok(())
    }

    pub(super) fn writer_mut(&mut self) -> &mut W {
        &mut self.w
    }

    pub(super) fn into_writer(self) -> W {
        self.w
    }
}

fn broken() -> Failure {
    Failure::Io(io::Error::other(
        "the FLAC stream failed before or is finished",
    ))
}

/// Encodes `stereo` in verify mode, but keeps one sample that is off by one, as a faulty frame
/// would look: whether the check reports it.
#[cfg(all(test, feature = "flac"))]
pub(super) fn planted_fault_is_found(stereo: &[i32]) -> bool {
    let cfg = Config {
        bits: 24,
        channels: 2,
        rate: 88_200,
        compression: 8,
        verify: true,
        comments: &[],
        pictures: &[],
    };
    let mut e = Encoder::new(io::Cursor::new(Vec::new()), &cfg).unwrap();
    e.process(&stereo[..200]).unwrap();
    e.verify.as_mut().unwrap().want[1][50] ^= 1;
    let r = e.process(&stereo[200..]).and_then(|()| e.finish());
    matches!(r, Err(Failure::Verify)) && e.finish().is_err()
}
