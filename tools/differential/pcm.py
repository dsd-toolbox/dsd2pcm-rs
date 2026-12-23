#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Convert one DSD signal with dsd2pcm and with dsd-measure's reference decoder, and hold the
difference to a written limit.

    python3 -I tools/differential/pcm.py --dsd2pcm target/release/dsd2pcm --dsd-measure dsd-measure
    ... --plant filter|gain    convert with another filter, or 0.01 dB louder: must exit 1

The two filters differ, so the samples do; what is judged is how far below the signal the
difference lies (the null depth, 20 Hz to 20 kHz), the level and the delay. README.md in this directory
gives the reason for each limit.

Exit status: 0 within the limits, 1 outside, 2 the comparison could not run. Standard library only.
"""

import argparse
import concurrent.futures
import json
import math
import os
import shlex
import subprocess
import sys
import tempfile

DSD_MEASURE_VERSION = "0.1.4"
REFERENCE_CHAIN = "2"
MIN_SECONDS = 10
JOBS = 3  # conversions compared at the same time

#: How far (us) the measured delay may be from the expected one.
DELAY_WITHIN = 0.05

#: filter, cutoff, output rate, least null depth (dB), largest level difference (dB), delay (us).
LIMITS = [
    ("precise", "40", 88200, 82, 0.0022, 0),
    ("precise", "40", 176400, 82, 0.0022, 0),
    ("precise", "40", 352800, 81, 0.0022, 0),
    ("precise", "wide", 176400, 83, 0.0022, 0),
    ("precise", "wide", 352800, 83, 0.0022, 0),
    ("fast", "40", 88200, 75, 0.0040, 0),
    ("fast", "40", 176400, 75, 0.0040, 0),
    ("fast", "40", 352800, 75, 0.0040, 0),
    ("pysacd", "40", 88200, 111, 0.0001, 3.01),
    ("pysacd", "40", 176400, 111, 0.0001, -2.66),
]


class CannotRun(Exception):
    """The comparison itself failed: never a pass and never a finding."""


def run(cmd):
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=600, check=False)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise CannotRun(f"{cmd[0]}: {e}") from e
    if p.returncode != 0:
        raise CannotRun(f"{shlex.join(cmd)}: status {p.returncode}\n{(p.stdout + p.stderr)[-2000:]}")
    return p.stdout


def null(a, signal, out, name, rate, options):
    """The per-channel results of `dsd-measure null`, the reference decoder first."""
    command = f"{shlex.quote(os.path.abspath(a.dsd2pcm))} {{input}} {{output}} --rate {rate} {options}"
    run([a.dsd_measure, "null", signal, f"reference@{rate}", f"{name}={command}", "-o", out])
    try:
        with open(os.path.join(out, "results.json"), encoding="utf-8") as f:
            doc = json.load(f)
        if doc["versions"]["reference_chain"] != REFERENCE_CHAIN:
            raise CannotRun(f"reference chain {doc['versions']['reference_chain']}, the limits are for {REFERENCE_CHAIN}")
        if [d["rate"] for d in doc["devices"]] != [rate, rate]:
            raise CannotRun(f"{name}: output rates {[d['rate'] for d in doc['devices']]}")
        (pair,) = doc["pairs"]
        result = pair["result"]
        rows = [(pair["verdict"]["depth_db"], c["gain_db"], c["delay_us"], c["polarity_inverted"]) for c in result["channels"]]
        if not rows or result["seconds"] < MIN_SECONDS:
            raise CannotRun(f"{name}: {len(rows)} channels, {result['seconds']} s compared")
    except (OSError, ValueError, KeyError) as e:
        raise CannotRun(f"{name}: no usable results.json: {e!r}") from e
    return rows


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--dsd2pcm", required=True)
    ap.add_argument("--dsd-measure", required=True)
    ap.add_argument("--plant", choices=["filter", "gain"])
    a = ap.parse_args()
    version = run([a.dsd_measure, "--version"]).strip()
    if version.split()[-1] != DSD_MEASURE_VERSION:
        raise CannotRun(f"dsd-measure is {version!r}, the limits are for {DSD_MEASURE_VERSION}")
    print("reference path: dsd-measure", version, "reference chain", REFERENCE_CHAIN)
    # A plant is one difference in the default conversion.
    rows = [r for r in LIMITS if r[:3] == ("precise", "40", 176400)] if a.plant else LIMITS
    if not rows:
        raise CannotRun("nothing to compare")
    outside = 0
    with tempfile.TemporaryDirectory(prefix="dsd-differential-") as tmp:
        run([a.dsd_measure, "signals", tmp, "--profile", "quick", "--only", "multitone"])
        signal = os.path.join(tmp, "multitone.dsf")
        if not os.path.isfile(signal):
            raise CannotRun("dsd-measure wrote no multitone.dsf")
        print("| filter | cutoff | rate | null depth (dB) | at least | level (dB) | within | delay (us) | expected | |")
        print("|---|---|---:|---:|---:|---:|---:|---:|---:|---|")

        def measure(row):
            filt, cutoff, rate = row[:3]
            options = f"--filter {'fast' if a.plant == 'filter' else filt} --cutoff {cutoff}"
            if a.plant == "gain":
                options += " --gain 0.01"
            name = f"{filt}-{cutoff}-{rate}"
            return null(a, signal, os.path.join(tmp, name), name, rate, options)

        with concurrent.futures.ThreadPoolExecutor(JOBS) as pool:
            for (filt, cutoff, rate, least, level, late), channels in zip(rows, pool.map(measure, rows)):
                for depth, gain, delay, inverted in channels:
                    # No depth means dsd-measure does not trust its own alignment of the two.
                    ok = depth is not None and math.isfinite(depth) and depth >= least
                    ok = ok and abs(gain) <= level and abs(delay - late) <= DELAY_WITHIN and not inverted
                    outside += not ok
                    shown = "none" if depth is None else f"{depth:.2f}"
                    print(f"| {filt} | {cutoff} | {rate} | {shown} | {least} | {gain:+.6f} | {level} | {delay:+.3f} | {late} | {'ok' if ok else 'OUTSIDE'} |", flush=True)
    print(f"{outside} outside the limits")
    return 1 if outside else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except CannotRun as e:
        print(f"CANNOT RUN: {e}", file=sys.stderr)
        sys.exit(2)
