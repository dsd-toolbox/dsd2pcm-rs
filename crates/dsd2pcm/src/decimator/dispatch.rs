// SPDX-License-Identifier: MIT OR Apache-2.0
//! The kernels' instruction set, chosen at run time. Ported from scarletbook-pcm 0.7.0
//! (src/dispatch.rs); Portions Copyright (c) 2026 The scarletbook-rs authors, MIT OR
//! Apache-2.0 (see PROVENANCE.md).
//!
//! The levels: the generic kernels as compiled; on aarch64, `neon`: passes in lanes
//! ([`super::lanes`]) in blocks sized for its 32 vector registers, with fused multiply-adds
//! in the stages [`super::exact`] proved exact (NEON and FMA are aarch64's baseline: no
//! `#[target_feature]`, no `unsafe`); on x86 and x86-64, the same safe code built
//! with SSE2 (`#[target_feature]`), which runs passes in lanes ([`super::lanes`]) in blocks
//! sized for SSE2, picked when the CPU has no AVX2; the safe code built with AVX2; and that
//! build with fused multiply-adds in the stages whose sums [`super::exact`] proved exact
//! (`Sym::fused`). None changes an output: the builds do the same IEEE-754 operations in the
//! same order per output (the compiler never fuses or reorders floating-point operations on
//! its own), a fused multiply-add gives the same result as a product and an addition when
//! both are exact, and the lanes do the same operations per output in the same order as the
//! ordered kernels, on another data layout. The fused level runs plans whose every stage is
//! proven exact in lanes.
//!
//! This is the only module of the crate with `unsafe`: calling a `#[target_feature]`
//! function is `unsafe`. Every call is made with an [`Isa`] whose level is at most the one
//! [`Isa::detect`] found with `is_x86_feature_detected!`: no other code can make an `Isa`,
//! and [`Isa::cap`] can only lower the level. The wrappers hold no other unsafe operation:
//! no intrinsics, no raw pointers.

#![allow(unsafe_code)]

use super::kernel::{self, Plain, S1Layout, S1Lut, Sym};
use super::lanes;

/// A SIMD level of the kernels. Every level gives the same output bytes.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SimdLevel {
    /// The kernels as compiled.
    Generic,
    /// aarch64 (always NEON and FMA): passes in lanes in blocks sized for its 32 vector
    /// registers, fused only in stages proven exact.
    Neon,
    /// x86 or x86-64 with SSE2 (and no AVX2): passes in lanes, in blocks sized for SSE2.
    Sse2,
    /// x86 or x86-64 with AVX2.
    Avx2,
    /// x86 or x86-64 with AVX2 and FMA (fused only in stages proven exact).
    Avx2Fma,
}

impl SimdLevel {
    /// The levels this CPU can run, lowest first.
    pub fn available() -> Vec<SimdLevel> {
        let top = Isa::detect().0;
        [
            SimdLevel::Generic,
            SimdLevel::Neon,
            SimdLevel::Sse2,
            SimdLevel::Avx2,
            SimdLevel::Avx2Fma,
        ]
        .into_iter()
        .filter(|&l| l <= top && l.on_this_target())
        .collect()
    }

    /// Whether this target has the level at all: NEON is a level on aarch64 only, the
    /// others above the generic one on x86 and x86-64 only.
    fn on_this_target(self) -> bool {
        if self == SimdLevel::Neon {
            cfg!(target_arch = "aarch64")
        } else {
            self == SimdLevel::Generic || cfg!(any(target_arch = "x86", target_arch = "x86_64"))
        }
    }

    /// The level's name: the word `DSD2PCM_SIMD` takes for it.
    fn name(self) -> &'static str {
        match self {
            SimdLevel::Generic => "generic",
            SimdLevel::Neon => "neon",
            SimdLevel::Sse2 => "sse2",
            SimdLevel::Avx2 => "avx2",
            SimdLevel::Avx2Fma => "avx2fma",
        }
    }

    fn parse(s: &str) -> Option<SimdLevel> {
        match s.trim().to_ascii_lowercase().as_str() {
            "generic" | "scalar" => Some(SimdLevel::Generic),
            "neon" => Some(SimdLevel::Neon),
            "sse2" => Some(SimdLevel::Sse2),
            "avx2" => Some(SimdLevel::Avx2),
            "avx2fma" | "avx2+fma" | "fma" => Some(SimdLevel::Avx2Fma),
            _ => None,
        }
    }
}

/// The SIMD level the kernels use now, by name: `"generic"`, `"sse2"`, `"avx2"`,
/// `"avx2fma"` or (on aarch64) `"neon"`, the words `DSD2PCM_SIMD` takes. It is the best level
/// this CPU has, capped by `DSD2PCM_SIMD` if that is set to a level this target knows. Every
/// level gives the same output bytes; the name is for logs and bug reports. Later versions may add names, so do not
/// match on the set. (Since 0.2.1.)
pub fn simd_level() -> &'static str {
    Isa::current().0.name()
}

std::thread_local! {
    static CAP: std::cell::Cell<Option<SimdLevel>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with the kernels capped at `level` for decimators and conversions set up on this
/// thread inside `f` (workers they start use the same level). Returns `None` without running
/// `f` if this CPU lacks `level`. For tests and benchmarks.
#[doc(hidden)]
pub fn with_simd_level<R>(level: SimdLevel, f: impl FnOnce() -> R) -> Option<R> {
    if level > Isa::detect().0 || !level.on_this_target() {
        return None;
    }
    let old = CAP.with(|c| c.replace(Some(level)));
    struct Restore(Option<SimdLevel>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CAP.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(old);
    Some(f())
}

/// The instruction set the kernels use. Only [`Isa::detect`] makes one; [`Isa::cap`] lowers
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Isa(SimdLevel);

impl Isa {
    /// The best level this CPU has. On 32-bit x86 every level above the generic one needs
    /// SSE2.
    fn detect() -> Isa {
        #[cfg(target_arch = "x86")]
        if !std::arch::is_x86_feature_detected!("sse2") {
            return Isa(SimdLevel::Generic);
        }
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        if std::arch::is_x86_feature_detected!("avx2") {
            if std::arch::is_x86_feature_detected!("fma") {
                return Isa(SimdLevel::Avx2Fma);
            }
            return Isa(SimdLevel::Avx2);
        }
        if cfg!(any(target_arch = "x86", target_arch = "x86_64")) {
            // x86-64 always has SSE2; on 32-bit x86 it was checked above.
            Isa(SimdLevel::Sse2)
        } else if cfg!(target_arch = "aarch64") {
            // aarch64 always has NEON and FMA.
            Isa(SimdLevel::Neon)
        } else {
            Isa(SimdLevel::Generic)
        }
    }

    /// At most `level`: the highest level of this target at or below both.
    fn cap(self, level: SimdLevel) -> Isa {
        let l = self.0.min(level);
        Isa(if l.on_this_target() {
            l
        } else {
            SimdLevel::Generic
        })
    }

    /// The level to use now: the detected one, capped by the environment variable
    /// `DSD2PCM_SIMD` (`generic`, `neon`, `sse2`, `avx2` or `avx2fma`) and by [`with_simd_level`].
    pub(crate) fn current() -> Isa {
        static ENV: std::sync::OnceLock<Option<SimdLevel>> = std::sync::OnceLock::new();
        let mut isa = Isa::detect();
        if let Some(l) = ENV.get_or_init(|| {
            std::env::var("DSD2PCM_SIMD")
                .ok()
                .and_then(|s| SimdLevel::parse(&s))
        }) {
            isa = isa.cap(*l);
        }
        if let Some(l) = CAP.with(|c| c.get()) {
            isa = isa.cap(l);
        }
        isa
    }

    /// The level.
    #[cfg(test)]
    pub(crate) fn level(self) -> SimdLevel {
        self.0
    }
}

// SAFETY (every `unsafe` block below): an `Isa` at `Avx2` or above exists only if
// `Isa::detect` found AVX2 on this CPU, and at `Avx2Fma` only if it also found FMA; on
// 32-bit x86, an `Isa` at `Sse2` or above only if it found SSE2; on x86-64 every CPU has
// SSE2 (the target's baseline, which every x86-64 build assumes). `Isa::cap` only lowers a
// level (to `Generic` where the target lacks a level). Each block calls one
// `#[target_feature]` wrapper whose features the matched level guarantees, and nothing
// else.

/// [`kernel::s1`].
pub(crate) fn s1(
    isa: Isa,
    lut: &S1Lut,
    bytes: &[u8],
    start: usize,
    stride: usize,
    out: &mut [f64],
) {
    match isa.0 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 (see above).
        SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { avx2::s1(lut, bytes, start, stride, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees SSE2 (see above).
        SimdLevel::Sse2 => unsafe { sse2::s1(lut, bytes, start, stride, out) },
        _ => kernel::s1(lut, bytes, start, stride, out),
    }
}

/// [`kernel::fir1`]; fused only if `s.fused`.
pub(crate) fn fir1(isa: Isa, s: &Sym, x: &[f64], out: &mut [f64]) {
    match isa.0 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 and FMA (see above).
        SimdLevel::Avx2Fma if s.fused => unsafe { avx2fma::fir1(s, x, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 (see above).
        SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { avx2::fir1(s, x, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees SSE2 (see above).
        SimdLevel::Sse2 => unsafe { sse2::fir1(s, x, out) },
        #[cfg(target_arch = "aarch64")]
        SimdLevel::Neon if s.fused => neon::fir1(s, x, out),
        _ => kernel::fir1::<{ kernel::L_FIR1 }, Plain>(s, x, out),
    }
}

/// [`kernel::dec2`]; fused only if `s.fused`.
pub(crate) fn dec2(isa: Isa, s: &Sym, xe: &[f64], xo: &[f64], out: &mut [f64]) {
    match isa.0 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 and FMA (see above).
        SimdLevel::Avx2Fma if s.fused => unsafe { avx2fma::dec2(s, xe, xo, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 (see above).
        SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { avx2::dec2(s, xe, xo, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees SSE2 (see above).
        SimdLevel::Sse2 => unsafe { sse2::dec2(s, xe, xo, out) },
        #[cfg(target_arch = "aarch64")]
        SimdLevel::Neon if s.fused => neon::dec2(s, xe, xo, out),
        _ => kernel::dec2::<{ kernel::L }, Plain>(s, xe, xo, out),
    }
}

/// [`kernel::interp2_odd`]; fused only if `s.fused`.
pub(crate) fn interp2_odd(isa: Isa, s: &Sym, w: &[f64], out: &mut [f64]) {
    match isa.0 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 and FMA (see above).
        SimdLevel::Avx2Fma if s.fused => unsafe { avx2fma::interp2_odd(s, w, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 (see above).
        SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { avx2::interp2_odd(s, w, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees SSE2 (see above).
        SimdLevel::Sse2 => unsafe { sse2::interp2_odd(s, w, out) },
        #[cfg(target_arch = "aarch64")]
        SimdLevel::Neon if s.fused => neon::interp2_odd(s, w, out),
        _ => kernel::interp2_odd::<{ kernel::L }, Plain>(s, w, out),
    }
}

/// Whether passes may run in lanes ([`lanes::run`]) at `isa`: with AVX2 and FMA, and at the
/// `sse2` and `neon` levels.
pub(super) fn lanes_level(isa: Isa) -> bool {
    matches!(
        isa.0,
        SimdLevel::Avx2Fma | SimdLevel::Sse2 | SimdLevel::Neon
    )
}

/// Whether passes run in lanes from fewer outputs at `isa` (`super::LANES_MIN_SHORT`): at
/// the `sse2` and `neon` levels, and on 32-bit x86 with AVX2 and FMA too, where the ordered
/// kernels have neither the paired tables nor registers for their blocks.
pub(super) fn short_lanes(isa: Isa) -> bool {
    matches!(isa.0, SimdLevel::Sse2 | SimdLevel::Neon)
        || (cfg!(target_arch = "x86") && isa.0 == SimdLevel::Avx2Fma)
}

/// The layout of the S1 tables at `isa` for input `mult` times DSD64's rate: rows on 32-bit
/// x86 where DSD64 runs in lanes; else bytes on 32-bit targets below AVX2 (small in-order
/// cores, whose level-1 cache holds the byte tables but not the wide ones), else the wide
/// chunks.
pub(super) fn s1_layout(isa: Isa, mult: usize) -> S1Layout {
    if cfg!(target_arch = "x86") && mult == 1 && lanes_level(isa) {
        S1Layout::Rows
    } else if cfg!(target_pointer_width = "32") && isa.0 < SimdLevel::Avx2 {
        S1Layout::Byte
    } else {
        S1Layout::Wide
    }
}

/// Whether the lanes take S1 from the paired tables ([`lanes::S1Pair`]: 18 KiB, or
/// 26 KiB for the wide filter, of 64-bit entries): not on 32-bit targets, where each 64-bit
/// addition takes two instructions; there S1 uses the tables of the ordered kernels.
pub(super) fn lanes_pair() -> bool {
    cfg!(target_pointer_width = "64")
}

/// [`lanes::run`]; fused only at the fused level (every stage must be proven exact:
/// [`lanes::takes`]).
pub(super) fn lanes<'b>(
    isa: Isa,
    p: &lanes::Pass<'_>,
    pad: usize,
    bufs: &'b mut lanes::Bufs,
) -> &'b [lanes::Lanes] {
    match isa.0 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 and FMA (see above).
        SimdLevel::Avx2Fma => unsafe { avx2fma::run_lanes(p, pad, bufs) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees SSE2 (see above).
        SimdLevel::Sse2 => unsafe { sse2::run_lanes(p, pad, bufs) },
        #[cfg(target_arch = "aarch64")]
        SimdLevel::Neon => neon::run_lanes(p, pad, bufs),
        _ => lanes::run::<Plain, 8, 8, false>(p, pad, bufs),
    }
}

/// [`kernel::quantise`].
pub(crate) fn quantise(isa: Isa, v: &[f64], gain: f64, q: &mut [i32]) -> u64 {
    match isa.0 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 (see above).
        SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { avx2::quantise(v, gain, q) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees SSE2 (see above).
        SimdLevel::Sse2 => unsafe { sse2::quantise(v, gain, q) },
        _ => kernel::quantise(v, gain, q),
    }
}

/// [`kernel::pack24`].
pub(crate) fn pack24(isa: Isa, q: &[&[i32]], out: &mut [u8]) {
    match isa.0 {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees AVX2 (see above).
        SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { avx2::pack24(q, out) },
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        // SAFETY: the level guarantees SSE2 (see above).
        SimdLevel::Sse2 => unsafe { sse2::pack24(q, out) },
        _ => kernel::pack24(q, out),
    }
}

/// The kernels built with SSE2 (which 32-bit x86 targets need not assume; x86-64 always has
/// it), without fused multiply-adds, and the lanes in blocks of [`sse2::SV1`] and
/// [`sse2::SV2`] output vectors, sized for the SSE2 registers of the target. Each is the
/// safe generic kernel; callers must have checked that the CPU has SSE2.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod sse2 {
    use super::kernel::{self, Plain, S1Lut, Sym};
    use super::lanes;

    /// Output vectors per block of the lanes (2 SSE2 registers each) in Fir1 and Interp2:
    /// on 32-bit x86, 4 sums and the operands of a step in its 8 registers; on x86-64, with
    /// 16 registers, 8 sums.
    pub(super) const SV1: usize = if cfg!(target_arch = "x86") { 2 } else { 4 };
    /// Output vectors per block of the lanes in Dec2: 8 sums (faster than 4 on 32-bit x86;
    /// 16 measured slower on x86-64).
    pub(super) const SV2: usize = 4;

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn s1(
        lut: &S1Lut,
        bytes: &[u8],
        start: usize,
        stride: usize,
        out: &mut [f64],
    ) {
        kernel::s1(lut, bytes, start, stride, out)
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn fir1(s: &Sym, x: &[f64], out: &mut [f64]) {
        kernel::fir1::<{ kernel::L_FIR1 }, Plain>(s, x, out)
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn dec2(s: &Sym, xe: &[f64], xo: &[f64], out: &mut [f64]) {
        kernel::dec2::<{ kernel::L }, Plain>(s, xe, xo, out)
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn interp2_odd(s: &Sym, w: &[f64], out: &mut [f64]) {
        kernel::interp2_odd::<{ kernel::L }, Plain>(s, w, out)
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn quantise(v: &[f64], gain: f64, q: &mut [i32]) -> u64 {
        kernel::quantise(v, gain, q)
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn pack24(q: &[&[i32]], out: &mut [u8]) {
        kernel::pack24(q, out)
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn run_lanes<'b>(
        p: &lanes::Pass<'_>,
        pad: usize,
        bufs: &'b mut lanes::Bufs,
    ) -> &'b [lanes::Lanes] {
        lanes::run::<Plain, SV1, SV2, true>(p, pad, bufs)
    }
}

/// The kernels built with AVX2, without fused multiply-adds. Each is the safe generic
/// kernel; callers must have checked that the CPU has AVX2.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod avx2 {
    use super::kernel::{self, Plain, S1Lut, Sym};

    /// Outputs per block: 8 vectors of AVX.
    const L: usize = 32;

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn s1(
        lut: &S1Lut,
        bytes: &[u8],
        start: usize,
        stride: usize,
        out: &mut [f64],
    ) {
        kernel::s1(lut, bytes, start, stride, out)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn fir1(s: &Sym, x: &[f64], out: &mut [f64]) {
        kernel::fir1::<L, Plain>(s, x, out)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn dec2(s: &Sym, xe: &[f64], xo: &[f64], out: &mut [f64]) {
        kernel::dec2::<L, Plain>(s, xe, xo, out)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn interp2_odd(s: &Sym, w: &[f64], out: &mut [f64]) {
        kernel::interp2_odd::<L, Plain>(s, w, out)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn quantise(v: &[f64], gain: f64, q: &mut [i32]) -> u64 {
        kernel::quantise(v, gain, q)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn pack24(q: &[&[i32]], out: &mut [u8]) {
        kernel::pack24(q, out)
    }
}

/// A fused multiply-add (one rounding). The only `mul_add` of the crate is here, used only
/// by the fused builds below ([`avx2fma`], [`neon`]) and only for stages with `Sym::fused`
/// (and the lanes, which take only such stages: [`lanes::takes`]), so no other stage can
/// fuse.
#[cfg(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64"))]
struct Fused;

#[cfg(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64"))]
impl kernel::Mac for Fused {
    #[inline(always)]
    fn mac(acc: f64, h: f64, x: f64) -> f64 {
        h.mul_add(x, acc)
    }
}

/// The FIR kernels built with AVX2 and FMA, with fused multiply-adds. Used only for stages
/// with `Sym::fused`; callers must have checked that the CPU has AVX2 and FMA.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod avx2fma {
    use super::kernel::{self, Sym};
    use super::lanes;
    use super::Fused;

    /// Outputs per block of the ordered kernels: 8 vectors of AVX, 8 independent chains to
    /// cover the FMA latency.
    const L: usize = 32;
    /// Output vectors per block of the lanes (one AVX register each): 8 sums on x86-64; 4
    /// on 32-bit x86, whose 8 registers also hold the tap and the inputs.
    const SV: usize = if cfg!(target_arch = "x86") { 4 } else { 8 };
    /// Whether the lanes load whole windows (`lanes::pairs`): on 32-bit x86 only.
    const WHOLE: bool = cfg!(target_arch = "x86");

    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn fir1(s: &Sym, x: &[f64], out: &mut [f64]) {
        kernel::fir1::<L, Fused>(s, x, out)
    }

    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn dec2(s: &Sym, xe: &[f64], xo: &[f64], out: &mut [f64]) {
        kernel::dec2::<L, Fused>(s, xe, xo, out)
    }

    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn interp2_odd(s: &Sym, w: &[f64], out: &mut [f64]) {
        kernel::interp2_odd::<L, Fused>(s, w, out)
    }

    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn run_lanes<'b>(
        p: &lanes::Pass<'_>,
        pad: usize,
        bufs: &'b mut lanes::Bufs,
    ) -> &'b [lanes::Lanes] {
        lanes::run::<Fused, SV, SV, WHOLE>(p, pad, bufs)
    }
}

/// The `neon` level of aarch64: the ordered FIR kernels fused (stages with `Sym::fused`
/// only) and the lanes in blocks of [`neon::SV1`] and [`neon::SV2`] output vectors (2 NEON
/// registers each), sized for its 32 vector registers. NEON and FMA are the target's
/// baseline, so these are plain safe functions.
#[cfg(target_arch = "aarch64")]
mod neon {
    use super::kernel::{self, Sym};
    use super::{lanes, Fused};

    /// Outputs per block of the ordered fused kernels (32 measured the same).
    const L: usize = 16;
    /// Output vectors per block of the lanes in Fir1 and Interp2: 4 (8 sums). On a
    /// GitHub-hosted Neoverse N2 runner 2 ran 1.15x slower, 8 about 2 % slower and 16 1.2x
    /// slower.
    pub(super) const SV1: usize = 4;
    /// Output vectors per block of the lanes in Dec2: 4 (8 sums); 2 ran 1.18x slower, 8
    /// 1.15x and 16 1.55x slower at 88.2 kHz (two Dec2 stages).
    pub(super) const SV2: usize = 4;
    /// Whether the lanes load whole windows (`lanes::pairs`): 1 to 2 % faster on the same
    /// runner (3 % slower only for Dec2 of the wide filter at 176.4 kHz).
    const WHOLE: bool = true;

    pub(super) fn fir1(s: &Sym, x: &[f64], out: &mut [f64]) {
        kernel::fir1::<L, Fused>(s, x, out)
    }

    pub(super) fn dec2(s: &Sym, xe: &[f64], xo: &[f64], out: &mut [f64]) {
        kernel::dec2::<L, Fused>(s, xe, xo, out)
    }

    pub(super) fn interp2_odd(s: &Sym, w: &[f64], out: &mut [f64]) {
        kernel::interp2_odd::<L, Fused>(s, w, out)
    }

    pub(super) fn run_lanes<'b>(
        p: &lanes::Pass<'_>,
        pad: usize,
        bufs: &'b mut lanes::Bufs,
    ) -> &'b [lanes::Lanes] {
        lanes::run::<Fused, SV1, SV2, WHOLE>(p, pad, bufs)
    }
}

// pysacd's filter (`crate::filters::pysacd`): the same safe kernels, built with AVX2. No
// level fuses: its sums are not exact, so every product is rounded before it is added.
use crate::filters::pysacd::{self as pk, Lut};

impl Isa {
    /// [`pk::s1_kernel`].
    pub(crate) fn pysacd_s1(self, lut: &Lut, bytes: &[u8], out: &mut [f64]) {
        match self.0 {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: the level guarantees AVX2 (see above).
            SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { pysacd_avx2::s1(lut, bytes, out) },
            _ => pk::s1_kernel(lut, bytes, out),
        }
    }

    /// [`pk::dec2_kernel`].
    pub(crate) fn pysacd_dec2(self, h: &[f64], xe: &[f64], xo: &[f64], out: &mut [f64]) {
        match self.0 {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: the level guarantees AVX2 (see above).
            SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe { pysacd_avx2::dec2(h, xe, xo, out) },
            _ => pk::dec2_kernel(h, xe, xo, out),
        }
    }

    /// [`pk::quantise_kernel`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pysacd_quantise(
        self,
        chans: &[&[f64]],
        n0: u64,
        tc0: u64,
        per_frame: usize,
        scale: f64,
        out: &mut [i32],
        clips: &mut [u64],
    ) {
        match self.0 {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            // SAFETY: the level guarantees AVX2 (see above).
            SimdLevel::Avx2 | SimdLevel::Avx2Fma => unsafe {
                pysacd_avx2::quantise(chans, n0, tc0, per_frame, scale, out, clips)
            },
            _ => pk::quantise_kernel(chans, n0, tc0, per_frame, scale, out, clips),
        }
    }
}

/// pysacd's kernels built with AVX2 (never FMA); callers must have checked that the CPU has
/// AVX2.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod pysacd_avx2 {
    use crate::filters::pysacd::{self as pk, Lut};

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn s1(lut: &Lut, bytes: &[u8], out: &mut [f64]) {
        pk::s1_kernel(lut, bytes, out)
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn dec2(h: &[f64], xe: &[f64], xo: &[f64], out: &mut [f64]) {
        pk::dec2_kernel(h, xe, xo, out)
    }

    #[allow(clippy::too_many_arguments)]
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn quantise(
        chans: &[&[f64]],
        n0: u64,
        tc0: u64,
        per_frame: usize,
        scale: f64,
        out: &mut [i32],
        clips: &mut [u64],
    ) {
        pk::quantise_kernel(chans, n0, tc0, per_frame, scale, out, clips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every level name, for any architecture: the neon level is the one aarch64 runs.
    const NAMES: [&str; 5] = ["generic", "sse2", "avx2", "avx2fma", "neon"];

    /// The level `DSD2PCM_SIMD` asks for, if it names one (an unknown value is ignored).
    fn env_level() -> Option<SimdLevel> {
        std::env::var("DSD2PCM_SIMD")
            .ok()
            .and_then(|s| SimdLevel::parse(&s))
    }

    #[test]
    fn names_parse_back_and_are_distinct() {
        for (l, n) in [
            SimdLevel::Generic,
            SimdLevel::Sse2,
            SimdLevel::Avx2,
            SimdLevel::Avx2Fma,
            SimdLevel::Neon,
        ]
        .into_iter()
        .zip(NAMES)
        {
            assert_eq!(l.name(), n);
            assert_eq!(SimdLevel::parse(n), Some(l));
        }
    }

    #[test]
    fn simd_level_is_a_known_name_this_cpu_can_run() {
        let name = simd_level();
        assert!(NAMES.contains(&name), "{name}");
        let l = SimdLevel::parse(name).unwrap();
        assert!(SimdLevel::available().contains(&l), "{name}");
        // The name is the level the kernels get: `Isa::current` and the name agree.
        assert_eq!(Isa::current().level(), l);
    }

    #[test]
    fn simd_level_follows_the_environment_cap() {
        let best = *SimdLevel::available().last().unwrap();
        let want = match env_level() {
            Some(e) => Isa(best).cap(e).0,
            None => best,
        };
        assert_eq!(simd_level(), want.name());
    }

    #[test]
    fn simd_level_follows_with_simd_level_at_every_level() {
        for l in SimdLevel::available() {
            // The environment variable caps on top of the scope.
            let want = match env_level() {
                Some(e) => Isa(l).cap(e).0,
                None => l,
            };
            assert_eq!(with_simd_level(l, simd_level), Some(want.name()), "{l:?}");
        }
        // Back to the unscoped answer afterwards.
        let after = simd_level();
        assert_eq!(
            with_simd_level(SimdLevel::Generic, simd_level),
            Some("generic")
        );
        assert_eq!(simd_level(), after);
    }
}
