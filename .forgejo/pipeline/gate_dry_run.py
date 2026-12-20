#!/usr/bin/env python3
"""Check `gate-dry-run` (devsys#2103): a pull request that touches the candidate gate must have a green dry gate run on its own head.

Usage: gate_dry_run.py <changed-files.txt> <runs.json> <head-sha>
  changed-files.txt: one path per line (the pull request's files); runs.json: the answer of GET /repos/R/actions/runs?head_sha=<sha>.
Exit 0: no gate file touched, or a successful workflow_dispatch run of candidate-gate.yml exists for exactly <head-sha>. Exit 1: missing or not green.
The dry run is started with `forge dispatch REPO candidate-gate.yml BRANCH --input dry=true`; the run's head sha is the branch head."""
import fnmatch
import json
import sys

GATE_PATHS = (".forgejo/workflows/candidate-gate.yml", ".forgejo/pipeline/*", ".forgejo/gate/*")


def touches_gate(paths):
    return sorted(p for p in paths if any(fnmatch.fnmatchcase(p, g) for g in GATE_PATHS))


def judge(paths, runs, sha):
    hit = touches_gate(paths)
    if not hit:
        return True, "no gate file touched"
    for r in runs:
        wf = str(r.get("path") or r.get("workflow_id") or "")
        if (wf.split("@")[0].endswith("candidate-gate.yml") and r.get("head_sha") == sha
                and (r.get("event") or r.get("trigger_event")) == "workflow_dispatch"
                and (r.get("conclusion") or r.get("status")) == "success"):
            return True, "dry gate run %s is green on %s" % (r.get("index_in_repo", r.get("id")), sha[:12])
    return False, ("gate files touched (%s) and no green dry gate run on head %s: run `forge dispatch REPO candidate-gate.yml BRANCH --input dry=true` "
                   "and push no further commit before it ends" % (", ".join(hit[:5]), sha[:12]))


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
