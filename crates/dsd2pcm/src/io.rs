//! Container-independent stream types and small binary helpers.
//!
//! DSD data moves between readers, the converter and writers as one byte vector per
//! channel, **MSB-first**: the earliest sample of each byte is bit 7, and a 1 bit means +1.
//! This is DSDIFF's native order; the DSF reader and writer reverse bits as needed.

use crate::error::{format_err, FormatErrorKind, Result};
use std::io::{Read, Seek};

/// Largest number of bytes per channel one `DsdRead::read_bytes` call returns (larger
/// requests are reduced), which bounds the reader's buffer.
pub const MAX_CHUNK: usize = 16 << 20;

/// Description of a DSD stream. New fields may be added in minor versions; an
/// implementation of [`DsdRead`] makes one with [`DsdInfo::new`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DsdInfo {
    /// Number of channels (1..=6).
    pub channels: u16,
    /// Sample rate in Hz (for example 2 822 400 for DSD64).
    pub sample_rate: u32,
    /// Samples (bits) per channel.
    pub samples: u64,
}

impl DsdInfo {
    /// A description of `channels` channels of `samples` samples each at `sample_rate` Hz.
    pub fn new(channels: u16, sample_rate: u32, samples: u64) -> DsdInfo {
        DsdInfo {
            channels,
            sample_rate,
            samples,
        }
    }
}

/// Why a stretch of a damaged file was replaced or dropped in salvage mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GapReason {
    /// The file ends before the audio its headers declare; the missing end is not in the
    /// output (the output ends at the last complete block).
    Truncated,
    /// The bytes could not be read; the output holds silence of the same length.
    Unreadable,
}

impl std::fmt::Display for GapReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GapReason::Truncated => "truncated",
            GapReason::Unreadable => "unreadable",
        })
    }
}

/// A damaged stretch of the input that salvage mode found: where, how long and why.
/// Positions and lengths are in DSD samples per channel (every channel is affected alike).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Gap {
    /// First affected sample. For [`GapReason::Truncated`], the end of the converted audio.
    pub position: u64,
    /// Number of affected samples.
    pub length: u64,
    /// What happened.
    pub reason: GapReason,
}

impl Gap {
    /// A gap of `length` samples at `position`.
    pub fn new(position: u64, length: u64, reason: GapReason) -> Gap {
        Gap {
            position,
            length,
            reason,
        }
    }
}

/// Most gaps salvage mode records; a file with more damaged stretches than this is refused
/// with [`crate::FormatErrorKind::LimitExceeded`], which keeps the report bounded.
pub const MAX_GAPS: usize = 65_536;

/// Smallest stretch (bytes per channel) salvage mode gives up on at once when a read fails:
/// the failed read is repeated in pieces this size to find what is readable.
pub(crate) const SALVAGE_PIECE: usize = 4096;

/// Adds a gap, joining it to the last one when they touch and share a reason. Errors when
/// there would be more than [`MAX_GAPS`]. A [`GapReason::Truncated`] gap, which is recorded
/// at open and lies at the end of the audio, stays last: later gaps go before it, so the
/// list stays in position order.
pub(crate) fn push_gap(gaps: &mut Vec<Gap>, gap: Gap) -> Result<()> {
    let tail = match gaps.last() {
        Some(l) if l.reason == GapReason::Truncated && gap.reason != GapReason::Truncated => {
            gaps.pop()
        }
        _ => None,
    };
    let cap = MAX_GAPS - usize::from(tail.is_some());
    let res = push_gap_capped(gaps, gap, cap);
    gaps.extend(tail);
    res
}

fn push_gap_capped(gaps: &mut Vec<Gap>, gap: Gap, cap: usize) -> Result<()> {
    if let Some(last) = gaps.last_mut() {
        if last.reason == gap.reason && last.position.saturating_add(last.length) == gap.position {
            last.length = last.length.saturating_add(gap.length);
            return Ok(());
        }
    }
    if gaps.len() >= cap {
        return format_err(
            FormatErrorKind::LimitExceeded,
            "too many damaged regions to report",
        );
    }
    gaps.push(gap);
    Ok(())
}

/// Description of a PCM stream. New fields may be added in minor versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PcmInfo {
    /// Number of channels (1..=6).
    pub channels: u16,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Frames (samples per channel), as the file declares them. A FLAC stream that holds
    /// more delivers them too, and the reader then reports the count delivered here once
    /// the stream has ended (see `FlacReader::declared_frames`).
    pub frames: u64,
}

impl PcmInfo {
    /// A description of `channels` channels of `frames` frames at `sample_rate` Hz.
    pub fn new(channels: u16, sample_rate: u32, frames: u64) -> PcmInfo {
        PcmInfo {
            channels,
            sample_rate,
            frames,
        }
    }
}

/// A source of DSD data.
pub trait DsdRead {
    /// Stream description.
    fn info(&self) -> DsdInfo;
    /// Appends up to about `max_bytes` bytes per channel (MSB-first) to `out[ch]`.
    /// Returns the number of bytes appended per channel; 0 means end of stream.
    /// Every channel receives the same count. The final byte may hold padding bits
    /// beyond [`DsdInfo::samples`] (the DSF reader sets them to the idle pattern `0x69`'s
    /// bits).
    fn read_bytes(&mut self, max_bytes: usize, out: &mut [Vec<u8>]) -> Result<usize>;
    /// Moves past up to `max_bytes` bytes per channel without delivering them, and returns how
    /// many it passed: fewer than asked for, or none, is no error, and the caller reads and
    /// drops the rest. Called before the first [`DsdRead::read_bytes`], for a conversion that
    /// starts inside the stream ([`crate::PcmOptions::start`]). By default it passes none.
    fn skip_bytes(&mut self, max_bytes: u64) -> Result<u64> {
        let _ = max_bytes;
        Ok(0)
    }
    /// The damaged stretches found so far, in order, when the reader was opened in salvage
    /// mode (`new_salvage`); always empty otherwise. Complete once the stream has ended.
    fn gaps(&self) -> &[Gap] {
        &[]
    }
    /// Raw metadata block (an ID3v2 tag in DSF) to carry over to the output, if any.
    fn metadata(&self) -> Option<&[u8]> {
        None
    }
    /// DSF channel-type code, if the source declared one.
    fn channel_type(&self) -> Option<u32> {
        None
    }
    /// The speakers of the channels as a `WAVE_FORMAT_EXTENSIBLE` channel mask (bit 0 front
    /// left, 1 front right, 2 front centre, 3 LFE, 4 back left, 5 back right; the channels
    /// in the order of the bits), if the source declares a layout that maps to one: a DSF
    /// channel type that matches the channel count, or DSDIFF channel IDs. By default, the
    /// mask of [`DsdRead::channel_type`] ([`crate::dsf::channel_mask_for_type`]).
    fn channel_mask(&self) -> Option<u32> {
        self.channel_type()
            .and_then(|t| crate::dsf::channel_mask_for_type(t, self.info().channels))
    }
}

/// A sink for DSD data: the DSF and DFF writers, or your own. (Open since 0.3.0; methods
/// added later get default bodies.)
pub trait DsdWrite {
    /// Writes the same number of MSB-first bytes for every channel.
    fn write_bytes(&mut self, data: &[Vec<u8>]) -> Result<()>;
    /// Writes trailing structures and fixes up header sizes. `samples` is the exact
    /// number of samples per channel (at most 8 times the bytes written).
    fn finish(&mut self, samples: u64) -> Result<()>;
}

/// A source of PCM data, normalised so that digital full scale is +-1.0: the WAV and FLAC
/// readers, or your own. (Open since 0.3.0; methods added later get default bodies.)
pub trait PcmRead {
    /// Stream description.
    fn info(&self) -> PcmInfo;
    /// Appends up to `max_frames` frames to `out[ch]`. Returns frames appended; 0 = end.
    fn read_frames(&mut self, max_frames: usize, out: &mut [Vec<f64>]) -> Result<usize>;
    /// The channel mask the file declares (`WAVE_FORMAT_EXTENSIBLE`'s `dwChannelMask`,
    /// FLAC's `WAVEFORMATEXTENSIBLE_CHANNEL_MASK` comment), as it is; `None` if it
    /// declares none.
    fn channel_mask(&self) -> Option<u32> {
        None
    }
}

pub(crate) fn read_exact_arr<const N: usize, R: Read>(r: &mut R) -> Result<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

pub(crate) fn le_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
pub(crate) fn le_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
pub(crate) fn le_u64(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(a)
}

/// Skips `n` bytes of a stream by reading, so the reader need not support seeking.
pub(crate) fn skip<R: Read>(r: &mut R, n: u64) -> Result<()> {
    let got = std::io::copy(&mut r.by_ref().take(n), &mut std::io::sink())?;
    if got != n {
        return format_err(FormatErrorKind::Truncated, "file is truncated");
    }
    Ok(())
}

/// Moves forward to byte `target` by reading when it is at most this far ahead.
const SKIP_BY_READ: u64 = 64 << 10;

/// Moves to byte `target` of a chunk list without discarding a reader's buffer: a short
/// forward move reads through the bytes, anything else uses [`Seek::seek_relative`], which
/// `std::io::BufReader` serves from its buffer when the target is inside it. (A plain
/// `seek` empties the buffer, so walking many small chunks would refill a large buffer
/// once per chunk.)
pub(crate) fn seek_to<R: Read + Seek>(r: &mut R, target: u64) -> Result<()> {
    let cur = r.stream_position()?;
    if target >= cur && target - cur <= SKIP_BY_READ {
        // A short read means the end of the file; the caller's next read reports it.
        std::io::copy(&mut r.by_ref().take(target - cur), &mut std::io::sink())?;
        return Ok(());
    }
    let delta = i64::try_from(i128::from(target) - i128::from(cur))
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    r.seek_relative(delta)?;
    Ok(())
}

/// Most chunks a reader reads up to and including the audio data chunk (DFF top-level chunks
/// with `DSD `, WAV chunks with `data`), and most DFF property chunks in `PROP`.
pub(crate) const MAX_CHUNKS: usize = 4096;

/// Checks that a DSD rate is a multiple of 44.1 kHz or 48 kHz between DSD64 and DSD1024.
pub(crate) fn check_dsd_rate(rate: u32) -> Result<()> {
    for base in [44_100u32, 48_000] {
        for mult in [64u32, 128, 256, 512, 1024] {
            if rate == base * mult {
                return Ok(());
            }
        }
    }
    format_err(
        FormatErrorKind::Malformed,
        format!("DSD sample rate {rate} Hz is not DSD64..DSD1024"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    fn unreadable(position: u64, length: u64) -> Gap {
        Gap::new(position, length, GapReason::Unreadable)
    }

    fn is_limit(e: Error) -> bool {
        matches!(e, Error::Format(d) if d.kind() == FormatErrorKind::LimitExceeded)
    }

    #[test]
    fn touching_gaps_of_one_reason_join() {
        let mut g = Vec::new();
        push_gap(&mut g, unreadable(0, 10)).unwrap();
        push_gap(&mut g, unreadable(10, 5)).unwrap();
        assert_eq!(g, [unreadable(0, 15)]);
        // A gap that does not touch, or has another reason, stays separate.
        push_gap(&mut g, unreadable(20, 5)).unwrap();
        push_gap(&mut g, Gap::new(25, 5, GapReason::Truncated)).unwrap();
        assert_eq!(g.len(), 3);
    }

    #[test]
    fn truncated_gap_stays_last_and_later_gaps_go_before_it() {
        let mut g = vec![Gap::new(100, 50, GapReason::Truncated)];
        push_gap(&mut g, unreadable(10, 4)).unwrap();
        push_gap(&mut g, unreadable(14, 4)).unwrap();
        assert_eq!(
            g,
            [unreadable(10, 8), Gap::new(100, 50, GapReason::Truncated)]
        );
    }

    #[test]
    fn gap_count_is_capped_at_max_gaps() {
        let mut g = Vec::new();
        for i in 0..MAX_GAPS as u64 {
            push_gap(&mut g, unreadable(i * 2, 1)).unwrap();
        }
        assert_eq!(g.len(), MAX_GAPS);
        assert!(is_limit(
            push_gap(&mut g, unreadable(MAX_GAPS as u64 * 2, 1)).unwrap_err()
        ));
        assert_eq!(g.len(), MAX_GAPS);
        // A gap that touches the last one joins it and needs no room.
        push_gap(&mut g, unreadable((MAX_GAPS as u64 - 1) * 2 + 1, 1)).unwrap();
        assert_eq!(g.len(), MAX_GAPS);
    }

    #[test]
    fn the_truncated_gap_counts_toward_the_cap_and_is_kept_on_error() {
        let mut g = Vec::new();
        for i in 0..MAX_GAPS as u64 - 1 {
            push_gap(&mut g, unreadable(i * 2, 1)).unwrap();
        }
        let tail = Gap::new(u64::MAX / 2, 1, GapReason::Truncated);
        push_gap(&mut g, tail).unwrap();
        assert_eq!(g.len(), MAX_GAPS);
        assert!(is_limit(
            push_gap(&mut g, unreadable(MAX_GAPS as u64 * 2, 1)).unwrap_err()
        ));
        assert_eq!(g.len(), MAX_GAPS);
        assert_eq!(g.last(), Some(&tail));
    }
}
