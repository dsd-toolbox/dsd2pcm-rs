//! ID3v2 tags: a reader of the text and the pictures of versions 2.2, 2.3 and 2.4, and a
//! minimal v2.4 writer.
//!
//! Written from "ID3 tag version 2.4.0 - Main Structure", "- Native Frames" and the 2.3.0
//! and 2.2 informal standards (id3.org). The reader is for untrusted input: every length
//! is checked against the bytes present, the number of frames and the size of what it
//! decodes are bounded, and bad input gives fewer frames, never a panic.

use crate::error::{ArgumentKind, Error, Result};

/// Most frames [`read_frames`] returns.
pub const MAX_FRAMES: usize = 4096;
/// Largest tag [`read_frames`] looks at; the rest of a longer slice is ignored.
pub const MAX_TAG: usize = 64 << 20;

/// A text-carrying frame read from a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Frame {
    /// The four-letter (v2.3, v2.4) frame ID; three-letter v2.2 IDs are mapped to their
    /// v2.3 ones (`TT2` is `TIT2`, and so on), and kept as they are when there is none.
    pub id: String,
    /// The description of a `TXXX` or `COMM` frame (the user-defined key); `None` for
    /// other frames.
    pub description: Option<String>,
    /// The text: one value per string of a text frame (v2.4 separates values with a NUL),
    /// one for `COMM` (its text).
    pub text: Vec<String>,
}

/// Most pictures [`read_pictures`] returns.
pub const MAX_PICTURES: usize = 64;

/// An attached picture (`APIC`, in v2.2 `PIC`) read from a tag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Picture {
    /// The kind of picture, 0 to 20 by the list that ID3v2 and FLAC share: 3 is the front
    /// cover, 4 the back cover, 0 any other.
    pub kind: u8,
    /// The media type, such as `image/jpeg`: the tag's own, or by the first bytes of the
    /// data where the tag has none that is usable (v2.2 has three letters there).
    pub mime: String,
    /// The description, often empty.
    pub description: String,
    /// The image file, byte for byte.
    pub data: Vec<u8>,
}

impl Picture {
    /// A picture from its parts, for a writer.
    pub fn new(kind: u8, mime: &str, description: &str, data: Vec<u8>) -> Picture {
        Picture {
            kind,
            mime: mime.into(),
            description: description.into(),
            data,
        }
    }
}

fn v22_id(id: &[u8]) -> Option<&'static str> {
    Some(match id {
        b"TT1" => "TIT1",
        b"TT2" => "TIT2",
        b"TT3" => "TIT3",
        b"TP1" => "TPE1",
        b"TP2" => "TPE2",
        b"TP3" => "TPE3",
        b"TAL" => "TALB",
        b"TRK" => "TRCK",
        b"TPA" => "TPOS",
        b"TYE" => "TYER",
        b"TDA" => "TDAT",
        b"TCO" => "TCON",
        b"TCM" => "TCOM",
        b"TXT" => "TEXT",
        b"TPB" => "TPUB",
        b"TXX" => "TXXX",
        b"COM" => "COMM",
        b"TP4" => "TPE4",
        b"TBP" => "TBPM",
        b"TCR" => "TCOP",
        b"TEN" => "TENC",
        b"TFT" => "TFLT",
        b"TIM" => "TIME",
        b"TKE" => "TKEY",
        b"TLA" => "TLAN",
        b"TLE" => "TLEN",
        b"TMT" => "TMED",
        b"TDY" => "TDLY",
        b"TOA" => "TOPE",
        b"TOF" => "TOFN",
        b"TOL" => "TOLY",
        b"TOR" => "TORY",
        b"TOT" => "TOAL",
        b"TRC" => "TSRC",
        b"TRD" => "TRDA",
        b"TSI" => "TSIZ",
        b"TSS" => "TSSE",
        b"TCP" => "TCMP",
        b"TST" => "TSOT",
        b"TSP" => "TSOP",
        b"TSA" => "TSOA",
        b"TS2" => "TSO2",
        b"TSC" => "TSOC",
        b"ULT" => "USLT",
        _ => return None,
    })
}

fn synchsafe_in(b: &[u8]) -> Option<usize> {
    if b.iter().any(|x| x & 0x80 != 0) {
        return None;
    }
    Some(b.iter().fold(0usize, |a, &x| (a << 7) | usize::from(x)))
}

/// The total size of the tag whose 10-byte header is `header` (the header, the frames and
/// padding, and the footer if there is one), or `None` if it is not an ID3v2 header.
pub fn tag_len(header: &[u8; 10]) -> Option<usize> {
    if &header[0..3] != b"ID3" || header[3] == 0xFF || header[4] == 0xFF {
        return None;
    }
    let size = synchsafe_in(&header[6..10])?;
    let footer = if header[3] == 4 && header[5] & 0x10 != 0 {
        10
    } else {
        0
    };
    Some(10 + size + footer)
}

/// Removes the unsynchronisation of `b`: a 0x00 that follows 0xFF is dropped.
fn unsync(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for &x in b {
        if x == 0 && out.last() == Some(&0xFF) {
            continue;
        }
        out.push(x);
    }
    out
}

/// Decodes one string of `enc` (0 Latin-1, 1 UTF-16 with BOM, 2 UTF-16BE, 3 UTF-8) and
/// returns it with the bytes it used, the terminator included; the rest if there is none.
fn take_string(enc: u8, b: &[u8]) -> (String, usize) {
    let wide = matches!(enc, 1 | 2);
    let (end, used) = if wide {
        let mut i = 0;
        loop {
            if i + 2 > b.len() {
                break (b.len() - b.len() % 2, b.len());
            }
            if b[i] == 0 && b[i + 1] == 0 {
                break (i, i + 2);
            }
            i += 2;
        }
    } else {
        match b.iter().position(|&x| x == 0) {
            Some(i) => (i, i + 1),
            None => (b.len(), b.len()),
        }
    };
    let raw = &b[..end];
    let s = match enc {
        0 => raw.iter().map(|&c| char::from(c)).collect(),
        1 => {
            let (le, body) = match raw {
                [0xFF, 0xFE, r @ ..] => (true, r),
                [0xFE, 0xFF, r @ ..] => (false, r),
                r => (false, r),
            };
            utf16(body, le)
        }
        2 => utf16(raw, false),
        _ => String::from_utf8_lossy(raw).into_owned(),
    };
    (s, used)
}

fn utf16(b: &[u8], le: bool) -> String {
    let units = b.chunks_exact(2).map(|p| {
        if le {
            u16::from_le_bytes([p[0], p[1]])
        } else {
            u16::from_be_bytes([p[0], p[1]])
        }
    });
    char::decode_utf16(units)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn decode_frame(id: &str, body: &[u8]) -> Option<Frame> {
    let (&enc, rest) = body.split_first()?;
    if enc > 3 {
        return None;
    }
    let wide = matches!(enc, 1 | 2);
    let texts = |mut b: &[u8]| -> Vec<String> {
        let mut v = Vec::new();
        while !b.is_empty() && v.len() < 256 {
            let (s, used) = take_string(enc, b);
            v.push(s);
            b = &b[used..];
        }
        v
    };
    match id {
        "TXXX" => {
            let (d, used) = take_string(enc, rest);
            let t = texts(&rest[used..]);
            Some(Frame {
                id: id.into(),
                description: Some(d),
                text: t,
            })
        }
        "COMM" | "USLT" => {
            let rest = rest.get(3..)?; // language
            let (d, used) = take_string(enc, rest);
            let (t, _) = take_string(enc, &rest[used..]);
            let _ = wide;
            Some(Frame {
                id: id.into(),
                description: Some(d),
                text: vec![t],
            })
        }
        _ if id.starts_with('T') => Some(Frame {
            id: id.into(),
            description: None,
            text: texts(rest),
        }),
        _ => None,
    }
}

/// The media type of a picture: what the tag says when that is one, else by the data.
fn picture_mime(said: &str, data: &[u8]) -> String {
    let said = said.trim().to_ascii_lowercase();
    let known = match said.as_str() {
        "image/jpg" | "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        _ => None,
    };
    let by_data = || match data {
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'B', b'M', ..] => "image/bmp",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        _ => "application/octet-stream",
    };
    match known {
        Some(m) => m.into(),
        None if said.len() > "image/".len()
            && said.contains('/')
            && said.bytes().all(|b| (0x21..=0x7E).contains(&b)) =>
        {
            said
        }
        None => by_data().into(),
    }
}

fn decode_picture(id: &str, body: &[u8]) -> Option<Picture> {
    let (&enc, rest) = body.split_first()?;
    if enc > 3 {
        return None;
    }
    let (mime, rest) = if id == "PIC" {
        (take_string(0, rest.get(..3)?).0, &rest[3..])
    } else {
        let (m, used) = take_string(0, rest);
        (m, &rest[used..])
    };
    let (&kind, rest) = rest.split_first()?;
    let (description, used) = take_string(enc, rest);
    let data = &rest[used..];
    // "-->" says that the data is an address, not a picture.
    if data.is_empty() || mime.trim() == "-->" {
        return None;
    }
    Some(Picture {
        kind: if kind <= 20 { kind } else { 0 },
        mime: picture_mime(&mime, data),
        description,
        data: data.to_vec(),
    })
}

/// The pictures of the ID3v2 tag in `tag`, which starts with its 10-byte header, in the order
/// of the tag, at most [`MAX_PICTURES`]. What cannot be read is skipped, as in [`read_frames`];
/// a link in place of a picture is skipped too.
pub fn read_pictures(tag: &[u8]) -> Vec<Picture> {
    let mut out = Vec::new();
    walk(tag, &mut |id, data| {
        if matches!(id, "APIC" | "PIC") {
            out.extend(decode_picture(id, data));
        }
        out.len() < MAX_PICTURES
    });
    out
}

/// The text frames (`T***`, `TXXX`, `COMM`) of the ID3v2 tag in `tag`, which starts with its
/// 10-byte header. Other frames, frames that are compressed or encrypted, and frames that
/// do not fit are skipped; a slice that is not a tag, or is cut short, gives what could be
/// read (nothing for a bad header). At most [`MAX_FRAMES`] frames are returned.
pub fn read_frames(tag: &[u8]) -> Vec<Frame> {
    let mut out = read_frames_and_lyrics(tag);
    out.retain(|f| f.id != "USLT");
    out
}

/// [`read_frames`] with the lyrics (`USLT`, laid out like `COMM`).
pub(crate) fn read_frames_and_lyrics(tag: &[u8]) -> Vec<Frame> {
    let mut out = Vec::new();
    walk(tag, &mut |id, data| {
        out.extend(decode_frame(id, data));
        out.len() < MAX_FRAMES
    });
    out
}

/// Calls `f` with the ID and the body of each frame that can be read, until it returns false.
fn walk(tag: &[u8], f: &mut dyn FnMut(&str, &[u8]) -> bool) {
    let Some(h) = tag.get(..10) else { return };
    let header: [u8; 10] = h.try_into().unwrap_or([0; 10]);
    let Some(total) = tag_len(&header) else {
        return;
    };
    let version = header[3];
    let flags = header[5];
    if !(2..=4).contains(&version) {
        return;
    }
    let footer = if version == 4 && flags & 0x10 != 0 {
        10
    } else {
        0
    };
    let end = (total - footer).min(tag.len()).min(MAX_TAG);
    let mut body = tag[10..end.max(10)].to_vec();
    if flags & 0x80 != 0 && version < 4 {
        body = unsync(&body); // v2.2 and v2.3: the whole tag is unsynchronised
    }
    let mut at = 0usize;
    if version >= 3 && flags & 0x40 != 0 {
        // Extended header: its size is synchsafe in 2.4, plain in 2.3 (not counting itself).
        let Some(sz) = body.get(..4) else { return };
        let n = if version == 4 {
            match synchsafe_in(sz) {
                Some(n) => n,
                None => return,
            }
        } else {
            // Done in u64 so a size near 2^32 cannot wrap on 32-bit targets.
            let n = 4 + u64::from(u32::from_be_bytes([sz[0], sz[1], sz[2], sz[3]]));
            match usize::try_from(n) {
                Ok(n) => n,
                Err(_) => return,
            }
        };
        if n > body.len() {
            return;
        }
        at = n;
    }
    let (idlen, hdr) = if version == 2 { (3, 6) } else { (4, 10) };
    while at.checked_add(hdr).is_some_and(|e| e <= body.len()) {
        let idb = &body[at..at + idlen];
        if idb[0] == 0 {
            break; // padding
        }
        if !idb
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            break;
        }
        let (size, fflags) = match version {
            2 => (
                body[at + 3..at + 6]
                    .iter()
                    .fold(0usize, |a, &x| (a << 8) | usize::from(x)),
                0u16,
            ),
            3 => (
                body[at + 4..at + 8]
                    .iter()
                    .fold(0usize, |a, &x| (a << 8) | usize::from(x)),
                u16::from_be_bytes([body[at + 8], body[at + 9]]),
            ),
            _ => match synchsafe_in(&body[at + 4..at + 8]) {
                Some(n) => (n, u16::from_be_bytes([body[at + 8], body[at + 9]])),
                None => break,
            },
        };
        let start = at + hdr;
        let Some(stop) = start.checked_add(size).filter(|&e| e <= body.len()) else {
            break;
        };
        at = stop;
        let mut data = &body[start..stop];
        let id = String::from_utf8_lossy(idb).into_owned();
        let id = if version == 2 {
            v22_id(idb).map_or(id, str::to_owned)
        } else {
            id
        };
        let (skip, mut frame_unsync) = match version {
            3 => (fflags & 0x00C0 != 0, false), // compression, encryption
            4 => (fflags & 0x000C != 0, fflags & 0x0002 != 0),
            _ => (false, false),
        };
        if skip {
            continue;
        }
        if version == 4 && fflags & 0x0001 != 0 {
            data = data.get(4..).unwrap_or(&[]); // data length indicator
        }
        if version == 4 && flags & 0x80 != 0 {
            frame_unsync = true;
        }
        let owned;
        if frame_unsync && version == 4 {
            owned = unsync(data);
            data = &owned;
        }
        if !f(&id, data) {
            return;
        }
    }
}

/// The frame for a common key (case-insensitive), or `None` for a TXXX frame.
fn frame_id(key: &str) -> Option<&'static [u8; 4]> {
    Some(match key.to_ascii_lowercase().as_str() {
        "title" => b"TIT2",
        "artist" => b"TPE1",
        "album" => b"TALB",
        "albumartist" | "album_artist" => b"TPE2",
        "track" | "tracknumber" => b"TRCK",
        "disc" | "discnumber" => b"TPOS",
        "date" | "year" => b"TDRC",
        "genre" => b"TCON",
        "composer" => b"TCOM",
        "comment" => b"COMM",
        _ => return None,
    })
}

fn synchsafe(n: usize) -> Result<[u8; 4]> {
    if n >= 1 << 28 {
        return Err(Error::invalid(ArgumentKind::Tag, "tag too large"));
    }
    Ok([
        (n >> 21) as u8 & 0x7f,
        (n >> 14) as u8 & 0x7f,
        (n >> 7) as u8 & 0x7f,
        n as u8 & 0x7f,
    ])
}

/// A minimal, deterministic ID3v2.4 tag holding `tags` in order, UTF-8 text frames with
/// synchsafe sizes, no padding. Keys: title, artist, album, albumartist, track, disc, date,
/// genre, composer, comment (case-insensitive); any other key becomes a `TXXX` frame with
/// that key as its description. Keys and values may not contain NUL; keys may not be empty.
pub fn write_v24_utf8(tags: &[(String, String)]) -> Result<Vec<u8>> {
    let mut frames = Vec::new();
    for (k, v) in tags {
        if k.is_empty() || k.contains('\0') || v.contains('\0') {
            return Err(Error::invalid(
                ArgumentKind::Tag,
                format!("tag {k:?}: empty key or NUL character"),
            ));
        }
        let (id, body): (&[u8; 4], Vec<u8>) = match frame_id(k) {
            Some(b"COMM") => {
                // encoding, language, empty description, text
                let mut b = vec![3, b'e', b'n', b'g', 0];
                b.extend_from_slice(v.as_bytes());
                (b"COMM", b)
            }
            Some(id) => {
                let mut b = vec![3];
                b.extend_from_slice(v.as_bytes());
                (id, b)
            }
            None => {
                let mut b = vec![3];
                b.extend_from_slice(k.as_bytes());
                b.push(0);
                b.extend_from_slice(v.as_bytes());
                (b"TXXX", b)
            }
        };
        frames.extend_from_slice(id);
        frames.extend_from_slice(&synchsafe(body.len())?);
        frames.extend_from_slice(&[0, 0]);
        frames.extend_from_slice(&body);
    }
    let mut out = b"ID3\x04\x00\x00".to_vec();
    out.extend_from_slice(&synchsafe(frames.len())?);
    out.extend_from_slice(&frames);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs() -> Vec<(String, String)> {
        vec![
            ("Title".into(), "Fire and Water".into()),
            ("artist".into(), "Ünïcode".into()),
            ("comment".into(), "c".into()),
            ("SOURCE".into(), "SACD".into()),
        ]
    }

    #[test]
    fn writer_bytes() {
        let t = write_v24_utf8(&pairs()).unwrap();
        assert_eq!(&t[..6], b"ID3\x04\x00\x00");
        assert_eq!(&t[10..14], b"TIT2");
        assert_eq!(&t[14..18], &[0, 0, 0, 15]);
        assert_eq!(&t[20..35], b"\x03Fire and Water");
        assert!(t.windows(9).any(|w| w == b"COMM\x00\x00\x00\x06\x00"));
        assert!(t.windows(12).any(|w| w == b"\x03SOURCE\x00SACD"));
        assert_eq!(tag_len(t[..10].try_into().unwrap()), Some(t.len()));
    }

    #[test]
    fn writer_rejects_bad_keys() {
        assert!(write_v24_utf8(&[(String::new(), "x".into())]).is_err());
        assert!(write_v24_utf8(&[("a\0b".into(), "x".into())]).is_err());
        assert!(write_v24_utf8(&[("title".into(), "x\0".into())]).is_err());
    }

    #[test]
    fn reads_what_the_writer_wrote() {
        let f = read_frames(&write_v24_utf8(&pairs()).unwrap());
        assert_eq!(f.len(), 4);
        assert_eq!(
            (f[0].id.as_str(), f[0].text.clone()),
            ("TIT2", vec!["Fire and Water".to_string()])
        );
        assert_eq!(f[1].text, ["Ünïcode"]);
        assert_eq!(f[2].id, "COMM");
        assert_eq!(f[2].text, ["c"]);
        assert_eq!(
            (f[3].id.as_str(), f[3].description.as_deref()),
            ("TXXX", Some("SOURCE"))
        );
        assert_eq!(f[3].text, ["SACD"]);
    }

    #[test]
    fn reads_v23_utf16_and_v22_latin1() {
        // v2.3: TIT2, UTF-16 with a little-endian BOM, "Aé".
        let body = [1u8, 0xFF, 0xFE, b'A', 0, 0xE9, 0, 0, 0];
        let mut t = b"ID3\x03\x00\x00".to_vec();
        let mut fr = b"TIT2".to_vec();
        fr.extend_from_slice(&(body.len() as u32).to_be_bytes());
        fr.extend_from_slice(&[0, 0]);
        fr.extend_from_slice(&body);
        t.extend_from_slice(&[0, 0, 0, fr.len() as u8]);
        t.extend_from_slice(&fr);
        assert_eq!(read_frames(&t)[0].text, ["Aé"]);
        // v2.2: TT2 Latin-1.
        let mut t = b"ID3\x02\x00\x00".to_vec();
        let fr = [b'T', b'T', b'2', 0, 0, 4, 0, b'a', 0xE9, b'z'];
        t.extend_from_slice(&[0, 0, 0, fr.len() as u8]);
        t.extend_from_slice(&fr);
        let f = read_frames(&t);
        assert_eq!(
            (f[0].id.as_str(), f[0].text.clone()),
            ("TIT2", vec!["aéz".to_string()])
        );
    }

    #[test]
    fn v24_multiple_values_and_unsync() {
        let mut t = b"ID3\x04\x00\x00".to_vec();
        let body = [3u8, b'a', 0, b'b'];
        let mut fr = b"TPE1".to_vec();
        fr.extend_from_slice(&[0, 0, 0, body.len() as u8, 0, 0]);
        fr.extend_from_slice(&body);
        t.extend_from_slice(&[0, 0, 0, fr.len() as u8]);
        t.extend_from_slice(&fr);
        assert_eq!(read_frames(&t)[0].text, ["a", "b"]);
        assert_eq!(unsync(&[0xFF, 0, 1, 0xFF, 0xFF, 0]), [0xFF, 1, 0xFF, 0xFF]);
    }

    #[test]
    fn hostile_input_does_not_panic() {
        assert!(read_frames(b"").is_empty());
        assert!(read_frames(b"ID3").is_empty());
        assert!(read_frames(b"ID3\x04\x00\x00\x7F\x7F\x7F\x7F").is_empty());
        // A frame size past the end.
        let mut t = b"ID3\x04\x00\x00\x00\x00\x00\x10TIT2\x7F\x7F\x7F\x7F\x00\x00\x03".to_vec();
        assert!(read_frames(&t).is_empty());
        // Every prefix and a flipped byte of a good tag.
        let good = write_v24_utf8(&pairs()).unwrap();
        for n in 0..good.len() {
            let _ = read_frames(&good[..n]);
            t = good.clone();
            t[n] ^= 0xFF;
            let _ = read_frames(&t);
        }
    }

    #[test]
    fn v23_extended_header_size_near_u32_max_gives_no_frames() {
        for sz in [[0xFF; 4], [0xFF, 0xFF, 0xFF, 0xFC], [0x80, 0, 0, 0]] {
            let mut t = b"ID3\x03\x00\x40\x00\x00\x00\x20".to_vec();
            t.extend_from_slice(&sz);
            t.resize(10 + 32, 0);
            assert!(read_frames(&t).is_empty());
        }
    }
}
