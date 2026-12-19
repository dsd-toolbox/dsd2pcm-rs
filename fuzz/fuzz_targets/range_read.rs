//! Opens arbitrary bytes as DSF or DSDIFF for ranged reading and reads ranges and bits taken
//! from the input itself: no panic, and ranges agree with the sequential reader.
#![no_main]

use dsd2pcm::dff::DffReader;
use dsd2pcm::dsf::DsfReader;
use dsd2pcm::file::DsdFile;
use dsd2pcm::io::DsdRead;
use dsd2pcm_fuzz::{mem_check, mem_limit, mem_start};
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    let base = mem_start();
    if let Ok(mut f) = DsdFile::open(Cursor::new(data)) {
        let info = f.info();
        let total = f.bytes_per_channel();
        // Ranges derived from the input's last bytes.
        let seed: Vec<u64> = data.iter().rev().take(8).map(|&b| u64::from(b)).collect();
        let mut at = 0u64;
        for (i, s) in seed.iter().enumerate() {
            let start = (at + s * 37).min(total);
            let end = (start + s * 101 + 1).min(total);
            let mut out = Vec::new();
            let ch = i % usize::from(info.channels);
            f.read_range(ch, start..end, &mut out).expect("a range inside the audio reads");
            assert_eq!(out.len() as u64, end - start);
            let _ = f.bits(ch, start * 8..end * 8 + 3);
            at = end;
        }
        // The first bytes agree with the sequential reader.
        let sequential = if data.starts_with(b"DSD ") {
            DsfReader::new(Cursor::new(data)).map(|r| Box::new(r) as Box<dyn DsdRead>)
        } else {
            DffReader::new(Cursor::new(data)).map(|r| Box::new(r) as Box<dyn DsdRead>)
        };
        if let Ok(mut r) = sequential {
            let mut bufs = vec![Vec::new(); usize::from(info.channels)];
            if r.read_bytes(512, &mut bufs).unwrap_or(0) > 0 {
                let n = bufs[0].len() as u64;
                let mut out = Vec::new();
                f.read_range(0, 0..n, &mut out).unwrap();
                assert_eq!(out, bufs[0]);
            }
        }
    }
    mem_check(base, mem_limit(data.len()), "ranges");
});
