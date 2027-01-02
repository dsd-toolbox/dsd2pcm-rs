#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""The filter itself: the composite response of a decimator's stage chain, from its taps.

    python filters.py --tables PATH/tables.rs [--pysacd PATH/pysacd_taps.rs] --out filters.json

Reads the integer taps of dsd2pcm's default filter (`tables.rs`, copied from
scarletbook-pcm 0.7.0) and, optionally, the taps of the pysacd preset (`pysacd_taps.rs`), and
computes for every rate and cutoff, with the rounding between stages ignored (the
end-to-end analysis covers it):

- the composite impulse response at 2.8224 MHz, or at the input rate for the precise filter's
  DSD128 and DSD256 plans (each stage upsampled to that rate and
  convolved; multistage decimation is equivalent to this one filter followed by keeping
  every d-th sample);
- the magnitude response (2^22-point FFT, 0.67 Hz bins, to 1.4112 MHz);
- passband ripple (to 20 kHz and to the passband edge), the -0.1, -1 and -3 dB points;
- stopband attenuation (the smallest from the stopband edge to 1.4112 MHz) and the worst
  alias: the largest response at any frequency that folds into 0-20 kHz, or into the
  passband, of the output rate; for 352.8 kHz output of the 30 and 40 kHz filters, which
  interpolate from 176.4 kHz, also the images of the interpolation;
- the impulse response at the output rate (phase 0), its length above -60 and -120 dB of
  the peak before and after the peak, the step response's overshoot, and the delay.
"""

import argparse
import json
import re
import struct

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

FS64 = 2_822_400
NFFT64 = 1 << 22


def parse_tables(path):
    src = open(path).read()
    out = {m.group(1): int(m.group(2)) for m in re.finditer(r"const (Q_\w+): i32 = (\d+);", src)}
    for m in re.finditer(r"const (\w+): \[i32; (\d+)\] = \[(.*?)\];", src, re.S):
        out[m.group(1)] = np.array([int(v) for v in re.findall(r"-?\d+", m.group(3))], np.float64)
        assert len(out[m.group(1)]) == int(m.group(2))
    return out


def parse_pysacd(path):
    src = open(path).read()
    out = {}
    for m in re.finditer(r"const (H\d): \[(u64|u32); (\d+)\] = \[(.*?)\];", src, re.S):
        vals = [int(v, 16) for v in re.findall(r"0x[0-9a-f]+", m.group(4))]
        if m.group(2) == "u64":
            out[m.group(1)] = np.array([struct.unpack("<d", struct.pack("<Q", v))[0] for v in vals])
        else:
            out[m.group(1)] = np.array([struct.unpack("<f", struct.pack("<I", v))[0] for v in vals], np.float64)
    return out


def full(half):
    """Symmetric taps from the centre out -> the whole filter."""
    return np.concatenate([half[:0:-1], half])


def up(h, k):
    if k == 1:
        return h
    y = np.zeros((len(h) - 1) * k + 1)
    y[::k] = h
    return y


def chain(stages):
    """stages: [(taps, upsampling factor to 2.8224 MHz)] -> the composite at 2.8224 MHz."""
    # From the last stage back, each at its own rate: much cheaper than at 2.8224 MHz.
    h, at = np.array([1.0]), stages[-1][1]
    for taps, k in reversed(stages):
        h, at = np.convolve(up(h, at // k), taps / taps.sum()), k
    return up(h, at)


def plans(t):
    s1, s1w, hb, f40, f30, f80 = (full(t[k]) for k in ("S1", "S1_WIDE", "HB", "F40", "F30", "F80"))
    dc = {k: float(full(t[k]).sum() / (2**26 if k.startswith("S1") else 2**24)) for k in t}
    p = {}
    for cut, f in (("40", f40), ("30", f30)):
        for rate in (88200, 176400):
            p[(rate, cut)] = {"stages": [(s1, 1), (hb, 8), (f, 16)], "interp": None}
        p[(352800, cut)] = {"stages": [(s1, 1), (hb, 8), (f, 16)], "interp": hb}
    p[(176400, "wide")] = {"stages": [(s1w, 1), (f80, 8)], "interp": None}
    p[(352800, "wide")] = {"stages": [(s1w, 1), (f40, 8)], "interp": None}
    return p, dc


def precise_plans(t, mult=1):
    """The precise filter (`tables_precise.rs`): S1, the prefilter P, the half-band and each
    sharp filter twice; at 352.8 kHz the interpolation is the half-band and P; at 44.1 kHz P
    and the half-band run twice and the sharp filter is F20. `mult` is 1, 2 or 4 for DSD64,
    DSD128 or DSD256 input: each has its own S1, and the later stages are the same."""
    x = "" if mult == 1 else f"_X{mult}"
    t = {**t, "S1": t["S1" + x], "S1_WIDE": t["S1" + x + "_WIDE"],
         "Q_S1": t["Q_S1" + x], "Q_S1_WIDE": t["Q_S1" + x + "_WIDE"]}
    s1, s1w, pf, hb, f40, f30, f80 = (full(t[k]) for k in ("S1", "S1_WIDE", "P", "HB", "F40", "F30", "F80"))
    dc = {k: float(full(t[k]).sum() / 2 ** t["Q_" + k]) for k in ("S1", "S1_WIDE", "P", "HB", "F40", "F30", "F80", "F20")}
    f20 = full(t["F20"])
    p = {(44100, "20"): {"stages": [(s1, 1), (pf, 8), (hb, 8), (pf, 16), (hb, 16), (f20, 32), (f20, 32)], "interp": None}}
    for cut, f in (("40", f40), ("30", f30)):
        st = [(s1, 1), (pf, 8), (hb, 8), (f, 16), (f, 16)]
        for rate in (88200, 176400):
            p[(rate, cut)] = {"stages": st, "interp": None}
        p[(352800, cut)] = {"stages": st, "interp": np.convolve(hb / hb.sum(), pf / pf.sum())}
    p[(176400, "wide")] = {"stages": [(s1w, 1), (f80, 8), (f80, 8)], "interp": None}
    p[(352800, "wide")] = {"stages": [(s1w, 1), (f40, 8), (f40, 8)], "interp": None}
    for plan in p.values():
        s1_, *rest = plan["stages"]
        plan["stages"] = [s1_] + [(h, k * mult) for h, k in rest]
        plan["mult"] = mult
    return p, dc


def pysacd_plans(t):
    h1, h2, h3 = t["H1"], t["H2"], t["H3"]
    dc = {"H1": float(h1.sum()), "H2": float(h2.sum()), "H3": float(h3.sum())}
    return {
        (88200, "pysacd"): {"stages": [(h1, 1), (h2, 8), (h3, 16)], "interp": None},
        (176400, "pysacd"): {"stages": [(h1, 1), (h2, 8)], "interp": None},
    }, dc


EDGES = {"20": (20000, 24100), "40": (40000, 48000), "30": (30000, 36000), "pysacd": (40000, 48000)}


def analyse(rate, cut, plan):
    mult = plan.get("mult", 1)
    FS, NFFT = FS64 * mult, NFFT64 * mult  # the same bins in Hz at every input rate
    h = chain(plan["stages"])
    d = FS // rate if plan["interp"] is None else FS // 176400
    H = np.abs(np.fft.rfft(h, NFFT))
    f = np.fft.rfftfreq(NFFT, 1 / FS)
    db = 20 * np.log10(np.maximum(H, 1e-300))
    if plan["interp"] is not None:
        # 352.8 kHz from 176.4 kHz: the interpolator's response in the passband.
        hi = chain([(plan["interp"], 8 * mult)])
        Hi = np.abs(np.fft.rfft(hi, NFFT))
        dbo = db + 20 * np.log10(np.maximum(Hi, 1e-300))
    else:
        dbo = db
    if cut == "wide":
        pas, stop = 80000, (88200 if rate == 176400 else 96000)
    else:
        pas, stop = EDGES[cut]
    if cut == "pysacd" and rate == 176400:
        pas, stop = 60000, 88200
    r20 = dbo[(f >= 0) & (f <= 20000)]
    rpe = dbo[(f >= 0) & (f <= pas)]

    def cross(level):
        i = np.argmax(dbo < level)
        return float(f[i])

    sb = db[(f >= stop) & (f <= FS / 2)]
    out_rate = FS // d
    # Aliases: every frequency above the output Nyquist that folds into a band.
    fold = np.abs(((f + out_rate / 2) % out_rate) - out_rate / 2)
    above = f > out_rate / 2
    al20 = db[above & (fold <= 20000)]
    alpb = db[above & (fold <= pas)]
    res = {
        "input_rate": FS, "rate": rate, "cutoff": cut, "pass_hz": pas, "stop_hz": stop,
        "dc_gain_db": float(dbo[0]),
        "ripple_20k_db": float((r20.max() - r20.min()) / 2),
        "ripple_pass_db": float((rpe.max() - rpe.min()) / 2),
        "max_dev_20k_db": float(np.abs(r20).max()),
        "max_dev_pass_db": float(np.abs(rpe).max()),
        "minus0_1_hz": cross(-0.1), "minus1_hz": cross(-1.0), "minus3_hz": cross(-3.0),
        "stopband_db": float(-sb.max()),
        "worst_alias_20k_db": float(-al20.max()),
        "worst_alias_pass_db": float(-alpb.max()),
        "taps_2m8": int(len(h)),
    }
    # Rejection of each band that folds onto 0-20 kHz of the output: k x out_rate +- 20 kHz.
    bands = []
    for k in range(1, int(FS / 2 // out_rate) + 1):
        lo, hi = k * out_rate - 20000, k * out_rate + 20000
        sel = (f >= lo) & (f <= min(hi, FS / 2))
        if sel.any():
            bands.append({"lo_hz": lo, "hi_hz": hi, "rejection_db": float(-db[sel].max())})
    res["alias_bands"] = bands
    if plan["interp"] is not None:
        # Images of the 176.4 kHz signal around 176.4 kHz, weighted by the interpolator.
        fi = f[(f > 88200) & (f < 176400)]
        img = np.interp(176400 - fi, f, db) + np.interp(fi, f, 20 * np.log10(np.maximum(Hi, 1e-300)))
        res["images_db"] = float(-img.max())
    # Output-rate impulse (phase 0: the output sample centred on the impulse) and step.
    c = (len(h) - 1) // 2
    hp = h[int(np.argmax(np.abs(h))) % d::d]
    peak = np.argmax(np.abs(hp))
    lev = 20 * np.log10(np.maximum(np.abs(hp) / np.abs(hp[peak]), 1e-300))
    above60 = np.nonzero(lev > -60)[0]
    above120 = np.nonzero(lev > -120)[0]
    res["pre_ring_60_samples"] = int(peak - above60[0])
    res["post_ring_60_samples"] = int(above60[-1] - peak)
    # Ringing in time, from the composite at 2.8224 MHz (independent of the output phase):
    # how long before and after the centre the response stays above -60 / -120 dB.
    ctr = (len(h) - 1) / 2
    for lv in (60, 120):
        idx = np.nonzero(np.abs(h) > np.abs(h).max() * 10 ** (-lv / 20))[0]
        res[f"pre_ring_{lv}_ms"] = float((ctr - idx[0]) / FS * 1e3)
        res[f"post_ring_{lv}_ms"] = float((idx[-1] - ctr) / FS * 1e3)
    res["symmetric"] = bool(np.allclose(h, h[::-1], rtol=0, atol=1e-15 * np.abs(h).max()))
    step = np.cumsum(h)
    res["step_overshoot_pct"] = float((step.max() - step[-1]) / step[-1] * 100)
    res["latency_ms"] = c / FS * 1e3
    if plan["interp"] is not None:
        res["latency_ms"] += (len(plan["interp"]) - 1) / 2 / 352800 * 1e3
    # Curves for the plots (decimated; magnitude to 400 kHz, the impulse at 2.8224 MHz).
    # Each point is the largest response in a 50 Hz bucket (75 bins), to 400 kHz.
    sel = f <= 400000
    nb = 75
    m = int(sel.sum()) // nb * nb
    fb = f[:m].reshape(-1, nb).mean(1)
    db_b = dbo[:m].reshape(-1, nb).max(1)
    res["curve"] = {"f": fb.round(1).tolist(), "db": np.maximum(db_b, -200).round(5).tolist()}
    # The whole range to 1.4112 MHz, the largest response in 400 Hz buckets (600 bins).
    nb2 = 600
    m2 = len(f) // nb2 * nb2
    res["curve_full"] = {"f": f[:m2].reshape(-1, nb2).mean(1).round(0).tolist(),
                         "db": np.maximum(db[:m2].reshape(-1, nb2).max(1), -200).round(3).tolist()}
    w = int(0.0015 * FS)
    seg = h[max(0, c - w): c + w + 1] / np.abs(h).max()
    res["impulse_2m8"] = {"t0_us": -min(w, c) / FS * 1e6, "dt_us": 1e6 / FS, "v": seg.round(8).tolist()}
    return res


def apply(plan, dsf, rate, out):
    """The composite filter in 64-bit floating point, with no rounding between stages and
    no output word length, applied to a DSF file: a reference that shows what the taps
    alone allow (decimating plans only)."""
    import dsdio

    FS = FS64
    chans, fs, n = dsdio.read_dsf(dsf)
    assert fs == FS and plan["interp"] is None
    h = chain(plan["stages"])
    c = (len(h) - 1) // 2
    d = FS // rate
    from scipy.signal import fftconvolve

    ys = []
    for ch in chans:
        x = np.unpackbits(ch)[:n].astype(np.float64) * 2 - 1
        y = fftconvolve(x, h)[c:c + n]  # y[i] centred on input sample i
        ys.append(y[::d])
    dsdio.write_wav_float(out, np.stack(ys, 1), rate)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tables", required=True, help="dsd2pcm's crates/dsd2pcm/src/decimator/tables.rs")
    ap.add_argument("--pysacd", help="dsd2pcm's crates/dsd2pcm/src/filters/pysacd_taps.rs")
    ap.add_argument("--precise", help="dsd2pcm's crates/dsd2pcm/src/decimator/tables_precise.rs")
    ap.add_argument("--out", required=True, help="filters.json, or with --apply the output WAV")
    ap.add_argument("--apply", help="a DSF file to filter with the exact composite in floating point")
    ap.add_argument("--rate", type=int, default=176400)
    ap.add_argument("--cutoff", default="40", help="30, 40, wide or pysacd; precise-20 (44.1 kHz), precise-30, precise-40 or precise-wide with --precise")
    a = ap.parse_args()
    if a.apply:
        p, _ = plans(parse_tables(a.tables))
        if a.pysacd:
            p.update(pysacd_plans(parse_pysacd(a.pysacd))[0])
        if a.precise:
            p.update({(r, "precise-" + c): v for (r, c), v in precise_plans(parse_tables(a.precise))[0].items()})
        apply(p[(a.rate, a.cutoff)], a.apply, a.rate, a.out)
        return
    p, dc = plans(parse_tables(a.tables))
    out = {"stage_dc_gain": dc, "filters": []}
    for (rate, cut), plan in sorted(p.items()):
        out["filters"].append(analyse(rate, cut, plan))
    if a.pysacd:
        pp, pdc = pysacd_plans(parse_pysacd(a.pysacd))
        out["pysacd_stage_dc_gain"] = pdc
        for (rate, cut), plan in sorted(pp.items()):
            out["filters"].append(analyse(rate, cut, plan))
    if a.precise:
        pp, pdc = precise_plans(parse_tables(a.precise))
        out["precise_stage_dc_gain"] = pdc
        for (rate, cut), plan in sorted(pp.items()):
            r = analyse(rate, cut, plan)
            r["filter"] = "precise"
            out["filters"].append(r)
        # DSD128 and DSD256 input apart, so that a rate and cutoff name one entry of `filters`.
        out["high_rate_filters"] = []
        for mult in (2, 4):
            for (rate, cut), plan in sorted(precise_plans(parse_tables(a.precise), mult)[0].items()):
                r = analyse(rate, cut, plan)
                r["filter"] = "precise"
                out["high_rate_filters"].append(r)
    json.dump(out, open(a.out, "w"))
    for r in out["filters"] + out.get("high_rate_filters", []):
        print({k: (round(v, 5) if isinstance(v, float) else v) for k, v in r.items() if k not in ("curve", "impulse_2m8")})


if __name__ == "__main__":
    main()
