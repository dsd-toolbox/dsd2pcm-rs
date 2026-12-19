//! Random-access reading of DSF and DSDIFF files: any range of one channel, without reading
//! or holding the rest.
//!
//! [`DsdFile::open`] parses the headers with the readers of [`crate::dsf`] and
//! [`crate::dff`] (so it accepts and refuses the same files), then [`DsdFile::read_range`]
//! and [`DsdFile::bits`] seek to what they need. Memory is bounded by the range asked for
//! (and, for DSDIFF, `channels` times it, read in pieces of [`PIECE`] bytes per channel).

use crate::dff::DffReader;
use crate::dsf::{DsfReader, IDLE};
use crate::error::{ArgumentKind, Error, FormatErrorKind, Result};
use crate::io::{DsdInfo, DsdRead};
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

/// Bytes per channel read at a time for a range.
pub const PIECE: usize = 1 << 20;

/// The container of a [`DsdFile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    /// DSF: blocks per channel, least significant bit first on disk.
    Dsf,
    /// DSDIFF, uncompressed: one byte per channel in turn, most significant bit first.
    Dff,
}

/// A DSF or DSDIFF file open for reading in ranges.
#[derive(Debug)]
pub struct DsdFile<R> {
    r: R,
    kind: Kind,
    info: DsdInfo,
    data_start: u64,
    block: usize,
    lsb_first: bool,
    channel_type: Option<u32>,
    channel_mask: Option<u32>,
    metadata: Option<Vec<u8>>,
}

impl<R: Read + Seek> DsdFile<R> {
    /// Opens a DSF or DSDIFF file, recognised by its first four bytes.
    pub fn open(mut r: R) -> Result<Self> {
        let mut magic = [0u8; 4];
        r.seek(SeekFrom::Start(0))?;
        r.read_exact(&mut magic)?;
        r.seek(SeekFrom::Start(0))?;
        match &magic {
            b"DSD " => {
                let rd = DsfReader::new(r)?;
                let (data_start, block, lsb_first) = rd.layout();
                let (info, channel_type, channel_mask) =
                    (rd.info(), rd.channel_type(), rd.channel_mask());
                let (r, metadata) = rd.into_parts();
                Ok(DsdFile {
                    r,
                    kind: Kind::Dsf,
                    info,
                    data_start,
                    block,
                    lsb_first,
                    channel_type,
                    channel_mask,
                    metadata,
                })
            }
            b"FRM8" => {
                let rd = DffReader::new(r)?;
                let (info, channel_mask, data_start) =
                    (rd.info(), rd.channel_mask(), rd.data_start());
                Ok(DsdFile {
                    r: rd.into_inner(),
                    kind: Kind::Dff,
                    info,
                    data_start,
                    block: 0,
                    lsb_first: false,
                    channel_type: None,
                    channel_mask,
                    metadata: None,
                })
            }
            _ => Err(Error::format(
                FormatErrorKind::NotRecognised,
                "not a DSF or DFF file",
            )),
        }
    }

    /// The container.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Channels, rate and samples per channel.
    pub fn info(&self) -> DsdInfo {
        self.info
    }

    /// The DSF channel type the file declares (`None` for DSDIFF).
    pub fn channel_type(&self) -> Option<u32> {
        self.channel_type
    }

    /// The channel mask the file declares, as [`DsdRead::channel_mask`].
    pub fn channel_mask(&self) -> Option<u32> {
        self.channel_mask
    }

    /// The raw metadata block (a DSF's ID3v2 tag), if there is one and it was loaded.
    pub fn metadata(&self) -> Option<&[u8]> {
        self.metadata.as_deref()
    }

    /// Bytes per channel: the samples, rounded up to whole bytes.
    pub fn bytes_per_channel(&self) -> u64 {
        self.info.samples.div_ceil(8)
    }

    /// Appends bytes `range` (per channel, most significant bit first, 1 = +1) of channel
    /// `ch` to `out`. The bits of the last byte past [`DsdInfo::samples`] read as the idle
    /// pattern, as from the sequential readers. A range past the end of the audio, an
    /// inverted one or a channel that does not exist is [`Error::InvalidArgument`] and
    /// appends nothing.
    pub fn read_range(&mut self, ch: usize, range: Range<u64>, out: &mut Vec<u8>) -> Result<()> {
        let total = self.bytes_per_channel();
        if ch >= usize::from(self.info.channels) || range.start > range.end || range.end > total {
            return Err(Error::invalid(
                ArgumentKind::Buffer,
                "range or channel outside the file",
            ));
        }
        let first = out.len();
        let chs = usize::from(self.info.channels);
        let mut at = range.start;
        let mut piece = Vec::new();
        while at < range.end {
            let n = (range.end - at).min(PIECE as u64) as usize;
            match self.kind {
                Kind::Dsf => {
                    // At most up to the end of the block.
                    let block = self.block as u64;
                    let within = at % block;
                    let n = n.min((block - within) as usize);
                    let off =
                        self.data_start + ((at / block) * chs as u64 + ch as u64) * block + within;
                    self.r.seek(SeekFrom::Start(off))?;
                    let start = out.len();
                    out.resize(start + n, 0);
                    self.r.read_exact(&mut out[start..])?;
                    if self.lsb_first {
                        out[start..].iter_mut().for_each(|b| *b = b.reverse_bits());
                    }
                    at += n as u64;
                }
                Kind::Dff => {
                    self.r
                        .seek(SeekFrom::Start(self.data_start + at * chs as u64))?;
                    piece.resize(n * chs, 0);
                    self.r.read_exact(&mut piece)?;
                    out.extend(piece.iter().skip(ch).step_by(chs));
                    at += n as u64;
                }
            }
        }
        // Padding bits of the final byte.
        let pad = (total * 8 - self.info.samples) as u32;
        if range.end == total && range.end > range.start && pad > 0 {
            let mask = ((1u16 << pad) - 1) as u8;
            if let Some(last) = out[first..].last_mut() {
                *last = (*last & !mask) | (IDLE & mask);
            }
        }
        Ok(())
    }

    /// Samples `range` of channel `ch` as +1 and -1. Positions outside the audio read as 0
    /// (silence is neither +1 nor -1), so any range is valid; a channel that does not exist
    /// is [`Error::InvalidArgument`].
    pub fn bits(&mut self, ch: usize, range: Range<u64>) -> Result<Vec<i8>> {
        if ch >= usize::from(self.info.channels) {
            return Err(Error::invalid(
                ArgumentKind::Channels,
                "channel outside the file",
            ));
        }
        let len = range.end.saturating_sub(range.start);
        let len = usize::try_from(len)
            .map_err(|_| Error::invalid(ArgumentKind::Buffer, "range too long"))?;
        let mut out = vec![0i8; len];
        let (lo, hi) = (range.start, range.end.min(self.info.samples));
        if hi <= lo {
            return Ok(out);
        }
        let (b0, b1) = (lo / 8, hi.div_ceil(8));
        let mut raw = Vec::new();
        self.read_range(ch, b0..b1, &mut raw)?;
        for i in lo..hi {
            let byte = raw[(i / 8 - b0) as usize];
            let bit = (byte >> (7 - i % 8)) & 1;
            out[(i - range.start) as usize] = bit as i8 * 2 - 1;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dff::DffWriter;
    use crate::dsf::DsfWriter;
    use crate::io::DsdWrite;
    use std::io::Cursor;

    fn material(ch: usize, n: usize) -> Vec<Vec<u8>> {
        (0..ch)
            .map(|c| (0..n).map(|i| (i * 31 + c * 7 + i / 5) as u8).collect())
            .collect()
    }

    /// Sequential and ranged reads agree on every channel, for both containers.
    #[test]
    fn ranges_equal_sequential_reads() {
        for ch in [1usize, 2, 6] {
            let m = material(ch, 9000);
            let samples = 9000 * 8 - 3;
            let mut dsf =
                DsfWriter::new(Cursor::new(Vec::new()), ch as u16, 2_822_400, None).unwrap();
            dsf.write_bytes(&m).unwrap();
            dsf.finish(samples).unwrap();
            let mut dff = DffWriter::new(Cursor::new(Vec::new()), ch as u16, 2_822_400).unwrap();
            dff.write_bytes(&m).unwrap();
            dff.finish(samples).unwrap();
            for bytes in [dsf.into_inner().into_inner(), dff.into_inner().into_inner()] {
                let mut seq = vec![Vec::new(); ch];
                let mut rd: Box<dyn DsdRead> = if bytes[0] == b'D' {
                    Box::new(DsfReader::new(Cursor::new(bytes.clone())).unwrap())
                } else {
                    Box::new(DffReader::new(Cursor::new(bytes.clone())).unwrap())
                };
                while rd.read_bytes(3000, &mut seq).unwrap() > 0 {}
                let mut f = DsdFile::open(Cursor::new(bytes)).unwrap();
                assert_eq!(f.info(), rd.info());
                for (c, want) in seq.iter().enumerate() {
                    for r in [0..9000u64, 4090..4100, 8191..8193, 8999..9000, 5..5, 0..1] {
                        let mut got = Vec::new();
                        f.read_range(c, r.clone(), &mut got).unwrap();
                        assert_eq!(got, want[r.start as usize..r.end as usize], "ch {c} {r:?}");
                    }
                }
                // Bits: outside the audio reads 0, inside are +-1 in MSB order.
                let b = f.bits(0, 5..20).unwrap();
                for (k, v) in b.iter().enumerate() {
                    let i = 5 + k;
                    assert_eq!(*v, ((seq[0][i / 8] >> (7 - i % 8)) & 1) as i8 * 2 - 1);
                }
                let end = f.info().samples;
                let tail = f.bits(0, end..end + 4).unwrap();
                assert_eq!(tail, [0, 0, 0, 0]);
                assert!(f.read_range(0, 0..9001, &mut Vec::new()).is_err());
                assert!(f.read_range(ch, 0..1, &mut Vec::new()).is_err());
            }
        }
    }
}
