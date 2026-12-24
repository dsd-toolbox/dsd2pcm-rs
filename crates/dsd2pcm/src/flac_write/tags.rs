//! From an ID3v2 tag, as DSF files carry it, to what a FLAC file holds: Vorbis comments and
//! pictures. The tag is untrusted input: whatever it holds, the result is one that
//! [`super::FlacWriter`] accepts, and what does not fit is left out.

use super::picture::{picture_size, MAX_PICTURE_BYTES};
use super::{MASK_KEY, MAX_TAGS, MAX_TAG_BYTES};
use crate::id3::{self, Frame, Picture};

/// The text and the pictures of the ID3v2 tag `tag` for [`super::FlacOptions::tags`] and
/// [`super::FlacOptions::pictures`], under the usual names (`TITLE`, `ARTIST`, `TRACKNUMBER` and so
/// on; an ID3 text without one keeps its frame ID). [`super::FlacWriter`] accepts the result whatever
/// `tag` holds; what it would refuse is left out. With `gain_changed` the ReplayGain values are
/// left out too: they hold for the level of the source.
pub fn tags_from_id3(tag: &[u8], gain_changed: bool) -> (Vec<(String, String)>, Vec<Picture>) {
    let mut c = Comments::default();
    let frames = id3::read_frames_and_lyrics(tag);
    let year = Year::of(&frames);
    for f in &frames {
        c.frame(f, &year);
    }
    if gain_changed {
        c.list
            .retain(|(k, _)| !k.to_ascii_uppercase().starts_with("REPLAYGAIN_"));
    }
    (c.list, pictures(tag))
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

/// The genres in one `TCON` value: `(17)`, `(4)Eurodisco`, `(51)(39)`, a number, or a text.
fn genres(value: &str) -> Vec<String> {
    let named = |n: &str| n.parse::<usize>().ok().and_then(|n| GENRES.get(n));
    if let Some(g) = named(value.trim()) {
        return vec![(*g).to_owned()];
    }
    let mut out = Vec::new();
    let mut rest = value;
    while let Some((n, after)) = rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
        match (named(n), n) {
            // A text after the number refines it: `(4)Eurodisco` is Eurodisco.
            (Some(g), _) if after.is_empty() || after.starts_with('(') => out.push((*g).to_owned()),
            (Some(_), _) => {}
            (None, "RX") => out.push("Remix".into()),
            (None, "CR") => out.push("Cover".into()),
            _ => break,
        }
        rest = after;
    }
    // `((` stands for a text that starts with a parenthesis.
    let text = rest.strip_prefix('(').filter(|r| r.starts_with('('));
    let text = text.unwrap_or(rest);
    if !text.is_empty() {
        out.push(text.to_owned());
    }
    out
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
    bytes: usize,
}

impl Comments {
    fn add(&mut self, key: &str, value: &str) {
        let value = value.trim_end_matches(['\0', '\n', '\r']);
        if key.is_empty() || value.is_empty() || value.contains('\0') {
            return;
        }
        if key.eq_ignore_ascii_case(MASK_KEY) {
            return; // the writer's own: a foreign value could name wrong speakers
        }
        let size = key.len() + 1 + value.len();
        if self.list.len() == MAX_TAGS || self.bytes + size > MAX_TAG_BYTES {
            return;
        }
        let entry = (key.to_owned(), value.to_owned());
        if self.list.contains(&entry) {
            return;
        }
        self.bytes += size;
        self.list.push(entry);
    }

    /// `3/12`: the number and, after the slash, the total.
    fn number_of(&mut self, value: &str, number: &str, total: &str) {
        let (n, t) = value.split_once('/').unwrap_or((value, ""));
        self.add(number, n.trim());
        self.add(total, t.trim());
    }

    fn frame(&mut self, f: &Frame, year: &Year) {
        for v in &f.text {
            match f.id.as_str() {
                "TRCK" => self.number_of(v, "TRACKNUMBER", "TRACKTOTAL"),
                "TPOS" => self.number_of(v, "DISCNUMBER", "DISCTOTAL"),
                "TCON" => genres(v).iter().for_each(|g| self.add("GENRE", g)),
                "TYER" => self.add("DATE", year.full.as_deref().unwrap_or(v)),
                "TDAT" if year.full.is_some() => {}
                "USLT" => self.add("LYRICS", v),
                // About the source file, and no longer true: its length, size and kind.
                "TLEN" | "TSIZ" | "TFLT" | "TDLY" => {}
                "TXXX" | "COMM" => {
                    let key = free_name(f.description.as_deref().unwrap_or(""));
                    let plain = if f.id == "COMM" { "COMMENT" } else { "TXXX" };
                    self.add(if key.is_empty() { plain } else { &key }, v);
                }
                id => self.add(name(id).unwrap_or(id), v),
            }
        }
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
