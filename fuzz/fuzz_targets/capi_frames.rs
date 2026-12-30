//! Calls the C interface's `dsd2pcm_frames_new` and `dsd2pcm_frames_convert` with structs
//! and buffers built from fuzzer bytes: valid runs, and runs with NULL, short, long,
//! misaligned or overlapping buffers and bad sizes. Every call returns a status (never an
//! internal error or a crash, under ASan); a call that fails writes nothing; and frames
//! given as one pointer each convert like the same frames in one buffer.
#![no_main]
#![allow(unsafe_code)]

use arbitrary::Arbitrary;
use dsd2pcm_fuzz::capi::ffi::{
    dsd2pcm_frames_convert, dsd2pcm_frames_free, dsd2pcm_frames_new, dsd2pcm_frames_output_bytes,
};
use dsd2pcm_fuzz::capi::*;
use libfuzzer_sys::fuzz_target;
use std::mem::size_of;
use std::ptr::{null, null_mut};

#[derive(Arbitrary, Debug)]
struct Case {
    rate: u8,
    cutoff: u8,
    filter: u8,
    channels: u8,
    gain: i16,
    gain_special: u8,
    cfg_size: u8,
    run_size: u8,
    /// 0: one buffer; 1: one pointer per frame; 2: both; 3: neither.
    mode: u8,
    frames: u8,
    len_off: u8,
    first_frame: u64,
    before: u8,
    after: u8,
    format: u8,
    out: u8,
    clip: u8,
    stats: u8,
    ptr_flags: u8,
    seed: Vec<u8>,
}

/// A bump allocator over zeroed, 8-aligned memory, and the offsets it handed out.
struct Arena {
    mem: Vec<u64>,
    used: usize,
}

impl Arena {
    fn new(bytes: usize) -> Arena {
        Arena {
            mem: vec![0; bytes.div_ceil(8)],
            used: 0,
        }
    }
    /// A region of `bytes` (rounded up to 8) with 64 bytes to spare; its offset.
    fn take(&mut self, bytes: usize) -> usize {
        let at = self.used;
        self.used += (bytes + 64).next_multiple_of(8);
        assert!(self.used <= self.mem.len() * 8);
        at
    }
    fn ptr(&mut self, at: usize) -> *mut u8 {
        // SAFETY: `at` is inside the allocation (checked by `take`).
        unsafe { self.mem.as_mut_ptr().cast::<u8>().add(at) }
    }
    fn bytes(&mut self, at: usize, len: usize) -> &mut [u8] {
        let p = self.ptr(at);
        // SAFETY: `take` handed out `len` bytes at `at` inside the allocation.
        unsafe { std::slice::from_raw_parts_mut(p, len) }
    }
}

fn pick<T: Copy>(all: &[T], i: u8) -> T {
    all[usize::from(i) % all.len()]
}

/// A struct size: the real one, or one of the wrong ones.
fn size_of_struct(real: usize, v: u8) -> u32 {
    (match v % 5 {
        0 => real,
        1 => 0,
        2 => 4,
        3 => real - 1,
        _ => real + 16,
    }) as u32
}

fn check_status(rc: i32, what: &str) {
    assert!(
        (DSD2PCM_OK..=DSD2PCM_SALVAGED).contains(&rc) && rc != DSD2PCM_E_INTERNAL,
        "{what}: status {rc}"
    );
}

fuzz_target!(|case: Case| {
    // The converter.
    let cfg = dsd2pcm_frames_config {
        struct_size: size_of_struct(size_of::<dsd2pcm_frames_config>(), case.cfg_size),
        rate_hz: pick(&[88_200, 176_400, 352_800, 44_100, 0], case.rate),
        cutoff: u32::from(case.cutoff % 4),
        filter: u32::from(case.filter % 5),
        channels: u32::from(case.channels % 8),
        gain_db: match case.gain_special % 8 {
            1 => f64::NAN,
            2 => f64::INFINITY,
            _ => f64::from(case.gain) / 200.0,
        },
    };
    // The config is copied into an arena with room behind it, as `struct_size` may claim more.
    let mut cfg_arena = Arena::new(size_of::<dsd2pcm_frames_config>() + 128);
    let at = cfg_arena.take(size_of::<dsd2pcm_frames_config>());
    let cfg_ptr = cfg_arena.ptr(at).cast::<dsd2pcm_frames_config>();
    // SAFETY: room and alignment as taken above.
    unsafe { cfg_ptr.write(cfg) };
    let mut h: *mut dsd2pcm_frames = null_mut();
    // SAFETY: valid config and out pointers.
    let rc = unsafe { dsd2pcm_frames_new(cfg_ptr, &mut h) };
    check_status(rc, "frames_new");
    if rc != DSD2PCM_OK {
        assert!(h.is_null(), "a failed frames_new left a handle");
        return;
    }
    assert!(!h.is_null());
    run(&case, h, &cfg);
    // SAFETY: a live handle, freed once.
    unsafe { dsd2pcm_frames_free(h) };
});

fn run(case: &Case, h: *mut dsd2pcm_frames, cfg: &dsd2pcm_frames_config) {
    let fb = cfg.channels as usize * DSD2PCM_FRAME_BYTES_PER_CHANNEL;
    let ptr_mode = case.mode % 4 == 1 || case.mode % 4 == 2;
    let frames = if ptr_mode {
        usize::from(case.frames % 37)
    } else if case.mode % 4 == 0 {
        usize::from(case.frames % 5)
    } else {
        0
    };
    let format = u32::from(case.format % 4);
    // SAFETY: a live handle.
    let expected = unsafe { dsd2pcm_frames_output_bytes(h, frames, format) };

    // Layout: input pool, contiguous frames, neighbours, clip counts, structs, output.
    let pool_len = 2 * fb;
    let contiguous_len = if case.mode % 4 == 0 { frames * fb } else { fb };
    let total = pool_len + contiguous_len + 4 * fb + 8 * 40 + 1024 + 3 * (expected + 128) + 4096;
    let mut a = Arena::new(total);
    let pool = a.take(pool_len);
    let contig = a.take(contiguous_len);
    let before = a.take(fb);
    let after = a.take(fb);
    let clip = a.take(8 * (frames + 2));
    let stats = a.take(size_of::<dsd2pcm_stats>());
    let run_at = a.take(size_of::<dsd2pcm_run>());
    let out = a.take(expected + 8);
    let mut seed = case.seed.iter().copied().cycle();
    let mut fill = |at: usize, len: usize, a: &mut Arena| {
        let constant = case.seed.len() % 3 == 0;
        let first = seed.next().unwrap_or(0x69);
        for b in a.bytes(at, len) {
            *b = if constant {
                first
            } else {
                seed.next().unwrap_or(0x69)
            };
        }
    };
    fill(pool, pool_len, &mut a);
    fill(contig, contiguous_len, &mut a);
    fill(before, fb, &mut a);
    fill(after, fb, &mut a);
    a.bytes(out, expected + 64).fill(0xA5);
    a.bytes(clip, 8 * (frames + 2)).fill(0xFF);

    // The frame pointers: into the pool, each frame a different offset.
    let mut ptrs: Vec<*const u8> = (0..frames)
        .map(|i| a.ptr(pool + (i * 97) % (fb + 1)).cast_const())
        .collect();
    let flag = case.ptr_flags % 4;
    if frames > 0 {
        let i = usize::from(case.ptr_flags / 4) % frames;
        match flag {
            1 => ptrs[i] = null(),
            2 => ptrs[i] = a.ptr(out).cast_const(),
            _ => {}
        }
    }

    // The run.
    let nbr = |v: u8, at: usize, a: &mut Arena| -> (*const u8, usize) {
        match v % 6 {
            0 => (null(), 0),
            1 => (a.ptr(at).cast_const(), fb),
            2 => (a.ptr(at).cast_const(), fb.saturating_sub(1)),
            3 => (a.ptr(at).cast_const(), fb + 1),
            4 => (null(), fb),
            _ => (a.ptr(at).cast_const(), 0),
        }
    };
    let (before_p, before_len) = nbr(case.before, before, &mut a);
    let (after_p, after_len) = nbr(case.after, after, &mut a);
    let len_adj = |len: usize| match case.len_off % 3 {
        0 => len,
        1 => len + 1,
        _ => len.saturating_sub(1),
    };
    let (frames_p, frames_len) = match case.mode % 4 {
        0 | 2 => (a.ptr(contig).cast_const(), len_adj(contiguous_len)),
        _ => (null(), 0),
    };
    let (ptrs_p, ptr_count) = match case.mode % 4 {
        1 | 2 => (if flag == 3 { null() } else { ptrs.as_ptr() }, frames),
        _ => (null(), 0),
    };
    let run_val = dsd2pcm_run {
        struct_size: size_of_struct(size_of::<dsd2pcm_run>(), case.run_size),
        before: before_p,
        before_len,
        frames: frames_p,
        frames_len,
        frame_ptrs: ptrs_p,
        frame_count: ptr_count,
        after: after_p,
        after_len,
        first_frame: case.first_frame,
    };
    let run_p = a.ptr(run_at).cast::<dsd2pcm_run>();
    // SAFETY: room and 8-alignment as taken above.
    unsafe { run_p.write(run_val) };

    // The output, clip counts and stats.
    let out_overlap = matches!(case.out % 8, 3..=5);
    let out_p = match case.out % 8 {
        1 => null_mut(),
        2 => a.ptr(out + 1),
        3 => a.ptr(pool),
        4 => a.ptr(before),
        5 => a.ptr(clip),
        _ => a.ptr(out),
    };
    let out_bytes = match case.out % 8 {
        6 => expected + 1,
        7 => expected.saturating_sub(1),
        _ => expected,
    };
    let (clip_p, clip_len) = match case.clip % 5 {
        0 => (null_mut(), 0),
        1 => (a.ptr(clip).cast::<u64>(), frames),
        2 => (a.ptr(clip).cast::<u64>(), frames + 1),
        3 => (null_mut(), frames),
        _ => (a.ptr(out).cast::<u64>(), frames),
    };
    let stats_val = dsd2pcm_stats {
        struct_size: size_of_struct(size_of::<dsd2pcm_stats>(), case.stats / 8),
        ..Default::default()
    };
    let stats_p = match case.stats % 8 {
        0 | 1 => null_mut(),
        2 | 3 => a.ptr(stats).cast::<dsd2pcm_stats>(),
        4 => a.ptr(out).cast::<dsd2pcm_stats>(),
        _ => a.ptr(stats + 1).cast::<dsd2pcm_stats>(),
    };
    if !stats_p.is_null() {
        // SAFETY: inside the arena, whose regions have 64 bytes to spare.
        unsafe { stats_p.write_unaligned(stats_val) };
    }

    // SAFETY: every buffer is inside the arena; where a length claims more than the
    // buffer holds, the arena has the bytes behind it (each region has 64 spare, and the
    // tail is padded); overlaps are inside the arena too. This is the contract's
    // "valid for reads/writes" except for the overlaps and NULLs the call must refuse.
    let rc = unsafe {
        dsd2pcm_frames_convert(
            h,
            run_p,
            format,
            out_p.cast(),
            out_bytes,
            clip_p,
            clip_len,
            stats_p,
        )
    };
    check_status(rc, "frames_convert");

    let clean = case.mode % 4 < 2
        && case.run_size % 5 == 0
        && case.len_off % 3 == 0
        && case.before % 6 < 2
        && case.after % 6 < 2
        && case.cfg_size % 5 == 0
        && case.out % 8 == 0
        && matches!(case.clip % 5, 0 | 1)
        && matches!(case.stats % 8, 0..=3)
        && case.stats / 8 % 5 == 0
        && flag == 0
        && format < 3;
    if clean {
        assert_eq!(rc, DSD2PCM_OK, "a valid run was refused");
    }
    if rc == DSD2PCM_E_INVALID_ARGUMENT || rc == DSD2PCM_E_NULL {
        // A refused call writes nothing (unless the output overlaps what it was told to
        // overwrite, which the harness set up on purpose).
        if !out_overlap && case.clip % 5 != 4 && !matches!(case.stats % 8, 4) {
            assert!(
                a.bytes(out, expected + 64).iter().all(|&b| b == 0xA5),
                "a refused call wrote output"
            );
            if matches!(case.clip % 5, 1 | 2) {
                assert!(
                    a.bytes(clip, 8 * (frames + 2)).iter().all(|&b| b == 0xFF),
                    "a refused call wrote clip counts"
                );
            }
        }
    }

    // Frames one pointer each and the same frames in one buffer convert alike.
    if clean && ptr_mode && rc == DSD2PCM_OK && format != DSD2PCM_FORMAT_S24LE && frames > 0 {
        let mut joined = Vec::with_capacity(frames * fb);
        for &p in &ptrs {
            // SAFETY: each entry is `fb` bytes inside the pool (clean: none NULL or moved).
            joined.extend_from_slice(unsafe { std::slice::from_raw_parts(p, fb) });
        }
        let mut h2: *mut dsd2pcm_frames = null_mut();
        let cfg2 = dsd2pcm_frames_config {
            struct_size: size_of::<dsd2pcm_frames_config>() as u32,
            ..*cfg
        };
        // SAFETY: valid pointers.
        assert_eq!(unsafe { dsd2pcm_frames_new(&cfg2, &mut h2) }, DSD2PCM_OK);
        let mut want = vec![0xA5u8; expected];
        let mut want_clip = vec![0u64; frames];
        let run2 = dsd2pcm_run {
            struct_size: size_of::<dsd2pcm_run>() as u32,
            before: before_p,
            before_len,
            frames: joined.as_ptr(),
            frames_len: joined.len(),
            frame_ptrs: null(),
            frame_count: 0,
            after: after_p,
            after_len,
            first_frame: case.first_frame,
        };
        // SAFETY: valid buffers that overlap nothing.
        let rc2 = unsafe {
            dsd2pcm_frames_convert(
                h2,
                &run2,
                format,
                want.as_mut_ptr().cast(),
                want.len(),
                want_clip.as_mut_ptr(),
                frames,
                null_mut(),
            )
        };
        assert_eq!(rc2, DSD2PCM_OK);
        assert_eq!(
            a.bytes(out, expected),
            &want[..],
            "grouped and one-buffer output differ"
        );
        if clip_len == frames && !clip_p.is_null() {
            // SAFETY: `frames` counts inside the arena's clip region.
            let got = unsafe { std::slice::from_raw_parts(clip_p, frames) };
            assert_eq!(got, &want_clip[..], "per-frame clip counts differ");
        }
        // SAFETY: a live handle, freed once.
        unsafe { dsd2pcm_frames_free(h2) };
    }
}
