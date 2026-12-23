#!/usr/bin/env python3
"""Check `gate-dry-run` (devsys#2103): a pull request that touches the candidate gate must have a green dry gate run on its own head.

Usage: gate_dry_run.py <changed-files.txt> <runs.json> <head-sha>
  changed-files.txt: one path per line (the pull request's files); runs.json: the answer of GET /repos/R/actions/runs?head_sha=<sha>.
Exit 0: no gate file touched, or every workflow the touched files need (`GATE_PATHS`) has a successful workflow_dispatch run on exactly <head-sha>.
Exit 1: a run is missing or not green.
candidate-gate.yml has no ARM legs, so its run proves nothing about candidate-gate-arm64.yml: that file needs a green run of itself (devsys#2810).
Start the runs with `forge dispatch REPO candidate-gate.yml BRANCH --input dry=true` and `forge dispatch REPO candidate-gate-arm64.yml BRANCH`;
a run's head sha is the branch head."""
import fnmatch
import json
import sys

GATE = "candidate-gate.yml"
ARM_GATE = "candidate-gate-arm64.yml"
# gate path -> the workflow whose own green run proves a change of it
GATE_PATHS = {
    ".forgejo/workflows/" + GATE: GATE,
    ".forgejo/workflows/" + ARM_GATE: ARM_GATE,
    ".forgejo/pipeline/*": GATE,
    ".forgejo/gate/*": GATE,
}
START = {GATE: "forge dispatch REPO candidate-gate.yml BRANCH --input dry=true", ARM_GATE: "forge dispatch REPO candidate-gate-arm64.yml BRANCH"}


def touches_gate(paths):
    """{workflow: sorted changed gate files that need a green run of it}; {} when no gate file is touched."""
    need = {}
    for p in sorted(set(paths)):
        for glob, wf in GATE_PATHS.items():
            if fnmatch.fnmatchcase(p, glob):
                need.setdefault(wf, []).append(p)
                break
    return need


def green_run(runs, wf, sha):
    """The first successful workflow_dispatch run of exactly the workflow file `wf` on `sha`, else None."""
    for r in runs:
        name = str(r.get("path") or r.get("workflow_id") or "").split("@")[0].rsplit("/", 1)[-1]
        if (name == wf and r.get("head_sha") == sha
                and (r.get("event") or r.get("trigger_event")) == "workflow_dispatch"
                and (r.get("conclusion") or r.get("status")) == "success"):
            return r
    return None


def judge(paths, runs, sha):
    need = touches_gate(paths)
    if not need:
        return True, "no gate file touched"
    good, bad = [], []
    for wf, files in need.items():
        r = green_run(runs, wf, sha)
        if r:
            good.append("run %s of %s is green on %s" % (r.get("index_in_repo", r.get("id")), wf, sha[:12]))
        else:
            bad.append("gate files touched (%s) and no green hand-started run of %s on head %s: run `%s`" % (", ".join(files[:5]), wf, sha[:12], START[wf]))
    if bad:
        return False, "; ".join(bad) + "; push no further commit before it ends"
    return True, "; ".join(good)


def main(argv):
    if len(argv) != 3:
        return 2
    try:
        paths = [l.strip() for l in open(argv[0]) if l.strip()]
        d = json.load(open(argv[1]))
    except (OSError, ValueError) as e:
        print("gate-dry-run: unreadable input: %s" % e)
        return 2
    runs = d.get("workflow_runs", []) if isinstance(d, dict) else d
    ok, why = judge(paths, runs, argv[2])
    print("gate-dry-run: " + why)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
