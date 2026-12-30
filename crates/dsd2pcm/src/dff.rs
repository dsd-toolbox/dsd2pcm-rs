//! DSDIFF (DFF) reader and writer for uncompressed DSD.
//!
//! Layout (Philips "DSDIFF File Format Specification" 1.5): a `FRM8` form of type `DSD `
//! holding `FVER`, a `PROP` chunk of type `SND ` (with `FS  `, `CHNL`, `CMPR` and optional
//! sub-chunks), then a `DSD ` chunk with the samples interleaved byte by byte, the earliest
//! sample in the most significant bit. Integers are big-endian, chunk sizes 64-bit, and
//! chunks are padded to an even length. DST-compressed files are rejected.

use crate::error::{
    format_err, unsupported, ArgumentKind, FormatErrorKind, Result, UnsupportedKind,
};
use crate::io::{
    check_dsd_rate, push_gap, read_exact_arr, seek_to, skip, DsdInfo, DsdRead, DsdWrite, Gap,
    GapReason, MAX_CHUNKS, SALVAGE_PIECE,
};
use std::io::{Read, Seek, SeekFrom, Write};

fn be_u64(b: &[u8; 12]) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[4..12]);
    u64::from_be_bytes(a)
}

/// The `WAVE_FORMAT_EXTENSIBLE` speaker bit of a DSDIFF channel ID (`CHNL` chunk):
/// `SLFT`/`MLFT` front left, `SRGT`/`MRGT` front right, `C` centre, `LFE`, `LS` and `RS`
/// back (surround) left and right. `None` for any other ID (such as `C000`).
fn speaker_bit(id: &[u8]) -> Option<u32> {
    Some(match id {
        b"SLFT" | b"MLFT" => 0x01,
        b"SRGT" | b"MRGT" => 0x02,
        b"C   " => 0x04,
        b"LFE " => 0x08,
        b"LS  " => 0x10,
        b"RS  " => 0x20,
        _ => return None,
    })
}

/// The channel mask of a list of DSDIFF channel IDs: every ID a speaker, each speaker once,
/// in the order of the mask's bits (the order `WAVE_FORMAT_EXTENSIBLE` needs); `None`
/// otherwise.
fn channel_mask_of_ids(ids: &[u8]) -> Option<u32> {
    let mut mask = 0u32;
    for id in ids.chunks_exact(4) {
        let bit = speaker_bit(id)?;
        if bit <= mask {
            return None; // repeated, or out of order
        }
        mask |= bit;
    }
    Some(mask)
}

/// DFF reader over any seekable byte source.
///
/// The `DSD ` chunk holds one byte per channel in turn. A chunk whose length is not a
/// multiple of the channel count ends in a partial turn, which a conforming writer never
/// leaves: those last bytes (fewer than the channel count, so under 8 samples of some
/// channels) are not read, and every channel gets `length / channels` bytes. The file is
/// otherwise read as usual, since its audio is intact.
///
/// [`DffReader::new_salvage`] opens a damaged file for salvage mode: see there.
#[derive(Debug)]
pub struct DffReader<R> {
    r: R,
    info: DsdInfo,
    channel_mask: Option<u32>,
    remaining: u64,
    buf: Vec<u8>,
    salvage: bool,
    gaps: Vec<Gap>,
    /// File offset of the next audio byte.
    pos: u64,
    /// Bytes per channel delivered so far, for gap positions.
    done: u64,
}

impl<R> DffReader<R> {
    /// Where the audio starts, for [`crate::file::DsdFile`].
    pub(crate) fn data_start(&self) -> u64 {
        self.pos
    }

    /// The reader's source.
    pub(crate) fn into_inner(self) -> R {
        self.r
    }
}

impl<R: Read + Seek> DffReader<R> {
    /// Parses the headers and positions the reader at the first audio byte.
    pub fn new(r: R) -> Result<Self> {
        Self::open(r, false)
    }

    /// Like [`DffReader::new`], for salvage mode: damage the headers can survive does not
    /// refuse the file.
    ///
    /// - A `DSD ` chunk that runs past the end of the file is read up to the last complete
    ///   turn of channel bytes that is there ([`DsdInfo::samples`] is what is there); the
    ///   missing end is reported as a [`GapReason::Truncated`] gap. The chunk must hold at
    ///   least one byte per channel.
    /// - A stretch that cannot be read (an I/O error) is delivered as the idle pattern
    ///   `0x69`, silence of the same length, and reported as a [`GapReason::Unreadable`]
    ///   gap.
    ///
    /// The headers before the audio must still be intact. The gaps are available from
    /// [`DsdRead::gaps`]; there are at most [`crate::io::MAX_GAPS`], more is an error. The
    /// limits on chunk counts and memory are those of [`DffReader::new`].
    pub fn new_salvage(r: R) -> Result<Self> {
        Self::open(r, true)
    }

    fn open(mut r: R, salvage: bool) -> Result<Self> {
        let file_len = r.seek(SeekFrom::End(0))?;
        r.seek(SeekFrom::Start(0))?;
        let hdr: [u8; 12] = read_exact_arr(&mut r)?;
        if &hdr[0..4] != b"FRM8" {
            return format_err(
                FormatErrorKind::NotRecognised,
                "not a DSDIFF file (no 'FRM8' chunk)",
            );
        }
        let form_type: [u8; 4] = read_exact_arr(&mut r)?;
        if &form_type != b"DSD " {
            return format_err(
                FormatErrorKind::NotRecognised,
                "DSDIFF form type is not 'DSD '",
            );
        }
        let form_end = 12u64.saturating_add(be_u64(&hdr)).min(file_len);
        let mut pos = 16u64;
        let mut rate = None;
        let mut channels = None;
        let mut channel_mask = None;
        let mut have_cmpr = false;
        let mut chunks = 0;
        loop {
            if chunks == MAX_CHUNKS {
                return format_err(
                    FormatErrorKind::LimitExceeded,
                    "DSDIFF file has too many chunks",
                );
            }
            chunks += 1;
            if pos + 12 > form_end {
                return format_err(
                    FormatErrorKind::Malformed,
                    "DSDIFF file has no 'DSD ' audio chunk",
                );
            }
            let ck: [u8; 12] = read_exact_arr(&mut r)?;
            let size = be_u64(&ck);
            let body = pos + 12;
            let end = body.checked_add(size).filter(|&e| e <= form_end);
            let id = &ck[0..4];
            match id {
                b"DSD " => {
                    let mut gaps = Vec::new();
                    let end = match end {
                        Some(end) => end,
                        None if salvage => {
                            // The declared audio, and what the file holds of it.
                            let present = form_end.saturating_sub(body);
                            let per_ch = present / u64::from(channels.unwrap_or(1).max(1));
                            let declared = size / u64::from(channels.unwrap_or(1).max(1));
                            if per_ch == 0 {
                                return format_err(
                                    FormatErrorKind::Truncated,
                                    "DSDIFF 'DSD ' chunk holds no complete audio",
                                );
                            }
                            gaps.push(Gap::new(
                                per_ch.saturating_mul(8),
                                declared.saturating_sub(per_ch).saturating_mul(8),
                                GapReason::Truncated,
                            ));
                            form_end
                        }
                        None => {
                            return format_err(
                                FormatErrorKind::Truncated,
                                "DSDIFF 'DSD ' chunk runs past the end of the file",
                            )
                        }
                    };
                    let (Some(rate), Some(ch)) = (rate, channels) else {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "DSDIFF 'DSD ' chunk before the sample rate and channels",
                        );
                    };
                    if !have_cmpr {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "DSDIFF file has no 'CMPR' chunk",
                        );
                    }
                    let len = end - body;
                    let per_ch = len / u64::from(ch);
                    let Some(samples) = per_ch.checked_mul(8) else {
                        return format_err(
                            FormatErrorKind::LimitExceeded,
                            "DSDIFF 'DSD ' chunk is too large",
                        );
                    };
                    return Ok(DffReader {
                        r,
                        info: DsdInfo {
                            channels: ch,
                            sample_rate: rate,
                            samples,
                        },
                        channel_mask,
                        remaining: per_ch,
                        buf: Vec::new(),
                        salvage,
                        gaps,
                        pos: body,
                        done: 0,
                    });
                }
                b"DST " => {
                    return unsupported(
                        UnsupportedKind::Compression,
                        "DST-compressed DSDIFF; decompress it first",
                    )
                }
                b"PROP" => {
                    let Some(end) = end else {
                        return format_err(
                            FormatErrorKind::Truncated,
                            "DSDIFF 'PROP' chunk runs past the end of the file",
                        );
                    };
                    let pt: [u8; 4] = read_exact_arr(&mut r)?;
                    if &pt != b"SND " {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "DSDIFF 'PROP' chunk is not of type 'SND '",
                        );
                    }
                    let mut p = body + 4;
                    let mut subs = 0;
                    while p + 12 <= end {
                        if subs == MAX_CHUNKS {
                            return format_err(
                                FormatErrorKind::LimitExceeded,
                                "DSDIFF 'PROP' chunk has too many property chunks",
                            );
                        }
                        subs += 1;
                        let sc: [u8; 12] = read_exact_arr(&mut r)?;
                        let ssize = be_u64(&sc);
                        let sbody = p + 12;
                        let Some(send) = sbody.checked_add(ssize).filter(|&e| e <= end) else {
                            return format_err(
                                FormatErrorKind::Truncated,
                                "DSDIFF property chunk runs past its 'PROP' chunk",
                            );
                        };
                        match &sc[0..4] {
                            b"FS  " => {
                                if ssize < 4 {
                                    return format_err(
                                        FormatErrorKind::Malformed,
                                        "DSDIFF 'FS  ' chunk is too small",
                                    );
                                }
                                let v: [u8; 4] = read_exact_arr(&mut r)?;
                                let fs = u32::from_be_bytes(v);
                                check_dsd_rate(fs)?;
                                rate = Some(fs);
                                skip(&mut r, ssize - 4)?;
                            }
                            b"CHNL" => {
                                if ssize < 2 {
                                    return format_err(
                                        FormatErrorKind::Malformed,
                                        "DSDIFF 'CHNL' chunk is too small",
                                    );
                                }
                                let v: [u8; 2] = read_exact_arr(&mut r)?;
                                let n = u16::from_be_bytes(v);
                                if !(1..=6).contains(&n) {
                                    return format_err(
                                        FormatErrorKind::Malformed,
                                        format!("DSDIFF channel count {n} is not 1..6"),
                                    );
                                }
                                if ssize < 2 + 4 * u64::from(n) {
                                    return format_err(
                                        FormatErrorKind::Malformed,
                                        "DSDIFF 'CHNL' chunk is too small",
                                    );
                                }
                                channels = Some(n);
                                let mut ids = [0u8; 4 * 6];
                                let ids = &mut ids[..4 * usize::from(n)];
                                r.read_exact(ids)?;
                                channel_mask = channel_mask_of_ids(ids);
                                skip(&mut r, ssize - 2 - 4 * u64::from(n))?;
                            }
                            b"CMPR" => {
                                if ssize < 4 {
                                    return format_err(
                                        FormatErrorKind::Malformed,
                                        "DSDIFF 'CMPR' chunk is too small",
                                    );
                                }
                                let v: [u8; 4] = read_exact_arr(&mut r)?;
                                match &v {
                                    b"DSD " => {}
                                    b"DST " => {
                                        return unsupported(
                                            UnsupportedKind::Compression,
                                            "DST-compressed DSDIFF; decompress it first",
                                        )
                                    }
                                    _ => {
                                        return unsupported(
                                            UnsupportedKind::Compression,
                                            "DSDIFF compression type",
                                        )
                                    }
                                }
                                have_cmpr = true;
                                skip(&mut r, ssize - 4)?;
                            }
                            _ => skip(&mut r, ssize)?,
                        }
                        p = (send + (ssize & 1)).min(end);
                        seek_to(&mut r, p)?;
                    }
                    seek_to(&mut r, end)?;
                    pos = end;
                }
                b"FVER" => {
                    if size < 4 || end.is_none() {
                        return format_err(
                            FormatErrorKind::Malformed,
                            "DSDIFF 'FVER' chunk is invalid",
                        );
                    }
                    let v: [u8; 4] = read_exact_arr(&mut r)?;
                    if v[0] != 1 {
                        return unsupported(
                            UnsupportedKind::Version,
                            format!("DSDIFF version {}.{}", v[0], v[1]),
                        );
                    }
                    skip(&mut r, size - 4)?;
                    pos = body + size;
                }
                _ => {
                    let Some(end) = end else {
                        return format_err(
                            FormatErrorKind::Truncated,
                            "DSDIFF chunk runs past the end of the file",
                        );
                    };
                    seek_to(&mut r, end)?;
                    pos = end;
                }
            }
            if pos & 1 == 1 && pos < form_end {
                r.seek_relative(1)?;
                pos += 1;
            }
        }
    }
}

impl<R: Read + Seek> DffReader<R> {
    /// Salvage mode: fills `self.buf` with `n` bytes per channel, trying all at once and
    /// then piece by piece when that fails; a piece that cannot be read becomes the idle
    /// pattern and a gap.
    fn read_salvage(&mut self, n: usize) -> Result<()> {
        let ch = usize::from(self.info.channels);
        let start = self.pos;
        self.pos += self.buf.len() as u64;
        if self.r.seek(SeekFrom::Start(start)).is_ok() && self.r.read_exact(&mut self.buf).is_ok() {
            return Ok(());
        }
        let mut at = 0;
        while at < n {
            let len = (n - at).min(SALVAGE_PIECE);
            let part = &mut self.buf[at * ch..(at + len) * ch];
            let ok = self
                .r
                .seek(SeekFrom::Start(start + (at * ch) as u64))
                .is_ok()
                && self.r.read_exact(part).is_ok();
            if !ok {
                part.fill(crate::dsf::IDLE);
                let pos = (self.done + at as u64) * 8;
                push_gap(
                    &mut self.gaps,
                    Gap::new(pos, len as u64 * 8, GapReason::Unreadable),
                )?;
            }
            at += len;
        }
        Ok(())
    }
}

impl<R: Read + Seek> DsdRead for DffReader<R> {
    fn info(&self) -> DsdInfo {
        self.info
    }

    fn read_bytes(&mut self, max_bytes: usize, out: &mut [Vec<u8>]) -> Result<usize> {
        let ch = usize::from(self.info.channels);
        if out.len() != ch {
            return Err(crate::Error::invalid(
                ArgumentKind::Buffer,
                "output channel count mismatch",
            ));
        }
        let n = (max_bytes.clamp(1, crate::io::MAX_CHUNK) as u64).min(self.remaining) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.buf.resize(n * ch, 0);
        if self.salvage {
            self.read_salvage(n)?;
        } else {
            self.r.read_exact(&mut self.buf)?;
        }
        for (c, o) in out.iter_mut().enumerate() {
            o.extend(self.buf.iter().skip(c).step_by(ch));
        }
        self.remaining -= n as u64;
        self.done += n as u64;
        Ok(n)
    }

    /// By seeking.
    fn skip_bytes(&mut self, max_bytes: u64) -> Result<u64> {
        let n = max_bytes.min(self.remaining);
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

    /// The mask of the `CHNL` chunk's channel IDs when each is a speaker (`SLFT`, `SRGT`,
    /// `MLFT`, `MRGT`, `C`, `LFE`, `LS`, `RS`), none twice, in the mask's bit order; `None`
    /// otherwise (for example numbered IDs such as `C000`).
    fn channel_mask(&self) -> Option<u32> {
        self.channel_mask
    }
}

/// DFF writer. Writes placeholder sizes, then patches them in [`DsdWrite::finish`].
#[derive(Debug)]
pub struct DffWriter<W: Write + Seek> {
    w: W,
    channels: usize,
    data_start: u64,
    bytes_per_ch: u64,
    finished: bool,
}

impl<W: Write + Seek> DffWriter<W> {
    /// Starts a DFF file with `channels` channels (1..=6) at `rate` Hz.
    pub fn new(mut w: W, channels: u16, rate: u32) -> Result<Self> {
        if !(1..=6).contains(&channels) {
            return Err(crate::Error::invalid(
                ArgumentKind::Channels,
                format!("{channels} channels: 1 to 6 are supported"),
            ));
        }
        check_dsd_rate(rate)?;
        let ids: &[&[u8; 4]] = match channels {
            1 => &[b"C   "],
            2 => &[b"SLFT", b"SRGT"],
            5 => &[b"MLFT", b"MRGT", b"C   ", b"LS  ", b"RS  "],
            6 => &[b"MLFT", b"MRGT", b"C   ", b"LFE ", b"LS  ", b"RS  "],
            3 => &[b"C000", b"C001", b"C002"],
            _ => &[b"C000", b"C001", b"C002", b"C003"],
        };
        let mut chnl = Vec::new();
        chnl.extend_from_slice(&channels.to_be_bytes());
        for id in ids {
            chnl.extend_from_slice(*id);
        }
        // pstring: count byte, text, pad byte so the total length is even
        let mut cmpr = b"DSD ".to_vec();
        let name = b"not compressed";
        cmpr.push(name.len() as u8);
        cmpr.extend_from_slice(name);
        if cmpr.len() % 2 == 1 {
            cmpr.push(0);
        }
        let mut prop = b"SND ".to_vec();
        for (id, body) in [
            (b"FS  ", rate.to_be_bytes().to_vec()),
            (b"CHNL", chnl),
            (b"CMPR", cmpr),
        ] {
            prop.extend_from_slice(id);
            prop.extend_from_slice(&(body.len() as u64).to_be_bytes());
            prop.extend_from_slice(&body);
            if body.len() % 2 == 1 {
                prop.push(0);
            }
        }
        let mut h = Vec::new();
        h.extend_from_slice(b"FRM8");
        h.extend_from_slice(&0u64.to_be_bytes());
        h.extend_from_slice(b"DSD ");
        h.extend_from_slice(b"FVER");
        h.extend_from_slice(&4u64.to_be_bytes());
        h.extend_from_slice(&0x0105_0000u32.to_be_bytes());
        h.extend_from_slice(b"PROP");
        h.extend_from_slice(&(prop.len() as u64).to_be_bytes());
        h.extend_from_slice(&prop);
        h.extend_from_slice(b"DSD ");
        h.extend_from_slice(&0u64.to_be_bytes());
        w.write_all(&h)?;
        Ok(DffWriter {
            w,
            channels: usize::from(channels),
            data_start: h.len() as u64,
            bytes_per_ch: 0,
            finished: false,
        })
    }

    /// Returns the inner writer (after [`DsdWrite::finish`]).
    pub fn into_inner(self) -> W {
        self.w
    }
}

impl<W: Write + Seek> DsdWrite for DffWriter<W> {
    fn write_bytes(&mut self, data: &[Vec<u8>]) -> Result<()> {
        if data.len() != self.channels || data.iter().any(|d| d.len() != data[0].len()) {
            return Err(crate::Error::invalid(
                ArgumentKind::Buffer,
                "unequal channel data",
            ));
        }
        let n = data[0].len();
        let mut out = Vec::with_capacity(n * self.channels);
        for i in 0..n {
            for d in data {
                out.push(d[i]);
            }
        }
        self.w.write_all(&out)?;
        self.bytes_per_ch += n as u64;
        Ok(())
    }

    fn finish(&mut self, _samples: u64) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        let data_len = self.bytes_per_ch * self.channels as u64;
        let mut end = self.data_start + data_len;
        if data_len % 2 == 1 {
            self.w.write_all(&[0])?;
            end += 1;
        }
        self.w.seek(SeekFrom::Start(4))?;
        self.w.write_all(&(end - 12).to_be_bytes())?;
        self.w.seek(SeekFrom::Start(self.data_start - 8))?;
        self.w.write_all(&data_len.to_be_bytes())?;
        self.w.seek(SeekFrom::End(0))?;
        self.w.flush()?;
        self.finished = true;
        Ok(())
    }
}
