//! The body of a FLAC PICTURE block (RFC 9639, section 8.8).

use crate::error::{ArgumentKind, Error, Result};
use crate::id3::Picture;

/// Largest body of a metadata block: its length has 24 bits.
pub(crate) const MAX_PICTURE_BYTES: usize = (1 << 24) - 1;

/// The size of the block body of `p`.
pub(crate) fn picture_size(p: &Picture) -> usize {
    32 + p.mime.len() + p.description.len() + p.data.len()
}

/// Width, height, bits per pixel and number of palette colours (0 without a palette), read
/// from the head of a PNG or JPEG file; all 0, which FLAC takes as unknown, when it is neither
/// or cannot be read.
fn dimensions(d: &[u8]) -> [u32; 4] {
    png(d).or_else(|| jpeg(d)).unwrap_or([0; 4])
}

fn png(d: &[u8]) -> Option<[u32; 4]> {
    let ihdr = d
        .strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        .and_then(|r| r.get(..13))?;
    let int = |b: &[u8]| b.iter().fold(0u32, |a, &x| (a << 8) | u32::from(x));
    let depth = u32::from(ihdr[8]);
    let (samples, palette) = match ihdr[9] {
        0 => (1, false),
        2 => (3, false),
        3 => (1, true),
        4 => (2, false),
        6 => (4, false),
        _ => return None,
    };
    let mut colours = 0;
    if palette {
        // The palette is a chunk of its own, three bytes a colour, before the image data.
        let mut at = 33usize;
        while let Some(h) = d.get(at..at.checked_add(8)?) {
            let len = int(&h[..4]);
            match &h[4..] {
                b"PLTE" => {
                    colours = len / 3;
                    break;
                }
                b"IDAT" | b"IEND" => break,
                _ => {
                    at = at
                        .checked_add(usize::try_from(len).ok()?)?
                        .checked_add(12)?
                }
            }
        }
    }
    // A palette image has 24-bit colours, whatever the size of its indices.
    let bits = if palette { 24 } else { depth * samples };
    Some([int(&ihdr[..4]), int(&ihdr[4..8]), bits, colours])
}

fn jpeg(d: &[u8]) -> Option<[u32; 4]> {
    d.strip_prefix(b"\xFF\xD8")?;
    let mut at = 2usize;
    loop {
        if *d.get(at)? != 0xFF {
            return None;
        }
        let marker = *d.get(at + 1)?;
        if marker == 0xFF {
            at += 1; // fill byte
            continue;
        }
        let two = |i: usize| Some((u32::from(*d.get(i)?) << 8) | u32::from(*d.get(i + 1)?));
        match marker {
            0x01 | 0xD0..=0xD7 => at += 2,
            // SOF0 to SOF15 without DHT, JPG and DAC, which lie between them.
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                let bits = u32::from(*d.get(at + 4)?) * u32::from(*d.get(at + 9)?);
                return Some([two(at + 7)?, two(at + 5)?, bits, 0]);
            }
            0xD8..=0xDA => return None,
            _ => {
                let len = two(at + 2)?;
                if len < 2 {
                    return None;
                }
                at += 2 + len as usize;
            }
        }
    }
}

/// The block body of `p`, or an error if it cannot be in a FLAC file.
pub(super) fn block(p: &Picture) -> Result<Vec<u8>> {
    let bad = |m: &'static str| Err(Error::invalid(ArgumentKind::Tag, m));
    if p.kind > 20 {
        return bad("FLAC picture: the kind is 0 to 20");
    }
    if p.mime.is_empty() || !p.mime.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return bad("FLAC picture: the media type is printable ASCII, not empty");
    }
    if p.description.contains('\0') {
        return bad("FLAC picture: the description has a NUL character");
    }
    let size = picture_size(p);
    if size > MAX_PICTURE_BYTES {
        return bad("FLAC picture: over 16 MiB");
    }
    let mut b = Vec::with_capacity(size);
    let int = |b: &mut Vec<u8>, n: usize| b.extend_from_slice(&(n as u32).to_be_bytes());
    int(&mut b, usize::from(p.kind));
    int(&mut b, p.mime.len());
    b.extend_from_slice(p.mime.as_bytes());
    int(&mut b, p.description.len());
    b.extend_from_slice(p.description.as_bytes());
    for n in dimensions(&p.data) {
        b.extend_from_slice(&n.to_be_bytes());
    }
    int(&mut b, p.data.len());
    b.extend_from_slice(&p.data);
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_of_png_and_jpeg() {
        let png = |colour: u8, rest: &[u8]| {
            let mut d = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x02\x58\0\0\x01\x90\x08".to_vec();
            d.extend([colour, 0, 0, 0, 1, 2, 3, 4]);
            d.extend(rest);
            d
        };
        assert_eq!(dimensions(&png(2, b"")), [600, 400, 24, 0]);
        assert_eq!(dimensions(&png(6, b"")), [600, 400, 32, 0]);
        let palette = png(3, b"\0\0\0\x01gAMAx1234\0\0\0\x06PLTEabcdef1234");
        assert_eq!(dimensions(&palette), [600, 400, 24, 2]);
        assert_eq!(dimensions(&png(5, b"")), [0; 4]);
        // Comment, fill byte, restart marker, then a progressive frame header.
        let jpeg = b"\xFF\xD8\xFF\xFE\0\x05abc\xFF\xFF\xD0\xFF\xC2\0\x11\x08\x01\x90\x02\x58\x03";
        assert_eq!(dimensions(jpeg), [600, 400, 24, 0]);
        // Cut anywhere, or with an endless segment: unknown, never a panic.
        for n in 0..jpeg.len() {
            assert_eq!(dimensions(&jpeg[..n]), [0; 4], "{n}");
        }
        for n in 0..palette.len() {
            dimensions(&palette[..n]);
        }
        assert_eq!(dimensions(b"\xFF\xD8\xFF\xE0\0\0\xFF\xC0"), [0; 4]);
        assert_eq!(dimensions(b"GIF89a"), [0; 4]);
    }
}
