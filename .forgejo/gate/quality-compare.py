#!/usr/bin/env python3
"""Item 11 of docs/release-test-plan.md, machine part: compare dsd-measure's per-device results of the
candidate ("new ...") with those of the previous release ("old ...") and read the null tests.

    quality-compare.py REPORT_DIR NULL_DIR OUT.md

A figure worse by 0.01 dB or more, or a null that is not identical between old and new fast (same
filter, cutoff and rate), exits 1. Changes for the better, and the precise filter against the old
default, are listed. An accepted regression goes in docs/quality/X.Y.Z.md; the gate does not accept it."""
import json, sys, pathlib

report, nulls, out = map(pathlib.Path, sys.argv[1:4])
# (label, getter, higher_is_better)
FIG = [
    ("SINAD", lambda m: m["tone_0dbsacd"]["sinad_db"], True),
    ("THD", lambda m: m["tone_0dbsacd"]["thd_db"], False),
    ("noise 20-20k", lambda m: m["noise"]["unweighted_dbfs"], False),
    ("alias rejection", lambda m: -m["alias_tones"]["worst_image_db"], True),
]
dev = {}
for d in sorted(report.iterdir()):
    r = d / "results.json"
    if r.is_file() and d.name != "comparison":
        dev[d.name] = json.loads(r.read_text())["metrics"]
rows, bad = [], 0
for name, m in dev.items():
    if not name.startswith("new-"):
        continue
    key = name[4:]
    old = dev.get("old-" + key)
    if old is None:
        rows.append(f"| {key} | (no old device: new only) | | | |")
        continue
    cells = []
    for label, get, up in FIG:
        try:
            a, b = get(old), get(m)
        except (KeyError, TypeError):
            cells.append("n/a")
            continue
        d_ = (b - a) if up else (a - b)  # positive: better
        if label == "alias rejection":
            a, b = -a, -b
        flag = "WORSE" if d_ <= -0.01 else ("better" if d_ >= 0.01 else "same")
        if flag == "WORSE":
            bad += 1
        cells.append(f"{a:.2f} -> {b:.2f} ({flag})")
    rows.append(f"| {key} | " + " | ".join(cells) + " |")
nrows, nbad = [], 0
for d in sorted(nulls.iterdir()) if nulls.is_dir() else []:
    r = d / "results.json"
    if not r.is_file():
        continue
    for p in json.loads(r.read_text())["pairs"]:
        tier = p["verdict"]["tier"]
        fast_pair = " fast " in p["a"] and " fast " in p["b"]
        flag = ""
        if fast_pair and tier != "identical":
            flag = "NOT IDENTICAL (fast vs fast)"
            nbad += 1
        nrows.append(f"| {p['a']} vs {p['b']} | {tier} | {p['verdict'].get('depth_db', 0):.1f} dB | {flag} |")
text = ["# Quality comparison, candidate against the previous release", "",
        "| device | " + " | ".join(l for l, _, _ in FIG) + " |", "|---|---|---|---|---|", *rows, "",
        "| null test | verdict | depth | flag |", "|---|---|---|---|", *nrows, "",
        f"worse figures: {bad}; non-identical fast nulls: {nbad}; devices compared: {len(rows)}; nulls: {len(nrows)}"]
out.write_text("\n".join(text) + "\n")
print("\n".join(text))
if not rows or not nrows:
    print("no results to compare"); sys.exit(1)
sys.exit(1 if bad or nbad else 0)
