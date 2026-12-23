// SPDX-License-Identifier: MIT OR Apache-2.0
//! A pass of outputs computed as 4 lanes, for plans whose every stage `super::exact` proved
//! exact (`Sym::fused`, so that the multiply-adds may be fused).
//!
//! The pass's outputs are split into 4 runs of consecutive outputs, and each run goes
//! through S1 and every stage on its own, as `Plan::pass_run` would: lane `w` of every
//! vector belongs to run `w`. Each stage is then an FIR over vectors with the same
//! operations per output, in the same order, as the ordered kernels (`super::kernel`), but
//! all loads are aligned (no load crosses a cache line), decimation and interpolation are
//! index arithmetic on whole vectors, and nothing is copied between stages. Blocks of `SV`
//! output vectors keep `SV` independent sums (8 with AVX2 on x86-64, enough to cover the
//! multiply-add latency; fewer where the CPU has fewer vector registers). S1 uses paired
//! tables ([`S1Pair`]) where the level has them: one set of lookups for two outputs.
//!
//! Used on x86 and x86-64 with AVX2 and FMA, at the `sse2` level of x86 and x86-64 and at the
//! `neon` level of aarch64 (`super::dispatch`); elsewhere the ordered kernels run.

#![cfg_attr(
    not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")),
    allow(dead_code)
)]

use super::kernel::{round_even, s1, Mac, Sym};
use super::Op;

/// Lanes per vector: runs per pass.
pub(super) const W: usize = 4;

/// One vector: lane `w` belongs to run `w`.
#[derive(Clone, Copy, Debug, Default)]
#[repr(align(32))]
pub(super) struct Lanes(pub(super) [f64; W]);

/// The largest tap offset the lane kernels take.
pub(super) const MAX_M: usize = 128;

/// Whether the lane kernels take stage `s`.
pub(super) fn takes(s: &Sym) -> bool {
    s.fused && (1..=MAX_M).contains(&s.half_len())
}

/// The lane buffers of one worker, reused across passes.
#[derive(Debug, Default)]
pub(super) struct Bufs {
    a: Vec<Lanes>,
    b: Vec<Lanes>,
}

impl Bufs {
    /// Room for `n` vectors in each buffer.
    pub(super) fn reserve(&mut self, n: usize) {
        for v in [&mut self.a, &mut self.b] {
            v.reserve(n.saturating_sub(v.len()));
        }
    }
}

/// One pass: what `Plan::pass_run` computes for each run.
pub(super) struct Pass<'a> {
    pub lut: super::S1Src,
    /// The same S1 as paired tables, if the level uses them.
    pub pair: Option<&'a S1Pair>,
    pub ops: &'a [Op],
    /// The bytes of run `w` start at `bytes[starts[w]]`.
    pub bytes: &'a [u8],
    pub starts: [usize; W],
    /// The length of every level of a run, as `Plan::levels` gives it (padded).
    pub lens: &'a [usize],
}

/// Index bits of the paired S1 tables.
pub(super) const P_BITS: usize = 8;

/// One paired S1 table: two partial sums per chunk value, biased to be non-negative, in the
/// low and high 32 bits.
type PTable = [u64; 1 << P_BITS];

/// S1 tables for two outputs at once: the windows of outputs `k` and `k + 1` (one byte
/// later) are read as one window of `bytes + 1` bytes, cut into chunks as `S1Lut` cuts its
/// window, and each table entry holds the chunk's contribution to both outputs. Each
/// contribution is stored plus a bias (the table's largest absolute contribution), so that
/// the 32-bit halves are never negative; the sum of a window's entries keeps them apart (no
/// half reaches 2^32: [`S1Pair::worst`], checked by `sums_are_exact`), and subtracting the
/// biases gives the same integers as `S1Lut`. One set of lookups thus gives two outputs.
#[derive(Debug)]
pub(super) struct S1Pair {
    /// Bytes per window of one output.
    pub bytes: usize,
    /// One table per chunk of the joint window.
    tables: Vec<PTable>,
    /// The sum of the biases of each half.
    bias: [i64; 2],
}

impl S1Pair {
    /// Whether S1 in pairs falls back to the plain tables (`super::S1Src`): window sizes
    /// other than 8, 12 and 16 bytes, as `run` and `s1_lanes` choose.
    pub fn needs_lut(&self) -> bool {
        let n = self.tables.len();
        ![(8, 9), (12, 13), (16, 17)]
            .iter()
            .any(|&(b, joint)| self.bytes == b && n == pair_tables(joint))
    }

    /// The tables for windows of `bytes` bytes whose sample `i` (0 .. 8 `bytes`, in time
    /// order: bit 7 of byte 0 first) has the tap `tap(i)`.
    pub fn new(bytes: usize, tap: impl Fn(usize) -> i32) -> S1Pair {
        let joint = bytes + 1;
        let n = 8 * bytes;
        // The taps of sample `i` of the joint window in the two outputs.
        let h = |i: usize| -> [i64; 2] {
            [
                if i < n { i64::from(tap(i)) } else { 0 },
                if (8..n + 8).contains(&i) {
                    i64::from(tap(i - 8))
                } else {
                    0
                },
            ]
        };
        let mut chunks = Vec::new();
        for w in (0..joint).step_by(8) {
            let bits = 8 * (joint - w).min(8);
            for s in (0..bits).step_by(P_BITS) {
                chunks.push((8 * w + s, (bits - s).min(P_BITS)));
            }
        }
        let mut bias = [0i64; 2];
        let tables = chunks
            .into_iter()
            .map(|(first, bits)| {
                let sums: Vec<[i64; 2]> = (0..1usize << P_BITS)
                    .map(|v| {
                        let mut s = [0i64; 2];
                        for b in 0..bits {
                            // Bit `p` of byte `j` of the word is sample `8 j + 7 - p`.
                            let pos = first + b;
                            let t = h(8 * (pos / 8) + 7 - pos % 8);
                            let sign = if (v >> b) & 1 == 1 { 1 } else { -1 };
                            s[0] += sign * t[0];
                            s[1] += sign * t[1];
                        }
                        s
                    })
                    .collect();
                let b: [i64; 2] =
                    std::array::from_fn(|k| sums.iter().map(|s| s[k].abs()).max().unwrap());
                bias[0] += b[0];
                bias[1] += b[1];
                let mut t = [0u64; 1 << P_BITS];
                for (e, s) in t.iter_mut().zip(&sums) {
                    let lo = u64::try_from(s[0] + b[0]).unwrap();
                    let hi = u64::try_from(s[1] + b[1]).unwrap();
                    *e = lo | hi << 32;
                }
                t
            })
            .collect();
        S1Pair {
            bytes,
            tables,
            bias,
        }
    }

    /// The largest value a half of a window's sum can reach: twice its bias.
    #[cfg(test)]
    pub fn worst(&self) -> [i64; 2] {
        [2 * self.bias[0], 2 * self.bias[1]]
    }

    /// Bytes of tables.
    #[cfg(test)]
    pub fn size(&self) -> usize {
        std::mem::size_of_val(&self.tables[..])
    }
}

/// Where paired S1 outputs go: pair `k` (windows at bytes `2 k` and `2 k + 1`).
pub(super) trait PairSink {
    /// The number of pairs.
    fn pairs(&self) -> usize;
    /// Stores pair `k` (`k < pairs()`).
    fn put(&mut self, k: usize, x: f64, y: f64);
}

/// Every byte, in order.
pub(super) struct Flat<'a>(pub &'a mut [f64]);

impl PairSink for Flat<'_> {
    #[inline(always)]
    fn pairs(&self) -> usize {
        self.0.len() / 2
    }
    #[inline(always)]
    fn put(&mut self, k: usize, x: f64, y: f64) {
        let o: &mut [f64; 2] = (&mut self.0[2 * k..2 * k + 2]).try_into().unwrap();
        *o = [x, y];
    }
}

/// Even bytes into the first, odd bytes into the second.
pub(super) struct Split<'a>(pub &'a mut [f64], pub &'a mut [f64]);

impl PairSink for Split<'_> {
    #[inline(always)]
    fn pairs(&self) -> usize {
        self.0.len().min(self.1.len())
    }
    #[inline(always)]
    fn put(&mut self, k: usize, x: f64, y: f64) {
        self.0[k] = x;
        self.1[k] = y;
    }
}

/// S1 into lane `w` of `out` at every byte: `out[k].0[w]` over `bytes[k ..]` (`out.len()`
/// even; `B` = window bytes + 1, `T` tables).
#[inline(always)]
fn s1_pairs_lane<const B: usize, const T: usize>(
    t: &[PTable; T],
    bias: [i64; 2],
    bytes: &[u8],
    out: &mut [Lanes],
    w: usize,
) {
    for (k, o) in out.chunks_exact_mut(2).enumerate() {
        let win: &[u8; B] = bytes[2 * k..2 * k + B].try_into().unwrap();
        let mut sum = 0u64;
        let mut i = 0;
        for part in win.chunks(8) {
            let mut word = [0u8; 8];
            word[..part.len()].copy_from_slice(part);
            let word = u64::from_le_bytes(word);
            let mut s = 0;
            while s < 8 * part.len() {
                sum = sum.wrapping_add(t[i][((word >> s) as usize) & ((1 << P_BITS) - 1)]);
                i += 1;
                s += P_BITS;
            }
        }
        // In range: each half is below 2^32 and each bias below 2^31 (`sums_are_exact`).
        o[0].0[w] = i64::from(sum as u32).wrapping_sub(bias[0]) as f64;
        o[1].0[w] = i64::from((sum >> 32) as u32).wrapping_sub(bias[1]) as f64;
    }
}

/// S1 for each pair of `out` (`B` = window bytes + 1, `T` tables).
#[inline(always)]
fn s1_pairs_n<const B: usize, const T: usize>(
    t: &[PTable; T],
    bias: [i64; 2],
    bytes: &[u8],
    out: &mut impl PairSink,
) {
    let n = out.pairs();
    let Some(last) = n.checked_sub(1) else {
        return;
    };
    let bytes = &bytes[..2 * last + B];
    for k in 0..n {
        let win: &[u8; B] = bytes[2 * k..2 * k + B].try_into().unwrap();
        let mut sum = 0u64;
        let mut i = 0;
        for part in win.chunks(8) {
            let mut word = [0u8; 8];
            word[..part.len()].copy_from_slice(part);
            let word = u64::from_le_bytes(word);
            let mut s = 0;
            while s < 8 * part.len() {
                sum = sum.wrapping_add(t[i][((word >> s) as usize) & ((1 << P_BITS) - 1)]);
                i += 1;
                s += P_BITS;
            }
        }
        out.put(
            k,
            i64::from(sum as u32).wrapping_sub(bias[0]) as f64,
            i64::from((sum >> 32) as u32).wrapping_sub(bias[1]) as f64,
        );
    }
}

impl S1Pair {
    /// S1 for each pair of `out`: pair `k` over the windows at `bytes[2 k ..]` and
    /// `bytes[2 k + 1 ..]`; `lut` (the same filter) serves any other window size.
    #[inline(always)]
    pub(super) fn run(&self, lut: super::S1Src, bytes: &[u8], out: &mut impl PairSink) {
        const T9: usize = pair_tables(9);
        const T13: usize = pair_tables(13);
        const T17: usize = pair_tables(17);
        if let (8, Ok(t)) = (self.bytes, <&[PTable; T9]>::try_from(&self.tables[..])) {
            s1_pairs_n::<9, T9>(t, self.bias, bytes, out);
        } else if let (12, Ok(t)) = (self.bytes, <&[PTable; T13]>::try_from(&self.tables[..])) {
            s1_pairs_n::<13, T13>(t, self.bias, bytes, out);
        } else if let (16, Ok(t)) = (self.bytes, <&[PTable; T17]>::try_from(&self.tables[..])) {
            s1_pairs_n::<17, T17>(t, self.bias, bytes, out);
        } else {
            for k in 0..out.pairs() {
                let mut v = [0.0; 2];
                s1(lut.get(), bytes, 2 * k, 1, &mut v);
                out.put(k, v[0], v[1]);
            }
        }
    }
}

/// The stage inputs of a first Dec2 from S1 split into even (`ev[i]` at byte `2 i`) and
/// odd (`od[i]` at byte `2 i + 1`) streams: `(xe, xo)` with `xe[k]` = S1 at byte
/// `de + 2 k` and `xo[k]` at byte `dodd + 2 k`.
pub(super) fn split<'x, T>(ev: &'x [T], od: &'x [T], de: usize, dodd: usize) -> (&'x [T], &'x [T]) {
    let at = |d: usize| {
        if d % 2 == 0 {
            &ev[d / 2..]
        } else {
            &od[d / 2..]
        }
    };
    (at(de), at(dodd))
}

/// The number of tables of a joint window of `joint` bytes.
const fn pair_tables(joint: usize) -> usize {
    let mut n = 0;
    let mut w = 0;
    while w < joint {
        let bits = 8 * if joint - w < 8 { joint - w } else { 8 };
        n += bits.div_ceil(P_BITS);
        w += 8;
    }
    n
}

/// S1 of every run at every byte: `a[i].0[w]` over the window at byte `i` of run `w`.
#[inline(always)]
fn s1_lanes(p: &Pass<'_>, a: &mut [Lanes]) {
    const T9: usize = pair_tables(9);
    const T13: usize = pair_tables(13);
    const T17: usize = pair_tables(17);
    for w in 0..W {
        let bytes = &p.bytes[p.starts[w]..];
        let pr = p.pair.map(|pr| (pr.bytes, &pr.tables[..], pr.bias));
        if let Some((8, t, bias)) = pr.filter(|pr| pr.1.len() == T9) {
            s1_pairs_lane::<9, T9>(t.try_into().unwrap(), bias, bytes, a, w);
        } else if let Some((12, t, bias)) = pr.filter(|pr| pr.1.len() == T13) {
            s1_pairs_lane::<13, T13>(t.try_into().unwrap(), bias, bytes, a, w);
        } else if let Some((16, t, bias)) = pr.filter(|pr| pr.1.len() == T17) {
            s1_pairs_lane::<17, T17>(t.try_into().unwrap(), bias, bytes, a, w);
        } else {
            s1(p.lut.get(), bytes, 0, 1, a.iter_mut().map(|v| &mut v.0[w]));
        }
    }
}

/// `acc[g] += h[j] (X[hi + g + j] + X[lo + g - j])` over `j`, with `X[k] = x[S k]`. With
/// `WHOLE`, the windows are sliced once (no bounds checks in the loop) and whole vectors
/// loaded, which lets SSE2 additions read aligned memory operands: about 1.2x faster at the
/// `sse2` level. With AVX2 that form measured 10-15 % slower than the other.
#[inline(always)]
fn pairs<M: Mac, const S: usize, const SV: usize, const WHOLE: bool>(
    acc: &mut [[f64; W]; SV],
    h: &[f64],
    x: &[Lanes],
    hi: usize,
    lo: usize,
) {
    if WHOLE {
        let Some(last) = h.len().checked_sub(1) else {
            return;
        };
        let span = S * (SV - 1) + 1;
        let up = x[S * hi..S * (hi + last) + span].windows(span).step_by(S);
        let dn = x[S * (lo - last)..S * lo + span]
            .windows(span)
            .step_by(S)
            .rev();
        for ((up, dn), &hj) in up.zip(dn).zip(h) {
            for (g, acc) in acc.iter_mut().enumerate() {
                let (a, b) = (up[S * g].0, dn[S * g].0);
                for ((acc, a), b) in acc.iter_mut().zip(a).zip(b) {
                    *acc = M::mac(*acc, hj, a + b);
                }
            }
        }
        return;
    }
    debug_assert!(h.len() <= lo + 1 && S * (hi + h.len()) <= x.len());
    for (j, &hj) in h.iter().enumerate() {
        // `X[hi + j ..]` and `X[lo - j ..]`, `SV` vectors each. The offsets are in range
        // (asserted above; the slices check them again), so wrapping arithmetic gives the same
        // values without the overflow checks some release profiles add to this inner loop.
        let up = &x[S.wrapping_mul(hi.wrapping_add(j))..][..S * (SV - 1) + 1];
        let dn = &x[S.wrapping_mul(lo.wrapping_sub(j))..][..S * (SV - 1) + 1];
        for (g, acc) in acc.iter_mut().enumerate() {
            let (a, b) = (&up[S * g].0, &dn[S * g].0);
            for l in 0..W {
                acc[l] = M::mac(acc[l], hj, a[l] + b[l]);
            }
        }
    }
}

/// `acc[g] = c X[c + g]` with `X[k] = x[S k]`.
#[inline(always)]
fn centre<const S: usize, const SV: usize>(c0: f64, x: &[Lanes], c: usize) -> [[f64; W]; SV] {
    // Plain loops, no closures: with some release profiles (no LTO, overflow checks) the
    // closures of `array::from_fn` were not inlined, and the sums went through the stack
    // (docs/design.md, "Speed").
    let mut acc = [[0.0; W]; SV];
    for (g, a) in acc.iter_mut().enumerate() {
        for (a, &x) in a.iter_mut().zip(&x[S * (c + g)].0) {
            *a = c0 * x;
        }
    }
    acc
}

/// `out[i + g]` = `acc[g]` rescaled and rounded.
#[inline(always)]
fn store<const SV: usize>(acc: &[[f64; W]; SV], scale: f64, out: &mut [Lanes]) {
    for (o, a) in out[..SV].iter_mut().zip(acc) {
        for (d, &a) in o.0.iter_mut().zip(a) {
            *d = round_even(a * scale);
        }
    }
}

/// Fir1 over vectors: `out[i]` centred on `x[i + m]` (as `kernel::fir1`).
#[inline(always)]
fn fir1<M: Mac, const SV: usize, const WHOLE: bool>(s: &Sym, x: &[Lanes], out: &mut [Lanes]) {
    let m = s.half_len();
    let h = &s.full[1..];
    for (bi, o) in out.chunks_exact_mut(SV).enumerate() {
        let i = bi * SV;
        let mut acc = centre::<1, SV>(s.full[0], x, i + m);
        pairs::<M, 1, SV, WHOLE>(&mut acc, h, x, i + m + 1, i + m - 1);
        store(&acc, s.scale, o);
    }
}

/// Dec2 over vectors (as `kernel::dec2`), with `xe[k]` = `xe0[S k]`, `xo[k]` = `xo0[S k]`.
#[inline(always)]
fn dec2<M: Mac, const S: usize, const SV: usize, const WHOLE: bool>(
    s: &Sym,
    xe: &[Lanes],
    xo: &[Lanes],
    out: &mut [Lanes],
) {
    let (e, o) = (s.even.len() - 1, s.odd.len());
    let he = &s.even[1..];
    for (bi, d) in out.chunks_exact_mut(SV).enumerate() {
        let i = bi * SV;
        let mut acc = centre::<S, SV>(s.even[0], xe, i + e);
        if e > 0 {
            pairs::<M, S, SV, WHOLE>(&mut acc, he, xe, i + e + 1, i + e - 1);
        }
        pairs::<M, S, SV, WHOLE>(&mut acc, &s.odd, xo, i + o, i + o - 1);
        store(&acc, s.scale, d);
    }
}

/// Interp2 over vectors: `out[2 i]` = `w[i + o]`, `out[2 i + 1]` between `w[i + o]` and
/// `w[i + o + 1]` (as `kernel::interp2_odd` and `Plan::pass_run`).
#[inline(always)]
fn interp2<M: Mac, const SV: usize, const WHOLE: bool>(s: &Sym, w: &[Lanes], out: &mut [Lanes]) {
    let o = s.odd.len();
    for (bi, d) in out.chunks_exact_mut(2 * SV).enumerate() {
        let i = bi * SV;
        let mut acc = [[0.0; W]; SV];
        pairs::<M, 1, SV, WHOLE>(&mut acc, &s.odd, w, i + o + 1, i + o);
        let mut odd = [Lanes::default(); SV];
        store(&acc, s.scale * 2.0, &mut odd);
        for (g, d) in d.chunks_exact_mut(2).enumerate() {
            d[0] = w[i + o + g];
            d[1] = odd[g];
        }
    }
}

/// `n` rounded up to whole groups and blocks: `pad` is `Plan`'s block (a multiple of `SV`).
fn up(n: usize, pad: usize) -> usize {
    n.div_ceil(pad) * pad
}

/// Runs the pass; the outputs of run `w` end up in lane `w` of `bufs.a[..lens[ops.len()]]`,
/// which is returned. Blocks of `SV1` output vectors in Fir1 and Interp2, `SV2` in Dec2;
/// `WHOLE` as in `pairs`. `pad` is `Plan`'s block size.
#[inline(always)]
pub(super) fn run<'b, M: Mac, const SV1: usize, const SV2: usize, const WHOLE: bool>(
    p: &Pass<'_>,
    pad: usize,
    bufs: &'b mut Bufs,
) -> &'b [Lanes] {
    debug_assert!(pad % (2 * SV1) == 0 && pad % SV2 == 0);
    let Bufs { a, b } = bufs;
    // S1 at every byte: the first stage takes its even and odd inputs from it as later
    // stages do (two separate streams were slower).
    a.resize(up(p.lens[0], pad), Lanes::default());
    s1_lanes(p, a);
    for (k, op) in p.ops.iter().enumerate() {
        let n_out = p.lens[k + 1];
        match op {
            Op::Fir1(s) => {
                b.resize(up(n_out, pad), Lanes::default());
                fir1::<M, SV1, WHOLE>(s, a, b);
            }
            Op::Dec2(s) => {
                let m = s.half_len();
                let (e, o) = (s.even.len() - 1, s.odd.len());
                let (de, dodd) = (m - 2 * e, m + 1 - 2 * o);
                b.resize(up(n_out, pad), Lanes::default());
                dec2::<M, 2, SV2, WHOLE>(s, &a[de..], &a[dodd..], b);
            }
            Op::Interp2(s) => {
                let half = up(n_out / 2, pad);
                b.resize(2 * half, Lanes::default());
                interp2::<M, SV1, WHOLE>(s, a, b);
            }
        }
        std::mem::swap(a, b);
    }
    &a[..p.lens[p.ops.len()]]
}
