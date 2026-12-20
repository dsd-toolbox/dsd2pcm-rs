//! Shared helpers for the dsd2pcm fuzz targets.
//!
//! A counting global allocator checks that a reader's memory use stays proportional to its
//! input, and the read-size sequence drives the readers with small, odd and oversized
//! requests.

#![allow(unsafe_code)]

/// The C interface's source, as a module, for the target `capi_frames`: the crate is built
/// only as a `cdylib` and a `staticlib`, which a Rust target cannot depend on. Its
/// `extern "C"` functions are called as Rust functions.
#[path = "../../crates/dsd2pcm-capi/src/lib.rs"]
#[allow(unsafe_code, dead_code, clippy::all)]
pub mod capi;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method forwards to the system allocator with the caller's arguments.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: the caller's contract for `alloc`, passed on unchanged.
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = CURRENT.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        // SAFETY: the caller's contract for `alloc_zeroed`, passed on unchanged.
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            let now = CURRENT.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: `p` and `l` come from this allocator, per the caller's contract.
        unsafe { System.dealloc(p, l) };
        CURRENT.fetch_sub(l.size(), Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        // SAFETY: the caller's contract for `realloc`, passed on unchanged.
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            if new >= l.size() {
                let now = CURRENT.fetch_add(new - l.size(), Ordering::Relaxed) + new - l.size();
                PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                CURRENT.fetch_sub(l.size() - new, Ordering::Relaxed);
            }
        }
        q
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Starts measuring heap growth; returns the baseline.
pub fn mem_start() -> usize {
    let now = CURRENT.load(Ordering::Relaxed);
    PEAK.store(now, Ordering::Relaxed);
    now
}

/// Panics if the heap grew by more than `limit` bytes since [`mem_start`].
pub fn mem_check(base: usize, limit: usize, what: &str) {
    let grew = PEAK.load(Ordering::Relaxed).saturating_sub(base);
    assert!(
        grew <= limit,
        "{what}: heap grew by {grew} bytes, limit {limit}"
    );
}

/// Heap budget for reading an input of `len` bytes: output vectors hold at most 8 bytes
/// (one `f64`) per input byte, doubled by vector growth, plus the reader's buffer and a
/// fixed allowance.
pub fn mem_limit(len: usize) -> usize {
    32 * len + (1 << 20)
}

const SIZES: [usize; 16] = [
    1,
    3,
    0,
    7,
    2,
    13,
    4095,
    5,
    4097,
    11,
    usize::MAX,
    17,
    65_537,
    1,
    (16 << 20) + 1,
    9,
];

/// Request sizes for successive read calls: small, odd, zero and oversized, in an order
/// that depends on the input so different inputs exercise different sequences.
pub fn read_sizes(data: &[u8]) -> impl Iterator<Item = usize> {
    let seed = data.iter().fold(0usize, |a, &b| {
        a.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    (0..).map(move |i: usize| SIZES[(seed.wrapping_add(i)) % SIZES.len()])
}

/// Reads a salvage-mode reader to the end with the sizes of [`read_sizes`] and checks what
/// salvage promises on any input that opens: no read error, exactly the declared number of
/// bytes, and a gap list that is bounded, sorted, non-overlapping and inside the audio
/// (a truncated gap starts where the kept audio ends).
pub fn check_salvage(r: &mut dyn dsd2pcm::io::DsdRead, data: &[u8], what: &str) {
    use dsd2pcm::io::{GapReason, MAX_GAPS};
    let info = r.info();
    let ch = usize::from(info.channels);
    assert!((1..=6).contains(&ch), "{what}: channel count {ch}");
    let want = info.samples.div_ceil(8);
    let mut out = vec![Vec::new(); ch];
    let mut total = 0u64;
    for max in read_sizes(data) {
        match r.read_bytes(max, &mut out) {
            Ok(0) => break,
            Ok(n) => {
                assert!(out.iter().all(|o| o.len() == n), "{what}: unequal channels");
                total += n as u64;
                assert!(total <= want, "{what}: more than the declared bytes");
                out.iter_mut().for_each(Vec::clear);
            }
            Err(e) => panic!("{what}: salvage read failed after a successful open: {e}"),
        }
    }
    assert_eq!(total, want, "{what}: delivered a different byte count");
    let gaps = r.gaps();
    assert!(gaps.len() <= MAX_GAPS, "{what}: too many gaps");
    let mut end = 0u64;
    for g in gaps {
        assert!(
            g.position >= end,
            "{what}: gaps overlap or are out of order"
        );
        assert!(
            g.position <= info.samples,
            "{what}: gap starts past the audio"
        );
        match g.reason {
            GapReason::Unreadable => assert!(
                g.position.saturating_add(g.length) <= info.samples,
                "{what}: unreadable gap runs past the audio"
            ),
            _ => assert_eq!(
                g.position, info.samples,
                "{what}: truncation not at the end"
            ),
        }
        end = g.position.saturating_add(g.length);
    }
}
