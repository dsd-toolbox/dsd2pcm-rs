//! Salvage mode on arbitrary bytes as DFF: it must not panic, loop or allocate without bound,
//! and what opens must read to the end with a sorted, non-overlapping, in-bounds gap list.
#![no_main]

use dsd2pcm::dff::DffReader;
use dsd2pcm_fuzz::{check_salvage, mem_check, mem_limit, mem_start};
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    let base = mem_start();
    if let Ok(mut r) = DffReader::new_salvage(Cursor::new(data)) {
        check_salvage(&mut r, data, "DFF");
    }
    mem_check(base, mem_limit(data.len()), "DFF salvage");
});
