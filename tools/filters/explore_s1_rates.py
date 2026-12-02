#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Exploration for DSD128 and DSD256 input (DESIGN-dsd128-256.md, M1). NOT part of the
build and not checked by `design_precise.py --check`: it designs the first stage S1 for a
higher input rate with the same method, functions and rounding as `design_precise.py`,
and prints what the integer taps achieve, so that the tap count and the scale can be
chosen. Nothing is written.

    python3 tools/filters/explore_s1_rates.py --rate 1 --m 47            # DSD64: must print what
                                                                       # design_precise.py --report
                                                                       # prints for S1 (a check of this script)
    python3 tools/filters/explore_s1_rates.py --rate 2 --m 79 95 111      # DSD128
    python3 tools/filters/explore_s1_rates.py --rate 4 --m 143 191 239    # DSD256
    python3 tools/filters/explore_s1_rates.py --rate 2 --cutoff wide --m 95 127

`--rate` is the input rate over DSD64's (1, 2, 4). The output gives the worst stopband after each stage (floating-point design, integer rounding, integer search), so that a loss to rounding can be told from a design that never reached the aim. `--m` is the parameter of
`design_precise.design_s1(m, fp, fe)`: S1 has 2m + 1 taps (m = 47: 95 taps, a 12-byte
window; m = 63: 127 taps, `wide`). Memory: the improvement step holds a matrix of
(stopband points) x (taps) floats several times; at --rate 4 with --m 239 give it a few GB
or lower --pts. Requirements: tools/filters/requirements.txt.
"""

import argparse
import importlib.util
import os
import time

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("dp", os.path.join(HERE, "design_precise.py"))
dp = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(dp)


def stop_db(half, scale, stops, fs):
    """Stopband attenuation in dB per band of centre-out taps (scale: their DC sum)."""
    h = np.asarray(half, float) / scale
    return [-20 * np.log10(np.abs(dp.amp_half(h, dp.stop_grid([b], fs, 20000))).max()) for b in stops]


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--rate", type=int, choices=(1, 2, 4), required=True)
    ap.add_argument("--cutoff", choices=("standard", "wide"), default="standard")
    ap.add_argument("--m", type=int, nargs="+", required=True)
    ap.add_argument("--q", type=int, default=dp.Q_S1, help="tap scale 2^q (default 29)")
    ap.add_argument("--pts", type=int, default=3000, help="grid points per stopband")
    ap.add_argument("--iters", type=int, default=400, help="integer search steps (design_precise: 400)")
    ap.add_argument("--ds", type=float, default=170.0, help="design stopband in dB (design_precise: 170)")
    ap.add_argument("--anneal", type=int, default=0, help="annealing steps after the greedy search (default 0: none)")
    ap.add_argument("--seed", type=int, default=1, help="seed of the annealing")
    ap.add_argument("--dpass", type=float, default=5e-5, help="design passband ripple (design_precise: 5e-5)")
    args = ap.parse_args()
    fp, fe = (40e3, 48e3) if args.cutoff == "standard" else (80e3, 96e3)
    tag = (f"rate x{args.rate} {args.cutoff} ds={args.ds:g} iters={args.iters}"
           + (f" anneal={args.anneal} seed={args.seed}" if args.anneal else ""))
    for m in args.m:
        t0 = time.time()
        try:
            hf, v0, v1, stops, fs = dp.s1_stages_x(args.rate, m, fp, fe, args.q, args.ds, args.anneal,
                                                   args.seed, args.iters, args.pts, args.dpass)
        except (RuntimeError, np.linalg.LinAlgError, ValueError) as e:
            print(f"{tag} m={m}: design failed: {type(e).__name__}: {e}  [{time.time() - t0:.0f} s]",
                  flush=True)
            continue
        dc = hf[0] + 2 * hf[1:].sum()
        stage = {
            "float": stop_db(hf, dc, stops, fs),
            "rounded": stop_db(v0, 2.0**args.q, stops, fs),
            "final": stop_db(v1, 2.0**args.q, stops, fs),
        }
        h1 = np.asarray(v1, float) / 2**args.q
        rp = np.abs(dp.amp_half(h1, np.linspace(0, dp.rad(fp, fs), 4000)) - 1).max()
        rp20 = np.abs(dp.amp_half(h1, np.linspace(0, dp.rad(20e3, fs), 2000)) - 1).max()
        x = dp.sum_abs(v1)
        taps = 2 * len(v1) - 1
        over = " OVER the 32-bit table limit" if x >= 2**31 else ""
        print(f"{tag} q={args.q} m={m}: {taps} taps ({(taps + 7) // 8} bytes window), sum|taps| "
              f"2^{np.log2(x):.2f} (limit 2^31){over}, ripple {rp:.1e} (to 20 kHz {rp20:.1e}); worst stopband dB: "
              f"float {min(stage['float']):.1f}, rounded {min(stage['rounded']):.1f}, "
              f"final {min(stage['final']):.1f}; final per band: "
              + " ".join(f"{b:.1f}" for b in stage["final"]) + f"  [{time.time() - t0:.0f} s]", flush=True)


if __name__ == "__main__":
    main()
