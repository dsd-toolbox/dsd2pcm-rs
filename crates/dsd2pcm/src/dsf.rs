//! DSF (DSD Stream File) reader and writer.
//!
//! Layout (Sony "DSF File Format Specification" v1.01): a 28-byte `DSD ` chunk, a 52-byte
//! `fmt ` chunk, a `data` chunk of per-channel blocks (4096 bytes each, channel 0's block,
//! channel 1's block, ...), then an optional ID3v2 tag pointed to by the `DSD ` chunk. All
//! integers are little-endian and sizes are 64-bit. With 1 bit per sample the earliest
//! sample is the least significant bit of each byte.

use crate::error::{
    format_err, unsupported, ArgumentKind, FormatErrorKind, Result, UnsupportedKind,
};
use crate::io::{
    check_dsd_rate, le_u32, le_u64, push_gap, read_exact_arr, seek_to, skip, DsdInfo, DsdRead,
    DsdWrite, Gap, GapReason,
};
use std::io::{Read, Seek, SeekFrom, Write};

/// Block size per channel that this writer uses (the only value the specification allows).
pub const BLOCK_SIZE: usize = 4096;
/// Largest metadata block carried over from the input. A larger one is not loaded (it would
/// cost that much memory for any file): the audio still reads, [`DsdRead::metadata`] is
/// `None` and [`DsfReader::skipped_metadata_len`] gives its size.
pub const MAX_METADATA: u64 = 16 << 20;
/// DSD idle (silence) pattern, MSB-first.
pub(crate) const IDLE: u8 = 0x69;
/// Largest block size accepted from a reader.
const MAX_BLOCK: u32 = 1 << 20;

/// DSF reader over any seekable byte source.
///
/// When the sample count is not a multiple of 8, the bits of the last byte past
/// [`DsdInfo::samples`] are padding; the reader delivers them as the bits of the idle
/// pattern `0x69` at those positions, whatever the file holds, so the padding converts
/// as silence.
///
/// [`DsfReader::new_salvage`] opens a damaged file for salvage mode: see there.
#[derive(Debug)]
pub struct DsfReader<R> {
    r: R,
    info: DsdInfo,
    block: usize,
    lsb_first: bool,
    channel_type: u32,
    /// Bytes per channel still to deliver.
    remaining: u64,
    metadata: Option<Vec<u8>>,
    skipped_metadata: Option<u64>,
    buf: Vec<u8>,
    salvage: bool,
    gaps: Vec<Gap>,
    /// File offset of the next block group to read.
    pos: u64,
    /// Samples per channel delivered so far, for gap positions.
    done: u64,
}

impl<R> DsfReader<R> {
    /// Where the audio starts, the block size and the bit order, for [`crate::file::DsdFile`].
    pub(crate) fn layout(&self) -> (u64, usize, bool) {
        (self.pos, self.block, self.lsb_first)
    }

    /// The reader's source and its loaded metadata block.
    pub(crate) fn into_parts(self) -> (R, Option<Vec<u8>>) {
        (self.r, self.metadata)
    }
}

impl<R: Read + Seek> DsfReader<R> {
    /// The size of the file's metadata block (ID3v2 tag) when it was not loaded because it
    /// is larger than [`MAX_METADATA`]; `None` when it was loaded or there is none.
    pub fn skipped_metadata_len(&self) -> Option<u64> {
        self.skipped_metadata
    }

    /// Parses the headers and positions the reader at the first audio block.
    pub fn new(r: R) -> Result<Self> {
        Self::open(r, false)
    }

    /// Like [`DsfReader::new`], for salvage mode: damage the headers can survive does not
    /// refuse the file.
    ///
    /// - A file that ends before the audio its headers declare is read up to its last
    ///   complete block group ([`DsdInfo::samples`] is what is there); the missing end is
    ///   reported as a [`GapReason::Truncated`] gap. The file must hold at least one group.
    /// - A block group that cannot be read (an I/O error) is delivered as the idle pattern,
    ///   silence of the same length, and reported as a [`GapReason::Unreadable`] gap.
    ///
    /// The headers themselves (`DSD `, `fmt `, `data`) must still be intact. The gaps are
    /// available from [`DsdRead::gaps`]; there are at most [`crate::io::MAX_GAPS`], more is
    /// an error. The limits on chunk sizes and memory are those of [`DsfReader::new`].
    pub fn new_salvage(r: R) -> Result<Self> {
        Self::open(r, true)
    }

    fn open(mut r: R, salvage: bool) -> Result<Self> {
        let file_len = r.seek(SeekFrom::End(0))?;
        r.seek(SeekFrom::Start(0))?;
        let hdr: [u8; 28] = read_exact_arr(&mut r)?;
        if &hdr[0..4] != b"DSD " {
            return format_err(
                FormatErrorKind::NotRecognised,
                "not a DSF file (no 'DSD ' chunk)",
            );
        }
        if le_u64(&hdr, 4) != 28 {
            return format_err(
                FormatErrorKind::Malformed,
                "DSF 'DSD ' chunk size is not 28",
            );
        }
        let meta_ptr = le_u64(&hdr, 20);

        let fmt: [u8; 12] = read_exact_arr(&mut r)?;
        if &fmt[0..4] != b"fmt " {
            return format_err(FormatErrorKind::Malformed, "DSF 'fmt ' chunk missing");
        }
        let fmt_size = le_u64(&fmt, 4);
        if !(52..=4096).contains(&fmt_size) {
            return format_err(
                FormatErrorKind::Malformed,
                format!("DSF 'fmt ' chunk size {fmt_size} is invalid"),
            );
        }
        let body: [u8; 40] = read_exact_arr(&mut r)?;
        skip(&mut r, fmt_size - 52)?;
        let version = le_u32(&body, 0);
        let format_id = le_u32(&body, 4);
        let channel_type = le_u32(&body, 8);
        let channels = le_u32(&body, 12);
        let rate = le_u32(&body, 16);
        let bits = le_u32(&body, 20);
        let samples = le_u64(&body, 24);
        let block = le_u32(&body, 32);
        if version != 1 {
            return unsupported(
                UnsupportedKind::Version,
                format!("DSF format version {version}"),
            );
        }
        if format_id != 0 {
            return unsupported(
                UnsupportedKind::Version,
                format!("DSF format id {format_id} (only raw DSD is defined)"),
            );
        }
        if !(1..=6).contains(&channels) {
            return format_err(
                FormatErrorKind::Malformed,
                format!("DSF channel count {channels} is not 1..6"),
            );
        }
        check_dsd_rate(rate)?;
        let lsb_first = match bits {
            1 => true,
            8 => false,
            _ => {
                return format_err(
                    FormatErrorKind::Malformed,
                    format!("DSF bits per sample {bits} is not 1 or 8"),
                )
            }
        };
        if block == 0 || block > MAX_BLOCK {
            return format_err(
                FormatErrorKind::Malformed,
                format!("DSF block size {block} is invalid"),
            );
        }

        let data: [u8; 12] = read_exact_arr(&mut r)?;
        if &data[0..4] != b"data" {
            return format_err(FormatErrorKind::Malformed, "DSF 'data' chunk missing");
        }
        let data_size = le_u64(&data, 4);
        if data_size < 12 {
            return format_err(
                FormatErrorKind::Malformed,
                "DSF 'data' chunk size is too small",
            );
        }
        let mut data_len = data_size - 12;
        let data_start = r.stream_position()?;
        if data_start
            .checked_add(data_len)
            .is_none_or(|end| end > file_len)
        {
            if !salvage {
                return format_err(
                    FormatErrorKind::Truncated,
                    "DSF 'data' chunk runs past the end of the file",
                );
            }
            data_len = file_len.saturating_sub(data_start);
        }
        let mut samples = samples;
        let mut gaps = Vec::new();
        let mut bytes_per_ch = samples.div_ceil(8);
        let blocks = bytes_per_ch.div_ceil(u64::from(block));
        let needed = blocks
            .checked_mul(u64::from(block))
            .and_then(|v| v.checked_mul(u64::from(channels)));
        match needed {
            Some(n) if n <= data_len => {}
            _ if salvage => {
                // Keep the block groups that are complete.
                let group = u64::from(block) * u64::from(channels);
                let have = data_len / group;
                if have == 0 {
                    return format_err(
                        FormatErrorKind::Truncated,
                        "DSF file holds no complete block of audio",
                    );
                }
                let kept = (have * u64::from(block) * 8).min(samples);
                gaps.push(Gap::new(kept, samples - kept, GapReason::Truncated));
                samples = kept;
                bytes_per_ch = samples.div_ceil(8);
            }
            _ => {
                return format_err(
                    FormatErrorKind::Truncated,
                    "DSF sample count exceeds the audio data present",
                )
            }
        }

        let mut skipped_metadata = None;
        let metadata = if meta_ptr != 0 && meta_ptr >= data_start + data_len && meta_ptr < file_len
        {
            let len = file_len - meta_ptr;
            if len <= MAX_METADATA {
                seek_to(&mut r, meta_ptr)?;
                let mut m = vec![0u8; len as usize];
                r.read_exact(&mut m)?;
                seek_to(&mut r, data_start)?;
                Some(m)
            } else {
                skipped_metadata = Some(len);
                None
            }
        } else {
            None
        };

        Ok(DsfReader {
            r,
            info: DsdInfo {
                channels: channels as u16,
                sample_rate: rate,
                samples,
            },
            block: block as usize,
            lsb_first,
            channel_type,
            remaining: bytes_per_ch,
            metadata,
            skipped_metadata,
            buf: Vec::new(),
            salvage,
            gaps,
            pos: data_start,
            done: 0,
        })
    }
}

impl<R: Read + Seek> DsfReader<R> {
    /// Salvage mode: fills `self.buf` with `groups` block groups, trying all at once and
    /// then group by group when that fails; a group that cannot be read becomes the idle
    /// pattern and a gap. `deliver` is the bytes per channel this call delivers.
    fn read_groups(&mut self, groups: usize, deliver: usize) -> Result<()> {
        let size = self.block * usize::from(self.info.channels);
        let start = self.pos;
        self.pos += self.buf.len() as u64;
        if seek_to_abs(&mut self.r, start)
            .and_then(|()| self.r.read_exact(&mut self.buf).map_err(Into::into))
            .is_ok()
        {
            return Ok(());
        }
        for g in 0..groups {
            let at = start + (g * size) as u64;
            let part = &mut self.buf[g * size..(g + 1) * size];
            if seek_to_abs(&mut self.r, at)
                .and_then(|()| self.r.read_exact(part).map_err(Into::into))
                .is_err()
            {
                // Bytes (per channel) of this group the call delivers, and so the gap.
                let n = deliver.saturating_sub(g * self.block).min(self.block) as u64;
                let pos = (self.done + (g * self.block) as u64) * 8;
                let len = (n * 8).min(self.info.samples.saturating_sub(pos));
                push_gap(&mut self.gaps, Gap::new(pos, len, GapReason::Unreadable))?;
                // The idle pattern, in the file's bit order.
                let idle = if self.lsb_first {
                    IDLE.reverse_bits()
                } else {
                    IDLE
                };
                part.fill(idle);
            }
        }
        Ok(())
    }
}

/// Seeks to byte `at` of the stream, from its start.
fn seek_to_abs<R: Seek>(r: &mut R, at: u64) -> Result<()> {
    r.seek(SeekFrom::Start(at))?;
    Ok(())
}

impl<R: Read + Seek> DsdRead for DsfReader<R> {
    fn info(&self) -> DsdInfo {
        self.info
    }

    fn read_bytes(&mut self, max_bytes: usize, out: &mut [Vec<u8>]) -> Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        let ch = usize::from(self.info.channels);
        if out.len() != ch {
            return Err(crate::Error::invalid(
                ArgumentKind::Buffer,
                "output channel count mismatch",
            ));
        }
        let groups = (max_bytes.min(crate::io::MAX_CHUNK) / self.block).max(1);
        let groups = groups.min(self.remaining.div_ceil(self.block as u64) as usize);
        let total = groups * self.block * ch;
        self.buf.resize(total, 0);
        let deliver = ((groups * self.block) as u64).min(self.remaining) as usize;
        if self.salvage {
            self.read_groups(groups, deliver)?;
        } else {
            self.r.read_exact(&mut self.buf)?;
        }
        for (c, o) in out.iter_mut().enumerate() {
            o.reserve(deliver);
            let mut left = deliver;
            for g in 0..groups {
                if left == 0 {
                    break;
                }
                let start = (g * ch + c) * self.block;
                let n = left.min(self.block);
                let src = &self.buf[start..start + n];
                if self.lsb_first {
                    o.extend(src.iter().map(|b| b.reverse_bits()));
                } else {
                    o.extend_from_slice(src);
                }
                left -= n;
            }
        }
        self.remaining -= deliver as u64;
        self.done += deliver as u64;
        if self.remaining == 0 {
            // Bits past `samples` in the last byte are padding, often zeros, which decode
            // as a full-scale step. Set them to the idle pattern 0x69's bits instead.
            let pad = (self.info.samples.div_ceil(8) * 8 - self.info.samples) as u32;
            if pad > 0 {
                let mask = ((1u16 << pad) - 1) as u8;
                for o in out.iter_mut() {
                    if let Some(last) = o.last_mut() {
                        *last = (*last & !mask) | (IDLE & mask);
                    }
                }
            }
        }
        Ok(deliver)
    }

    /// Whole blocks only, never the last one, by seeking.
    fn skip_bytes(&mut self, max_bytes: u64) -> Result<u64> {
        let block = self.block as u64;
        let n = max_bytes.min(self.remaining.saturating_sub(1)) / block * block;
        let bytes = n * u64::from(self.info.channels);
        if self.salvage {
            // Every read seeks to `pos` itself.
            self.pos += bytes;
        } else {
            let at = self.r.stream_position()?;
            seek_to(&mut self.r, at + bytes)?;
        }
        self.remaining -= n;
        self.done += n;
        Ok(n)
    }

    fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    fn metadata(&self) -> Option<&[u8]> {
        self.metadata.as_deref()
    }

    fn channel_type(&self) -> Option<u32> {
        Some(self.channel_type)
    }
}

/// The channel mask of DSF channel type `channel_type` (1 to 7) for a file of `channels`
/// channels, or `None` if the type is unknown or has another number of channels. See
/// [`crate::channels`].
pub fn channel_mask_for_type(channel_type: u32, channels: u16) -> Option<u32> {
    crate::channels::mask_for_dsf_type(channel_type, channels)
}

/// The DSF channel type of a channel mask for `channels` channels: the type with exactly
/// that mask, or [`default_channel_type`] of the count when no type has it.
pub fn channel_type_for_mask(mask: u32, channels: u16) -> u32 {
    crate::channels::dsf_type_for_mask(mask, channels)
}

/// DSF channel-type code for a channel count, as the specification lists them (four
/// channels: quad, type 4; see [`crate::channels`]).
pub fn default_channel_type(channels: u16) -> u32 {
    crate::channels::count_dsf_type(channels)
}

/// DSF writer. Writes placeholder headers, then patches sizes in [`DsdWrite::finish`].
#[derive(Debug)]
pub struct DsfWriter<W: Write + Seek> {
    w: W,
    channels: usize,
    rate: u32,
    channel_type: u32,
    pending: Vec<Vec<u8>>,
    blocks: u64,
    metadata: Option<Vec<u8>>,
    finished: bool,
}

impl<W: Write + Seek> DsfWriter<W> {
    /// Starts a DSF file with `channels` channels (1..=6) at `rate` Hz.
    pub fn new(mut w: W, channels: u16, rate: u32, channel_type: Option<u32>) -> Result<Self> {
        if !(1..=6).contains(&channels) {
            return Err(crate::Error::invalid(
                ArgumentKind::Channels,
                format!("{channels} channels: 1 to 6 are supported"),
            ));
        }
        check_dsd_rate(rate)?;
        let ct = match channel_type {
            Some(t @ 1..=7) => t,
            _ => default_channel_type(channels),
        };
        w.write_all(&[0u8; 28 + 52 + 12])?;
        Ok(DsfWriter {
            w,
            channels: usize::from(channels),
            rate,
            channel_type: ct,
            pending: vec![Vec::new(); usize::from(channels)],
            blocks: 0,
            metadata: None,
            finished: false,
        })
    }

    /// Sets the channel type from a `WAVE_FORMAT_EXTENSIBLE` channel mask
    /// ([`channel_type_for_mask`]): the DSF type with that mask, or the type of the channel
    /// count when none has it (or it does not match the count). The channels must already
    /// be in the type's order, which is the order of the mask's bits.
    pub fn set_channel_mask(&mut self, mask: u32) {
        self.channel_type = channel_type_for_mask(mask, self.channels as u16);
    }

    /// Sets an ID3v2 tag to append after the audio data.
    pub fn set_metadata(&mut self, tag: Option<Vec<u8>>) {
        self.metadata = tag;
    }

    /// Returns the inner writer (after [`DsdWrite::finish`]).
    pub fn into_inner(self) -> W {
        self.w
    }

    fn flush_blocks(&mut self, pad: bool) -> Result<()> {
        // Whole blocks from `at` on; the written bytes are dropped once at the end, so that
        // writing a long buffer stays linear.
        let mut at = 0;
        let mut out = Vec::with_capacity(BLOCK_SIZE * self.channels);
        let result = loop {
            let have = self.pending[0].len() - at;
            if have == 0 || (have < BLOCK_SIZE && !pad) {
                break Ok(());
            }
            out.clear();
            for p in &self.pending {
                let n = (p.len() - at).min(BLOCK_SIZE);
                out.extend(p[at..at + n].iter().map(|b| b.reverse_bits()));
                out.resize(out.len() + (BLOCK_SIZE - n), 0);
            }
            if let Err(e) = self.w.write_all(&out) {
                break Err(e.into());
            }
            at += have.min(BLOCK_SIZE);
            self.blocks += 1;
        };
        for p in &mut self.pending {
            p.drain(..at);
        }
        result
    }
}

impl<W: Write + Seek> DsdWrite for DsfWriter<W> {
    fn write_bytes(&mut self, data: &[Vec<u8>]) -> Result<()> {
        if data.len() != self.channels || data.iter().any(|d| d.len() != data[0].len()) {
            return Err(crate::Error::invalid(
                ArgumentKind::Buffer,
                "unequal channel data",
            ));
        }
        for (p, d) in self.pending.iter_mut().zip(data) {
            p.extend_from_slice(d);
        }
        self.flush_blocks(false)
    }

    /// Pads the last block with zero bytes and patches the headers. When `samples` is not a
    /// multiple of 8, the bits of the last byte past `samples` are written as the caller
    /// gave them; set them to the idle pattern `0x69`'s bits at those positions, as
    /// [`DsfReader`] delivers them.
    fn finish(&mut self, samples: u64) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        self.flush_blocks(true)?;
        if samples.div_ceil(8) > self.blocks * BLOCK_SIZE as u64 {
            return Err(crate::Error::invalid(
                ArgumentKind::Buffer,
                "sample count exceeds data written",
            ));
        }
        let data_len = self.blocks * (BLOCK_SIZE * self.channels) as u64;
        let data_end = 92 + data_len;
        let (meta_ptr, meta_len) = match &self.metadata {
            Some(m) if !m.is_empty() => {
                self.w.write_all(m)?;
                (data_end, m.len() as u64)
            }
            _ => (0, 0),
        };
        let mut h = Vec::with_capacity(92);
        h.extend_from_slice(b"DSD ");
        h.extend_from_slice(&28u64.to_le_bytes());
        h.extend_from_slice(&(data_end + meta_len).to_le_bytes());
        h.extend_from_slice(&meta_ptr.to_le_bytes());
        h.extend_from_slice(b"fmt ");
        h.extend_from_slice(&52u64.to_le_bytes());
        h.extend_from_slice(&1u32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&self.channel_type.to_le_bytes());
        h.extend_from_slice(&(self.channels as u32).to_le_bytes());
        h.extend_from_slice(&self.rate.to_le_bytes());
        h.extend_from_slice(&1u32.to_le_bytes());
        h.extend_from_slice(&samples.to_le_bytes());
        h.extend_from_slice(&(BLOCK_SIZE as u32).to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&(12 + data_len).to_le_bytes());
        self.w.seek(SeekFrom::Start(0))?;
        self.w.write_all(&h)?;
        self.w.seek(SeekFrom::End(0))?;
        self.w.flush()?;
        self.finished = true;
        Ok(())
    }
}
