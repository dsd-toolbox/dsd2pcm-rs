//! `WavWriter::with_channel_mask` and `wav::channel_mask`: the mask is validated, written
//! to the header, and read back by `WavReader`; odd data lengths are padded.

use dsd2pcm::io::PcmRead;
use dsd2pcm::wav::{channel_mask, WavFormat, WavReader, WavWriter};
use std::io::Cursor;

fn finished(w: WavWriter<Cursor<Vec<u8>>>) -> Vec<u8> {
    let mut w = w;
    w.finish().unwrap();
    w.into_inner().into_inner()
}

#[test]
fn default_masks_are_the_sacd_layouts() {
    let want = [
        (1, 0x4),
        (2, 0x3),
        (3, 0x7),
        (4, 0x33),
        (5, 0x37),
        (6, 0x3F),
    ];
    for (ch, mask) in want {
        assert_eq!(channel_mask(ch), mask, "{ch} channels");
        assert_eq!(mask.count_ones(), u32::from(ch));
    }
    assert_eq!(channel_mask(0), 0);
    assert_eq!(channel_mask(7), 0);
}

#[test]
fn custom_mask_is_written_and_read_back() {
    // Stereo with front-centre and LFE instead of FL FR: needs the extensible header.
    let mask = 0x4 | 0x8;
    let w = WavWriter::with_channel_mask(Cursor::new(Vec::new()), WavFormat::I16, 2, 44_100, mask)
        .unwrap();
    assert_eq!(w.data_offset(), 68);
    let b = finished(w);
    assert_eq!(&b[20..22], &0xFFFEu16.to_le_bytes());
    let r = WavReader::new(Cursor::new(b)).unwrap();
    assert_eq!(r.channel_mask(), Some(mask));
}

#[test]
fn mask_zero_means_no_assignment() {
    let w = WavWriter::with_channel_mask(Cursor::new(Vec::new()), WavFormat::I24, 2, 44_100, 0)
        .unwrap();
    let r = WavReader::new(Cursor::new(finished(w))).unwrap();
    assert_eq!(r.channel_mask().unwrap_or(0), 0);
}

#[test]
fn default_mask_stereo_16_keeps_the_short_header() {
    let w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I16, 2, 44_100).unwrap();
    assert_eq!(w.data_offset(), 44);
    let w2 = WavWriter::with_channel_mask(Cursor::new(Vec::new()), WavFormat::I16, 2, 44_100, 3)
        .unwrap();
    assert_eq!(w2.data_offset(), 44);
}

#[test]
fn bad_arguments_are_refused() {
    let new = |fmt, ch, rate, mask| {
        WavWriter::with_channel_mask(Cursor::new(Vec::new()), fmt, ch, rate, mask).is_err()
    };
    // Wrong number of speakers in the mask.
    assert!(new(WavFormat::I16, 2, 44_100, 0x7));
    assert!(new(WavFormat::I16, 2, 44_100, 0x1));
    // Channel count and rate limits.
    assert!(new(WavFormat::I16, 0, 44_100, 0));
    assert!(new(WavFormat::I16, 7, 44_100, 0));
    assert!(new(WavFormat::I16, 2, 0, 0x3));
    // Byte rate overflows u32.
    assert!(new(WavFormat::F64, 6, u32::MAX / 2, 0x3F));
}

#[test]
fn odd_data_length_is_padded_and_the_size_is_not() {
    let mut w = WavWriter::new(Cursor::new(Vec::new()), WavFormat::I24, 1, 44_100).unwrap();
    w.write_raw(&[1, 2, 3]).unwrap();
    w.finish().unwrap();
    // Finishing twice changes nothing.
    w.finish().unwrap();
    let b = w.into_inner().into_inner();
    let off = 68;
    assert_eq!(b.len(), off + 4);
    assert_eq!(&b[off - 4..off], &3u32.to_le_bytes());
    assert_eq!(b[off + 3], 0);
    assert_eq!(&b[4..8], &((b.len() - 8) as u32).to_le_bytes());
    let mut r = WavReader::new(Cursor::new(b)).unwrap();
    let mut out = vec![Vec::new()];
    assert_eq!(r.read_frames(10, &mut out).unwrap(), 1);
}
