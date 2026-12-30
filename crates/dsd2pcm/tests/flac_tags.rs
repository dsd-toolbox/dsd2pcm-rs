//! Tags and pictures of a DSF file in the FLAC file made from it. The judge is `metaflac`, the
//! reference tool, where it is installed (`DSD2PCM_NEED_FLAC` makes it a must), and a reader of
//! this test's own that knows nothing of the writer.
#![cfg(all(feature = "flac", feature = "flac-encode"))]

use dsd2pcm::{convert_file_to, dsf::DsfWriter, io::DsdWrite, OutputFormat, OutputOptions};
use dsd2pcm::{PcmOptions, PcmRate};
use std::io::Cursor;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x02\x58\0\0\x01\x90\x08\x02\0\0\0\xAA\xBB\xCC\xDDthe picture's bytes \xFF\0\xFF\xE0\0";
const JPEG: &[u8] = b"\xFF\xD8\xFF\xC0\0\x11\x08\0\x20\0\x40\x03 more \0\0 bytes";

/// One ID3v2.`v` frame.
fn frame(v: u8, id: &str, body: &[u8]) -> Vec<u8> {
    let n = body.len() as u32;
    let mut f = id.as_bytes().to_vec();
    match v {
        2 => f.extend(&n.to_be_bytes()[1..]),
        3 => f.extend(n.to_be_bytes()),
        _ => f.extend([21, 14, 7, 0].map(|s| (n >> s) as u8 & 0x7F)),
    }
    if v > 2 {
        f.extend([0, 0]);
    }
    f.extend(body);
    f
}

fn tag(v: u8, frames: &[Vec<u8>]) -> Vec<u8> {
    let body = frames.concat();
    let n = body.len() as u32;
    let mut t = vec![b'I', b'D', b'3', v, 0, 0];
    t.extend([21, 14, 7, 0].map(|s| (n >> s) as u8 & 0x7F));
    t.extend(body);
    t
}

/// A text body: UTF-16 with a byte order mark before v2.4, else UTF-8.
fn text(v: u8, values: &[&str]) -> Vec<u8> {
    if v == 4 {
        return [&[3][..], values.join("\0").as_bytes()].concat();
    }
    let mut b = vec![1];
    for (i, s) in values.iter().enumerate() {
        if i > 0 {
            b.extend([0, 0]);
        }
        b.extend([0xFF, 0xFE]);
        b.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    }
    b
}

fn picture(kind: u8, mime: &str, description: &str, data: &[u8]) -> Vec<u8> {
    let mut b = vec![3];
    b.extend(mime.as_bytes());
    b.extend([0, kind]);
    b.extend(description.as_bytes());
    b.push(0);
    b.extend(data);
    b
}

fn dsf(path: &Path, id3: Option<Vec<u8>>) {
    let mut w = DsfWriter::new(Cursor::new(Vec::new()), 2, 2_822_400, None).unwrap();
    w.set_metadata(id3);
    w.write_bytes(&[vec![0x69; 8192], vec![0x96; 8192]])
        .unwrap();
    w.finish(8192 * 8).unwrap();
    std::fs::write(path, w.into_inner().into_inner()).unwrap();
}

/// What is in a file: comments in order, pictures as (kind, mime, description, width, height,
/// bits, data).
type Pic = (u32, String, String, u32, u32, u32, Vec<u8>);
#[derive(Debug, PartialEq, Clone)]
struct Meta {
    comments: Vec<String>,
    pictures: Vec<Pic>,
}

/// Converts and reads the metadata back with both readers; the audio of the file is `audio`.
fn convert(id3: Option<Vec<u8>>, gain: f64, out_opts: OutputOptions) -> (Meta, Vec<u8>) {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("i.dsf"), d.path().join("o.flac"));
    dsf(&i, id3);
    let mut opts = PcmOptions::new(PcmRate::Hz88200);
    opts.gain_db = gain;
    let out = out_opts.with_format(OutputFormat::Flac);
    let mut p = prodash::progress::Discard;
    convert_file_to(&i, &o, &opts, &out, &mut p, &AtomicBool::new(false)).unwrap();
    let f = std::fs::read(&o).unwrap();
    let (meta, audio) = blocks(&f);
    if let Some(m) = metaflac(&o) {
        assert_eq!(m, meta, "metaflac reads something else");
    }
    // A decoder that is not ours reads the file to its end.
    let mut r = claxon::FlacReader::new(Cursor::new(&f)).unwrap();
    assert_eq!(r.samples().filter(|s| s.is_ok()).count(), 2 * 2048);
    (meta, audio)
}

/// Takes the next `n` bytes, or a length-prefixed text.
struct Take<'a>(&'a [u8]);
impl Take<'_> {
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        let (a, rest) = self.0.split_at(n);
        self.0 = rest;
        a.to_vec()
    }
    fn le(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
    fn be(&mut self) -> u32 {
        u32::from_be_bytes(self.bytes(4).try_into().unwrap())
    }
    fn text(&mut self, n: u32) -> String {
        String::from_utf8(self.bytes(n as usize)).unwrap()
    }
}

/// The metadata blocks of a FLAC file, and what follows them.
fn blocks(f: &[u8]) -> (Meta, Vec<u8>) {
    let mut m = Meta {
        comments: vec![],
        pictures: vec![],
    };
    let mut rest = Take(&f[4..]);
    loop {
        let head = rest.be();
        let (kind, last) = (head >> 24 & 0x7F, head >> 31 == 1);
        let body = rest.bytes(head as usize & 0xFF_FFFF);
        let mut b = Take(&body);
        match kind {
            0 => drop(b.bytes(34)),
            4 => {
                let n = b.le();
                b.text(n);
                for _ in 0..b.le() {
                    let n = b.le();
                    m.comments.push(b.text(n));
                }
            }
            6 => {
                let kind = b.be();
                let n = b.be();
                let mime = b.text(n);
                let n = b.be();
                let description = b.text(n);
                let (w, h, bits, _) = (b.be(), b.be(), b.be(), b.be());
                let n = b.be() as usize;
                m.pictures
                    .push((kind, mime, description, w, h, bits, b.bytes(n)));
            }
            k => panic!("block of type {k}"),
        }
        assert!(b.0.is_empty(), "block {kind} is longer than its content");
        if last {
            return (m, rest.0.to_vec());
        }
    }
}

/// The same as `metaflac` reads it; `None` where the tool is not installed.
fn metaflac(file: &Path) -> Option<Meta> {
    if Command::new("metaflac").arg("--version").output().is_err() {
        let need = std::env::var_os("DSD2PCM_NEED_FLAC").is_some();
        // The Windows archive that CI unpacks has metaflac.exe beside flac.exe.
        assert!(!need, "the `metaflac` tool is not installed");
        return None;
    }
    let run = |args: &[&str]| {
        let o = Command::new("metaflac")
            .args(args)
            .arg(file)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        o.stdout
    };
    // Into files, not to standard output, which Windows may change on the way.
    let export = |what: &str, args: &[&str]| {
        let f = file.with_extension(what);
        let to = format!("--export-{what}-to={}", f.display());
        run(&[args, &[to.as_str()]].concat());
        std::fs::read(&f).unwrap()
    };
    let tags = String::from_utf8(export("tags", &["--no-utf8-convert"])).unwrap();
    let list = run(&["--list", "--no-utf8-convert", "--block-type=PICTURE"]);
    let list = String::from_utf8_lossy(&list).into_owned();
    let mut pictures = Vec::new();
    for block in list.split("METADATA block #").skip(1) {
        let get = |key: &str| {
            let l = block.lines().find_map(|l| l.trim().strip_prefix(key));
            l.unwrap_or_else(|| panic!("no {key} in {block}"))
                .trim()
                .to_owned()
        };
        let number = |key: &str| {
            let v = get(key);
            v.split(' ').next().unwrap().parse::<u32>().unwrap()
        };
        let number_last = |key: &str| {
            let l = block
                .lines()
                .filter_map(|l| l.trim().strip_prefix(key))
                .next_back();
            l.unwrap()
                .trim()
                .split(' ')
                .next()
                .unwrap()
                .parse::<u32>()
                .unwrap()
        };
        let n = format!("--block-number={}", block.lines().next().unwrap().trim());
        let data = export("picture", &[n.as_str()]);
        pictures.push((
            // "type: 6 (PICTURE)" is the block's, "type: 3 (Cover (front))" the picture's.
            number_last("type:"),
            get("MIME type:"),
            get("description:"),
            number("width:"),
            number("height:"),
            number("depth:"),
            data,
        ));
    }
    Some(Meta {
        comments: tags.lines().map(str::to_owned).collect(),
        pictures,
    })
}

/// A full album tag of every ID3 version gives the same FLAC tags, both covers unchanged.
#[test]
fn text_and_pictures_of_every_version() {
    for v in [2u8, 3, 4] {
        let t = |id22: &str, id: &str, values: &[&str]| {
            frame(v, if v == 2 { id22 } else { id }, &text(v, values))
        };
        let pic = |kind: u8, said22: &str, mime: &str, d: &str, data: &[u8]| {
            if v == 2 {
                let b = [
                    &[0][..],
                    said22.as_bytes(),
                    &[kind],
                    d.as_bytes(),
                    &[0],
                    data,
                ]
                .concat();
                frame(v, "PIC", &b)
            } else {
                // UTF-8 is new in v2.4; this description is ASCII, the same bytes in Latin-1.
                let mut b = picture(kind, mime, d, data);
                b[0] = if v == 4 { 3 } else { 0 };
                frame(v, "APIC", &b)
            }
        };
        let year = if v == 4 {
            frame(v, "TDRC", &text(v, &["1959-08-17"]))
        } else {
            [t("TYE", "TYER", &["1959"]), t("TDA", "TDAT", &["1708"])].concat()
        };
        let id3 = tag(
            v,
            &[
                t(
                    "TT2",
                    "TIT2",
                    &["Blue in Green \u{2013} \u{65E5}\u{672C}\u{8A9E} \u{1F3B5}"],
                ),
                t("TP1", "TPE1", &["Miles Davis", "Bill Evans"]),
                t("TAL", "TALB", &["Kind of Blue = \"1\""]),
                t("TP2", "TPE2", &["Miles Davis"]),
                t("TRK", "TRCK", &["3/5"]),
                t("TPA", "TPOS", &["1/2"]),
                year,
                t("TCO", "TCON", &["(8)"]),
                t("TCM", "TCOM", &["Davis"]),
                pic(3, "PNG", "image/png", "front", PNG),
                pic(4, "JPG", "image/jpg", "", JPEG),
            ],
        );
        let (m, _) = convert(Some(id3), 0.0, OutputOptions::default());
        assert_eq!(
            m.comments,
            [
                "TITLE=Blue in Green \u{2013} \u{65E5}\u{672C}\u{8A9E} \u{1F3B5}",
                "ARTIST=Miles Davis",
                "ARTIST=Bill Evans",
                "ALBUM=Kind of Blue = \"1\"",
                "ALBUMARTIST=Miles Davis",
                "TRACKNUMBER=3",
                "TRACKTOTAL=5",
                "DISCNUMBER=1",
                "DISCTOTAL=2",
                "DATE=1959-08-17",
                "GENRE=Jazz",
                "COMPOSER=Davis",
            ],
            "v2.{v}"
        );
        let want: [Pic; 2] = [
            (
                3,
                "image/png".into(),
                "front".into(),
                600,
                400,
                24,
                PNG.into(),
            ),
            (
                4,
                "image/jpeg".into(),
                String::new(),
                64,
                32,
                24,
                JPEG.into(),
            ),
        ];
        assert_eq!(m.pictures, want, "v2.{v}");
    }
}

/// The audio, its MD5 and its frames are the same with tags, without them and with them
/// turned off; and turned off means none.
#[test]
fn tags_do_not_touch_the_audio() {
    let id3 = tag(
        4,
        &[
            frame(4, "TIT2", &text(4, &["T"])),
            frame(4, "APIC", &picture(3, "image/png", "", PNG)),
        ],
    );
    let (with, a) = convert(Some(id3.clone()), 0.0, OutputOptions::default());
    let (off, b) = convert(Some(id3), 0.0, OutputOptions::default().with_no_tags(true));
    let (none, c) = convert(None, 0.0, OutputOptions::default());
    assert_eq!((with.comments.len(), with.pictures.len()), (1, 1));
    assert_eq!(off, none);
    assert!(off.comments.is_empty() && off.pictures.is_empty());
    assert!(a == b && b == c, "the frames differ");
}

/// Names without a common translation, several values, descriptions, lyrics, genres.
#[test]
fn less_common_frames() {
    let t = |id: &str, values: &[&str]| frame(4, id, &text(4, values));
    let lang = |id: &str, d: &str, s: &str| {
        frame(
            4,
            id,
            &[b"\x03eng", d.as_bytes(), b"\0", s.as_bytes()].concat(),
        )
    };
    let id3 = tag(
        4,
        &[
            t("TXXX", &["Catalog Number", "CK 64935", "second"]),
            t("TXXX", &["r\u{E9}sum\u{E9}=x", "y"]),
            t("TXXX", &["", "bare"]),
            t("TXXX", &["REPLAYGAIN_TRACK_GAIN", "-3.2 dB"]),
            // Ours alone: it says where the speakers are.
            t("TXXX", &["waveformatextensible_channel_mask", "0x3"]),
            lang("COMM", "", "a comment"),
            lang("COMM", "Ripper", "sacd_extract"),
            lang("USLT", "", "la la"),
            t(
                "TCON",
                &[
                    "(4)Eurodisco",
                    "(51)(39)",
                    "17",
                    "((in parentheses)",
                    "Third Stream",
                    "999",
                ],
            ),
            t("TLEN", &["1234"]),
            t("TOFN", &["a.dsf"]),
            t("TIT2", &["twice"]),
            t("TIT2", &["twice"]),
            t("TIT3", &[""]),
            t("TRCK", &["7"]),
        ],
    );
    let want = [
        "CATALOG NUMBER=CK 64935",
        "CATALOG NUMBER=second",
        "R_SUM__X=y",
        "TXXX=bare",
        "REPLAYGAIN_TRACK_GAIN=-3.2 dB",
        "COMMENT=a comment",
        "RIPPER=sacd_extract",
        "LYRICS=la la",
        "GENRE=Eurodisco",
        "GENRE=Techno-Industrial",
        "GENRE=Noise",
        "GENRE=Rock",
        "GENRE=(in parentheses)",
        "GENRE=Third Stream",
        "GENRE=999",
        "TOFN=a.dsf",
        "TITLE=twice",
        "TRACKNUMBER=7",
    ];
    let (m, _) = convert(Some(id3.clone()), 0.0, OutputOptions::default());
    assert_eq!(m.comments, want);
    // With another gain the ReplayGain value would be wrong.
    let (m, _) = convert(Some(id3), -3.0, OutputOptions::default());
    assert!(!m.comments.iter().any(|c| c.starts_with("REPLAYGAIN")));
    assert_eq!(m.comments.len(), want.len() - 1);
}

/// ID3v2.2 has three-letter names: the less common ones are translated too.
#[test]
fn names_of_version_22() {
    let t = |id: &str, v: &str| frame(2, id, &[b"\0", v.as_bytes()].concat());
    let id3 = tag(
        2,
        &[
            t("TRC", "USSM15900113"),
            t("TCR", "1959 CBS"),
            t("TP3", "Conductor"),
            t("TLE", "5000"),
            t("TCP", "1"),
            frame(2, "ULT", b"\0eng\0la la"),
            frame(2, "COM", b"\0eng\0note"),
        ],
    );
    let (m, _) = convert(Some(id3), 0.0, OutputOptions::default());
    assert_eq!(
        m.comments,
        [
            "ISRC=USSM15900113",
            "COPYRIGHT=1959 CBS",
            "CONDUCTOR=Conductor",
            "COMPILATION=1",
            "LYRICS=la la",
            "COMMENT=note",
        ]
    );
}

/// Pictures that need care: no or a wrong media type, a link, a second file icon, one too
/// large for a FLAC block, the same twice.
#[test]
fn odd_pictures() {
    let p = |k, m: &str, d: &str, data: &[u8]| frame(4, "APIC", &picture(k, m, d, data));
    let id3 = tag(
        4,
        &[
            p(3, "", "none said", PNG),
            p(3, "image/", "v2.3's unknown", JPEG),
            p(3, "-->", "link", b"http://example.com/a.png"),
            p(1, "image/png", "icon", PNG),
            p(1, "image/png", "second icon", PNG),
            p(99, "image/webp", "kind out of range", b"RIFF"),
            p(6, "image/png", "empty", b""),
            p(0, "nonsense", "unknown data", b"??"),
            p(0, "nonsense", "unknown data", b"??"),
        ],
    );
    let (m, _) = convert(Some(id3), 0.0, OutputOptions::default());
    let got: Vec<_> = m
        .pictures
        .iter()
        .map(|p| (p.0, p.1.as_str(), p.2.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (3, "image/png", "none said"),
            (3, "image/jpeg", "v2.3's unknown"),
            (1, "image/png", "icon"),
            (0, "image/webp", "kind out of range"),
            (0, "application/octet-stream", "unknown data"),
        ]
    );
}

/// A damaged tag never stops the conversion: cut at every length, and every byte changed.
#[test]
fn a_damaged_tag_costs_only_tags() {
    let good = tag(
        3,
        &[
            frame(3, "TIT2", &text(3, &["Title"])),
            frame(3, "TPE1", &text(3, &["Artist"])),
            frame(3, "APIC", &[&[0][..], b"image/png\0\x03d\0", PNG].concat()),
        ],
    );
    let accepted = |t: &[u8]| {
        use dsd2pcm::flac_write::{tags_from_id3, FlacBits, FlacOptions, FlacWriter};
        let mut o = FlacOptions::default();
        (o.tags, o.pictures) = tags_from_id3(t, false);
        FlacWriter::with_options(Cursor::new(Vec::new()), FlacBits::B24, 2, 88_200, &o).unwrap();
    };
    for n in 0..good.len() {
        accepted(&good[..n]);
        for x in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
            let mut t = good.clone();
            t[n] = x;
            accepted(&t);
        }
    }
    let (m, _) = convert(
        Some(b"not a tag at all".to_vec()),
        0.0,
        OutputOptions::default(),
    );
    assert!(m.comments.is_empty() && m.pictures.is_empty());
}

/// The comparison that the tests above rest on finds a lost value, a swapped name and one
/// changed byte of the cover, in both readers.
#[test]
fn planted_faults_are_found() {
    let d = tempfile::tempdir().unwrap();
    let id3 = tag(
        4,
        &[
            frame(4, "TIT2", &text(4, &["Title"])),
            frame(4, "TPE1", &text(4, &["Artist"])),
            frame(4, "APIC", &picture(3, "image/png", "", PNG)),
        ],
    );
    let (i, o) = (d.path().join("i.dsf"), d.path().join("o.flac"));
    dsf(&i, Some(id3));
    let out = OutputOptions::default().with_format(OutputFormat::Flac);
    let mut p = prodash::progress::Discard;
    let opts = PcmOptions::new(PcmRate::Hz88200);
    convert_file_to(&i, &o, &opts, &out, &mut p, &AtomicBool::new(false)).unwrap();
    let good = std::fs::read(&o).unwrap();
    let want = blocks(&good).0;
    let find = |w: &[u8]| good.windows(w.len()).position(|x| x == w).unwrap();
    for (at, new) in [
        (find(b"TITLE=Title"), &b"TITLF"[..]),
        (find(b"ARTIST=Artist") + 7, b"a"),
        (find(PNG) + PNG.len() - 1, b"\x01"),
        (find(b"image/png"), b"imagf"),
    ] {
        let mut bad = good.clone();
        bad[at..at + new.len()].copy_from_slice(new);
        assert_ne!(blocks(&bad).0, want, "a fault at {at} is not seen");
        std::fs::write(&o, &bad).unwrap();
        if let Some(m) = metaflac(&o) {
            assert_ne!(m, want, "metaflac: a fault at {at} is not seen");
        }
    }
}
