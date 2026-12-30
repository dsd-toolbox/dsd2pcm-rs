//! Parses arbitrary bytes as an ID3v2 tag: never panics, returns a bounded number of frames
//! and pictures; the FLAC writer accepts the tags made from it, whatever they are,
//! and what the writer wrote is read back.
#![no_main]

use dsd2pcm::flac_write::{tags_from_id3, FlacBits, FlacOptions, FlacWriter};
use dsd2pcm::id3;
use dsd2pcm_fuzz::{mem_check, mem_limit, mem_start};
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    let base = mem_start();
    let frames = id3::read_frames(data);
    assert!(frames.len() <= id3::MAX_FRAMES);
    if let Some(h) = data.get(..10) {
        let _ = id3::tag_len(h.try_into().unwrap());
    }
    let pictures = id3::read_pictures(data);
    assert!(pictures.len() <= id3::MAX_PICTURES);
    // The data of the pictures lies in the tag, one after the other.
    assert!(pictures.iter().map(|p| p.data.len()).sum::<usize>() <= data.len());
    let mut o = FlacOptions::default();
    (o.tags, o.pictures) = tags_from_id3(data, data.len() % 2 == 1);
    FlacWriter::with_options(Cursor::new(Vec::new()), FlacBits::B24, 2, 88_200, &o)
        .expect("the writer refuses tags made from ID3");
    // Text from the input written and read back (keys and values the writer accepts).
    if let Ok(s) = std::str::from_utf8(data) {
        if !s.contains('\0') && !s.is_empty() {
            // Split at a char boundary: the midpoint can fall inside a multibyte character.
            let mut mid = s.len() / 2;
            while !s.is_char_boundary(mid) {
                mid -= 1;
            }
            let (k, v) = s.split_at(mid);
            if let Ok(tag) = id3::write_v24_utf8(&[(k.to_string(), v.to_string())]) {
                assert!(!id3::read_frames(&tag).is_empty() || k.is_empty());
            }
        }
    }
    mem_check(base, mem_limit(data.len()), "ID3");
});
