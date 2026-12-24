#!/usr/bin/env python3
"""Item 11 of docs/release-test-plan.md, machine part: compare audioproof's per-device results of the
candidate ("new ...") with those of the previous release ("old ...") and read the null tests.

    quality-compare.py REPORT_DIR NULL_DIR OUT.md

A figure worse by 0.01 dB or more, or a null that is not identical between old and new fast (same
filter, cutoff and rate), exits 1. So does a new device without an old one, or a pair without a figure
to compare: nothing was compared then, and that is not a pass (aclater/dsd2pcm-work#512). Changes for the
better are listed, and so is a precise or pysacd null that is not identical: it is a fault only if a figure is worse or the level differs by
0.01 dB or more. An accepted regression goes in docs/quality/X.Y.Z.md; the gate does not accept it."""
import json, sys, pathlib

if sys.argv[1:] == ["--self-test"]:
    import subprocess, tempfile

    def case(old, new, tier="identical", kind="precise", chan=None):
        """Exit code of a comparison of one precise device; OLD/NEW: SINAD, or None for no device; TIER: the null's verdict."""
        with tempfile.TemporaryDirectory() as t:
            t = pathlib.Path(t)
            for name, v in (("old", old), ("new", new)):
                if v is None:
                    continue
                d = t / "report" / f"{name}-precise-40-88200"
                d.mkdir(parents=True)
                m = {"tone_0dbsacd": {"sinad_db": v, "thd_db": -160.0}, "noise": {"unweighted_dbfs": -148.9}} if v else {}
                (d / "results.json").write_text(json.dumps({"metrics": m}))
            d = t / "null" / "p"
            d.mkdir(parents=True)
            ch = {"gain_db": 0.0, "polarity_inverted": False, "delay_samples": 0.0}
            ch.update(chan if isinstance(chan, dict) else {})
            (d / "results.json").write_text(json.dumps({"pairs": [{"a": f"old {kind} 40", "b": f"new {kind} 40", "verdict": {"tier": tier, "depth_db": 300},
                                                                   "result": {"channels": [ch] if chan != "none" else []}}]}))
            return subprocess.run([sys.executable, "-I", __file__, str(t / "report"), str(t / "null"), str(t / "o.md")], capture_output=True).returncode

    cases = [("the same", 141.75, 141.75, 0), ("better", 141.75, 142.0, 0), ("worse", 141.75, 141.70, 1),
             ("no old device", None, 141.75, 1), ("no figures", 0, 0, 1),
             ("null differs, same figures", 141.75, 141.75, 0, "differs"), ("null differs, worse", 141.75, 141.70, 1, "differs"),
             ("fast, 0.05 dB louder but graded identical", 141.75, 141.75, 1, "identical", "fast", {"gain_db": 0.05}),
             ("fast, inverted but graded identical", 141.75, 141.75, 1, "identical", "fast", {"polarity_inverted": True}),
             ("fast, delayed but graded identical", 141.75, 141.75, 1, "identical", "fast", {"delay_samples": 1.0}),
             ("fast, same level, polarity and delay", 141.75, 141.75, 0, "identical", "fast"),
             ("precise, inverted", 141.75, 141.75, 1, "identical", "precise", {"polarity_inverted": True}),
             ("precise, 0.05 dB louder", 141.75, 141.75, 1, "identical", "precise", {"gain_db": 0.05}),
             ("precise, 0.001 dB louder", 141.75, 141.75, 0, "differs", "precise", {"gain_db": 0.001}),
             ("no channel figures in the null", 141.75, 141.75, 1, "identical", "precise", "none")]
    failed = [c[0] for c in cases if case(c[1], c[2], *c[4:]) != c[3]]
    print("quality-compare self-test:", "FAILED " + ", ".join(failed) if failed else "ok, %d cases" % len(cases))
    sys.exit(bool(failed))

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
        rows.append(f"| {key} | NOT COMPARED (no old device) | | | |")
        bad += 1
        continue
    cells, compared = [], 0
    for label, get, up in FIG:
        try:
            a, b = get(old), get(m)
        except (KeyError, TypeError):
            cells.append("n/a")
            continue
        compared += 1
        d_ = (b - a) if up else (a - b)  # positive: better
        if label == "alias rejection":
            a, b = -a, -b
        flag = "WORSE" if d_ <= -0.01 else ("better" if d_ >= 0.01 else "same")
        if flag == "WORSE":
            bad += 1
        cells.append(f"{a:.2f} -> {b:.2f} ({flag})")
    if compared < 3:    # alias rejection does not exist at 352800; the other three always do
        cells[0] += " NOT COMPARED"
        bad += 1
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
        chans = (p.get("result") or {}).get("channels") or []
        # audioproof's null fits and removes gain and polarity before it grades, so "identical" alone does not exclude a louder or
        # inverted build: read them for every pair. A pair without channel figures is a fault (nothing was compared).
        if not chans:
            flag = "NO CHANNEL FIGURES"
            nbad += 1
        for ch in chans:
            g, pol, dl = ch.get("gain_db"), ch.get("polarity_inverted"), ch.get("delay_samples")
            if pol is not False or not isinstance(g, (int, float)) or not isinstance(dl, (int, float)):
                flag = flag or "POLARITY INVERTED OR GAIN/DELAY MISSING"
                nbad += 1
            elif fast_pair and (abs(g) >= 1e-6 or dl != 0):
                flag = flag or f"FAST PAIR NOT AT THE SAME LEVEL OR DELAY (gain {g:.6f} dB, delay {dl} samples)"
                nbad += 1
            elif abs(g) >= 0.01:
                flag = flag or f"NOT AT THE SAME LEVEL (gain {g:.4f} dB)"
                nbad += 1
        if fast_pair and tier != "identical":
            flag = flag or "NOT IDENTICAL (fast vs fast)"
            nbad += 1
        elif tier != "identical" and not flag:
            flag = "not identical (listed, no fault by itself)"
        nrows.append(f"| {p['a']} vs {p['b']} | {tier} | {p['verdict'].get('depth_db', 0):.1f} dB | {flag} |")
text = ["# Quality comparison, candidate against the previous release", "",
        "| device | " + " | ".join(l for l, _, _ in FIG) + " |", "|---|---|---|---|---|", *rows, "",
        "| null test | verdict | depth | flag |", "|---|---|---|---|", *nrows, "",
        f"worse or missing figures: {bad}; non-identical fast nulls: {nbad}; devices compared: {len(rows)}; nulls: {len(nrows)}"]
out.write_text("\n".join(text) + "\n")
print("\n".join(text))
if not rows or not nrows:
    print("no results to compare"); sys.exit(1)
sys.exit(1 if bad or nbad else 0)
