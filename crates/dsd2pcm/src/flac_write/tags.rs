//! From an ID3v2 tag, as DSF files carry it, to what a FLAC file holds: Vorbis comments and
//! pictures. The tag is untrusted input: whatever it holds, the result is one that
//! [`super::FlacWriter`] accepts, and what does not fit is left out.

use super::picture::{picture_size, MAX_PICTURE_BYTES};
use super::{MASK_KEY, MAX_TAGS, MAX_TAG_BYTES};
use crate::id3::{self, Frame, Picture};
use std::collections::HashSet;

/// Most values of a tag that are looked at, kept or not: a tag of 16 MiB can hold millions, and
/// this runs before the conversion reports progress or can be cancelled.
const MAX_LOOKED: usize = 4 * MAX_TAGS;

/// The text and the pictures of the ID3v2 tag `tag` for [`super::FlacOptions::tags`] and
/// [`super::FlacOptions::pictures`], under the usual names (`TITLE`, `ARTIST`, `TRACKNUMBER` and so
/// on; an ID3 text without one keeps its frame ID). [`super::FlacWriter`] accepts the result whatever
/// `tag` holds; what it would refuse is left out. With `gain_changed` the ReplayGain values are
/// left out too: they hold for the level of the source.
pub fn tags_from_id3(tag: &[u8], gain_changed: bool) -> (Vec<(String, String)>, Vec<Picture>) {
    let mut list = comments(tag).list;
    if gain_changed {
        list.retain(|(k, _)| !k.to_ascii_uppercase().starts_with("REPLAYGAIN_"));
    }
    (list, pictures(tag))
}

fn comments(tag: &[u8]) -> Comments {
    let mut c = Comments::default();
    let frames = id3::read_frames_and_lyrics(tag);
    let year = Year::of(&frames);
    for f in &frames {
        if !c.frame(f, &year) {
            break;
        }
    }
    c
}

/// The recording date of a v2.2 or v2.3 tag, which has it in up to two frames.
struct Year {
    /// `TYER` with the day and the month of `TDAT` (DDMM), as `YYYY-MM-DD`.
    full: Option<String>,
}

impl Year {
    fn of(frames: &[Frame]) -> Year {
        let one = |id: &str| {
            let f = frames.iter().find(|f| f.id == id)?;
            f.text.first().map(|t| t.trim())
        };
        let digits = |t: &str| t.len() == 4 && t.bytes().all(|b| b.is_ascii_digit());
        let full = match (one("TYER"), one("TDAT")) {
            (Some(y), Some(d)) if digits(y) && digits(d) => {
                let (day, month) = d.split_at(2);
                let valid = ("01"..="31").contains(&day) && ("01"..="12").contains(&month);
                valid.then(|| format!("{y}-{month}-{day}"))
            }
            _ => None,
        };
        Year { full }
    }
}

/// The usual comment name of an ID3v2 text frame.
fn name(id: &str) -> Option<&'static str> {
    Some(match id {
        "TIT1" => "GROUPING",
        "TIT2" => "TITLE",
        "TIT3" => "SUBTITLE",
        "TPE1" => "ARTIST",
        "TPE2" => "ALBUMARTIST",
        "TPE3" => "CONDUCTOR",
        "TPE4" => "REMIXER",
        "TALB" => "ALBUM",
        "TSST" => "DISCSUBTITLE",
        "TCOM" => "COMPOSER",
        "TEXT" => "LYRICIST",
        "TCON" => "GENRE",
        "TDRC" | "TYER" => "DATE",
        "TDOR" | "TORY" => "ORIGINALDATE",
        "TDRL" => "RELEASEDATE",
        "TPUB" => "LABEL",
        "TCOP" => "COPYRIGHT",
        "TSRC" => "ISRC",
        "TENC" => "ENCODEDBY",
        "TBPM" => "BPM",
        "TKEY" => "KEY",
        "TLAN" => "LANGUAGE",
        "TMED" => "MEDIA",
        "TMOO" => "MOOD",
        "TCMP" => "COMPILATION",
        "TSOT" => "TITLESORT",
        "TSOP" => "ARTISTSORT",
        "TSOA" => "ALBUMSORT",
        "TSO2" => "ALBUMARTISTSORT",
        "TSOC" => "COMPOSERSORT",
        _ => return None,
    })
}

/// The genres that ID3v2.3 names by number (its Appendix A, 0 to 79).
const GENRES: [&str; 80] = [
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "AlternRock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychedelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
];

/// Calls `each` with the genres in one `TCON` value, until it returns false: `(17)`,
/// `(4)Eurodisco`, `(51)(39)`, a number, or a text.
fn genres(value: &str, each: &mut dyn FnMut(&str) -> bool) -> bool {
    let named = |n: &str| n.parse::<usize>().ok().and_then(|n| GENRES.get(n).copied());
    if let Some(g) = named(value.trim()) {
        return each(g);
    }
    let mut rest = value;
    while let Some((n, after)) = rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
        let genre = match (named(n), n) {
            // A text after the number refines it: `(4)Eurodisco` is Eurodisco.
            (Some(g), _) => (after.is_empty() || after.starts_with('(')).then_some(g),
            (None, "RX") => Some("Remix"),
            (None, "CR") => Some("Cover"),
            _ => break,
        };
        if genre.is_some_and(|g| !each(g)) {
            return false;
        }
        rest = after;
    }
    // `((` stands for a text that starts with a parenthesis.
    let text = rest.strip_prefix('(').filter(|r| r.starts_with('('));
    let text = text.unwrap_or(rest);
    text.is_empty() || each(text)
}

/// A comment name from a free description: upper-case ASCII, other characters as `_`.
fn free_name(description: &str) -> String {
    let c = |c: char| match c {
        '=' | '\u{7E}'.. | '\0'..='\u{1F}' => '_',
        c => c.to_ascii_uppercase(),
    };
    description.trim().chars().take(256).map(c).collect()
}

#[derive(Default)]
struct Comments {
    list: Vec<(String, String)>,
    /// What is in `list`, to find a repeated value at once.
    seen: HashSet<(String, String)>,
    bytes: usize,
    /// The values looked at so far, those left out included.
    looked: usize,
}

impl Comments {
    /// Adds a value if it can be kept. False when enough has been looked at: the rest of the
    /// tag is left out.
    fn add(&mut self, key: &str, value: &str) -> bool {
        self.looked += 1;
        if self.looked > MAX_LOOKED || self.list.len() == MAX_TAGS {
            return false;
        }
        let value = value.trim_end_matches(['\0', '\n', '\r']);
        let size = key.len() + 1 + value.len();
        if key.is_empty()
            || value.is_empty()
            || value.contains('\0')
            // The writer's own: a foreign value could name wrong speakers.
            || key.eq_ignore_ascii_case(MASK_KEY)
            || self.bytes + size > MAX_TAG_BYTES
        {
            return true;
        }
        let entry = (key.to_owned(), value.to_owned());
        if self.seen.insert(entry.clone()) {
            self.bytes += size;
            self.list.push(entry);
        }
        true
    }

    /// `3/12`: the number and, after the slash, the total.
    fn number_of(&mut self, value: &str, number: &str, total: &str) -> bool {
        let (n, t) = value.split_once('/').unwrap_or((value, ""));
        self.add(number, n.trim()) && self.add(total, t.trim())
    }

    /// Adds the values of one frame; false as in [`Comments::add`]. A frame has up to 256 values
    /// and a description of any length, so what does not depend on the value is done once.
    fn frame(&mut self, f: &Frame, year: &Year) -> bool {
        let id = f.id.as_str();
        let described = match id {
            "TXXX" | "COMM" => free_name(f.description.as_deref().unwrap_or("")),
            _ => String::new(),
        };
        let key = match id {
            _ if !described.is_empty() => described.as_str(),
            "COMM" => "COMMENT",
            "USLT" => "LYRICS",
            "TYER" => "DATE",
            _ => name(id).unwrap_or(id),
        };
        f.text.iter().all(|v| match id {
            "TRCK" => self.number_of(v, "TRACKNUMBER", "TRACKTOTAL"),
            "TPOS" => self.number_of(v, "DISCNUMBER", "DISCTOTAL"),
            "TCON" => genres(v, &mut |g| self.add(key, g)),
            "TYER" => self.add(key, year.full.as_deref().unwrap_or(v)),
            "TDAT" if year.full.is_some() => true,
            // About the source file, and no longer true: its length, size and kind.
            "TLEN" | "TSIZ" | "TFLT" | "TDLY" => true,
            _ => self.add(key, v),
        })
    }
}

fn pictures(tag: &[u8]) -> Vec<Picture> {
    let mut out: Vec<Picture> = Vec::new();
    for mut p in id3::read_pictures(tag) {
        // FLAC allows one file icon of each kind (1 and 2).
        let second_icon = matches!(p.kind, 1 | 2) && out.iter().any(|q| q.kind == p.kind);
        if second_icon || out.contains(&p) {
            continue;
        }
        p.description.retain(|c| c != '\0');
        if picture_size(&p) <= MAX_PICTURE_BYTES {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ID3v2.3 tag of text frames.
    fn tag(frames: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (id, text) in frames {
            body.extend(id.as_bytes());
            body.extend((text.len() as u32 + 1).to_be_bytes());
            body.extend([0, 0, 0]); // flags, then the encoding: Latin-1
            body.extend(text);
        }
        let n = body.len();
        let mut t = b"ID3\x03\0\0".to_vec();
        t.extend([21, 14, 7, 0].map(|s| (n >> s) as u8 & 0x7F));
        t.extend(body);
        t
    }

    /// Tags of nearly 16 MiB, the largest that the DSF reader loads, each made to have something
    /// long done again and again: for every value, every frame, every genre or every picture.
    fn hostile() -> Vec<(&'static str, Vec<u8>)> {
        let size = 16_000_000;
        let values = |n: usize| "x\0".repeat(n).into_bytes();
        let long = |c: &str| c.repeat(size - 2_000).into_bytes();
        let distinct: Vec<u8> = (0..4095)
            .flat_map(|i| format!("v{i:04}\0").into_bytes())
            .collect();
        // 256 values a frame, which is all that the reader takes from one.
        let fill = |n: usize| -> Vec<(&str, Vec<u8>)> {
            let part = |i: usize| distinct[(i % 15) * 1536..][..1536].to_vec();
            (0..n).map(|i| ("TPE1", part(i))).collect()
        };
        let mut late = fill(16);
        late.push(("TCON", b"(1)".repeat(size / 3 - 10_000)));
        // Pictures that differ in their last byte only.
        let pictures: Vec<_> = (0..64u8)
            .map(|i| {
                let mut p = b"image/png\0\x03\0".to_vec();
                p.extend(vec![7; size / 64 - 100]);
                p.push(i);
                ("APIC", p)
            })
            .collect();
        let icons: Vec<_> = (0..1000)
            .map(|_| {
                (
                    "APIC",
                    [&b"image/png\0\x01"[..], &vec![b'd'; 15_900], b"\0x"].concat(),
                )
            })
            .collect();
        let mut jpeg = b"image/jpeg\0\x03\0\xFF\xD8".to_vec();
        jpeg.extend(b"\xFF\xFE\0\x02".repeat(size / 4 - 100));
        vec![
            ("one genre", tag(&[("TCON", b"(1)".repeat(size / 3))])),
            (
                "five genres",
                tag(&[("TCON", b"(1)(2)(3)(4)(5)".repeat(size / 15))]),
            ),
            ("one genre after 3,840 values", tag(&late)),
            ("the same values", tag(&fill(4096))),
            (
                "a long blank description",
                tag(&[("TXXX", [long(" "), b"\0".to_vec(), values(255)].concat())]),
            ),
            (
                "a long description",
                tag(&[("TXXX", [long("d"), b"\0".to_vec(), values(255)].concat())]),
            ),
            (
                "a long description of a comment",
                tag(&[(
                    "COMM",
                    [b"eng".to_vec(), long(" "), b"\0x".to_vec()].concat(),
                )]),
            ),
            ("open parentheses", tag(&[("TCON", long("("))])),
            (
                "a long number",
                tag(&[("TCON", [&b"("[..], &long("0"), b"1)"].concat())]),
            ),
            (
                "blank genres",
                tag(&[("TCON", [long(" "), b"\0".to_vec(), values(255)].concat())]),
            ),
            ("line ends", tag(&[("TIT2", long("\n"))])),
            ("slashes", tag(&[("TRCK", long("/"))])),
            (
                "blank years",
                tag(&[
                    ("TYER", [long(" "), b"\0".to_vec(), values(255)].concat()),
                    ("TDAT", b"1708".to_vec()),
                ]),
            ),
            ("pictures alike", tag(&pictures)),
            ("1,000 icons", tag(&icons)),
            ("a JPEG of empty segments", tag(&[("APIC", jpeg)])),
            (
                "a million frames",
                tag(&vec![("PRIV", Vec::new()); size / 11]),
            ),
        ]
    }

    /// The work before the first sample is in proportion to the size of the tag, whatever it
    /// holds. The measure is one plain pass over the same tag, so that a loaded machine slows
    /// both. Faults planted for it, and found: a repeated value looked up in the whole list, and a
    /// description prepared again for every value.
    #[test]
    #[cfg_attr(miri, ignore = "tags of 16 MiB")]
    fn hostile_tags_cost_little() {
        for (what, t) in hostile() {
            let at = std::time::Instant::now();
            let frames = id3::read_frames_and_lyrics(&t).len() + id3::read_pictures(&t).len();
            let pass = at.elapsed().as_secs_f64();
            let c = comments(&t);
            let at = std::time::Instant::now();
            let (tags, pictures) = tags_from_id3(&t, false);
            let o = super::super::FlacOptions {
                tags,
                pictures,
                ..Default::default()
            };
            let out = std::io::Cursor::new(Vec::new());
            super::super::FlacWriter::with_options(out, super::super::FlacBits::B24, 2, 88_200, &o)
                .unwrap();
            let took = at.elapsed().as_secs_f64();
            eprintln!("{what}: {frames} frames, one pass {pass:.3} s, all {took:.3} s");
            assert!(c.looked <= MAX_LOOKED + 1, "{what}: {}", c.looked);
            assert!(pass < 10.0, "{what}: one pass takes {pass:.3} s");
            assert!(
                took < 25.0 * pass + 0.5,
                "{what}: {took:.3} s, one pass is {pass:.3} s"
            );
        }
    }

    /// The bound does not touch a large but honest tag: 3,000 different values all arrive, and
    /// a genre after many repeated ones is still found below the bound.
    #[test]
    fn honest_tags_are_complete() {
        let values: Vec<String> = (0..3000).map(|i| format!("value {i}")).collect();
        let frames: Vec<_> = values
            .chunks(200)
            .map(|c| ("TPE1", c.join("\0").into_bytes()))
            .collect();
        assert_eq!(comments(&tag(&frames)).list.len(), 3000);
        let mut many = b"(1)".repeat(10_000);
        many.extend(b"(17)");
        let list = comments(&tag(&[("TCON", many)])).list;
        let genres: Vec<&str> = list.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(genres, ["Classic Rock", "Rock"]);
    }
}
