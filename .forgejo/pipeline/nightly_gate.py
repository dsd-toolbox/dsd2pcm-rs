#!/usr/bin/env python3
"""Standing candidate gate on a product's default branch (issue 364, point 4). Stdlib only, no model.

  nightly_gate.py run <api> <repo> <branch>   dispatch candidate-gate.yml with ref=<branch>, wait for its run, file "Nightly candidate gate red" when it ends red
Needs TOKEN (the repository's BOT_TOKEN secret). Exit 0: gate green or issue filed/already open; 1: the gate could not be started or followed.
Not a gate itself: it posts no status on a pull request head. One open issue per product (title below), label `agent: go`.
"""
import json
import os
import sys
import time
import urllib.request

WORKFLOW = "candidate-gate.yml"
TITLE = "Nightly candidate gate red"
DONE = ("success", "failure", "cancelled", "skipped")


NIGHTLY_HOUR = {"sacdfs": 0, "pysacd": 2, "dsd2pcm-rs": 4, "dsd-upsample-rs": 5, "dsd-measure": 6, "beets-pysacd": 7}


def nightly_cron(name):
    """Staggered start (UTC) so the lab hosts are not all busy at once; unknown products 03:07. Pure."""
    return "7 %d * * *" % NIGHTLY_HOUR.get(name, 3)


def pick_run(runs, before, workflow=WORKFLOW, branch=None):
    """The first gate run made by our dispatch: lowest id above `before` (highest run id read before the dispatch) among workflow_dispatch runs of the gate. Pure.
    Matched by id, not by time, so clock offset and missing time fields do not matter (as forge try does).
    With `branch`, a run whose own branch field (prettyref or head_branch) is present and differs is skipped, so a hand dispatch on another ref is not followed."""
    best = None
    for r in runs or []:
        rid = r.get("id")
        if not isinstance(rid, int) or rid <= before or r.get("event", "workflow_dispatch") != "workflow_dispatch":
            continue
        if not (str(r.get("workflow_id", "")).split("@")[0].endswith(workflow) or str(r.get("path", "")).split("@")[0].endswith(workflow)):
            continue
        rb = r.get("prettyref") or r.get("head_branch")
        if branch and rb and str(rb).split("/")[-1] != branch.split("/")[-1]:
            continue
        if best is None or rid < best["id"]:
            best = r
    return best


def before_id(d):
    """Highest run id in a run list read before the dispatch; 0 for a valid empty list; None when no valid list was read. Pure."""
    if not isinstance(d, dict) or not isinstance(d.get("workflow_runs"), list):
        return None
    return max([r["id"] for r in d["workflow_runs"] if isinstance(r, dict) and isinstance(r.get("id"), int)] or [0])


def decide(res, started):
    """What to do with the end state. -> 'none' (green), 'red' (gate ended red), 'unfollowed' (not started, not found or not finished). Pure."""
    if not started or res is None:
        return "unfollowed"
    return "none" if res == "pass" else "red"


def outcome(run):
    """'pass', 'fail' or None while the run is not finished. Pure."""
    if not run:
        return None
    st = run.get("conclusion") or run.get("status")
    if st == "success":
        return "pass"
    if st in DONE:
        return "fail"
    return None


def issue_body(repo, branch, run, kind="red"):
    if kind == "unfollowed":
        head = (f"The scheduled full candidate gate on `{branch}` of {repo} could not be started or followed to its end "
                f"(dispatch refused, run not found, or not finished in time).\n\nLast run seen: {(run or {}).get('html_url', (run or {}).get('id', 'none'))}\n")
        task = "Task: find out why the gate did not start or finish (workflow, token, runner), fix it or say what the pipeline needs. "
    else:
        head = f"The scheduled full candidate gate on `{branch}` of {repo} ended red.\n\nRun: {run.get('html_url', run.get('id'))}\n"
        task = "Task: read the failed jobs, classify each as product fault or lab fault with the evidence, fix a product fault, and say on this issue what a lab fault needs. "
    return (head + "Started by the schedule, not by a person.\n\n" + task + "Close it when the next nightly is green.\n\n"
            "\U0001F916 AI agent (Claude Code) · nightly gate")


def call(api, token, method, path, body=None):
    req = urllib.request.Request(api.rstrip("/") + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                 headers={"Authorization": "token " + token, "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=30) as f:
        raw = f.read()
        return json.loads(raw) if raw else None


def soft(api, token, method, path):
    """Poll call: an error is logged and gives None, never raises."""
    try:
        return call(api, token, method, path)
    except Exception as e:  # noqa: BLE001 - a transient error must not end a night's follow
        print("poll failed, will retry:", type(e).__name__, e)
        return None


def file_issue(api, repo, token, branch, run, kind):
    """One open issue per product: file it unless one with TITLE is open (all pages read)."""
    titles, page = set(), 1
    while True:
        part = call(api, token, "GET", f"/repos/{repo}/issues?state=open&type=issues&limit=50&page={page}") or []
        titles |= {i.get("title", "").strip() for i in part}
        if len(part) < 50 or page >= 40:
            break
        page += 1
    if TITLE in titles:
        print("issue already open"); return
    made = call(api, token, "POST", f"/repos/{repo}/issues", {"title": TITLE, "body": issue_body(repo, branch, run, kind)})
    ids = []
    for pg in range(1, 10):
        lab = call(api, token, "GET", f"/repos/{repo}/labels?limit=50&page={pg}") or []
        ids += [x["id"] for x in lab if x.get("name") == "agent: go"]
        if ids or len(lab) < 50:
            break
    if ids:
        call(api, token, "POST", f"/repos/{repo}/issues/{made['number']}/labels", {"labels": ids})
    print("issue filed", made["number"])


def run_gate(api, repo, branch, token, wait=int(os.environ.get("GATE_WAIT", "28800")), poll=60):
    started, run = False, None
    try:
        before = before_id(soft(api, token, "GET", f"/repos/{repo}/actions/runs?limit=50"))
        if before is None:
            raise RuntimeError("run list unreadable before dispatch; not dispatching")
        call(api, token, "POST", f"/repos/{repo}/actions/workflows/{WORKFLOW}/dispatches", {"ref": branch, "inputs": {"ref": branch}})
        started = True
    except Exception as e:  # noqa: BLE001
        print("dispatch failed:", type(e).__name__, e)
    deadline = time.time() + wait
    while started and time.time() < deadline:
        time.sleep(poll)
        d = soft(api, token, "GET", f"/repos/{repo}/actions/runs?event=workflow_dispatch&limit=50")
        if not isinstance(d, dict):
            continue
        runs = d.get("workflow_runs") or []
        if run is None:
            run = pick_run(runs, before, branch=branch)
        if run is not None:
            run = next((r for r in runs if r.get("id") == run["id"]), run)
            if outcome(run):
                break
    res = outcome(run)
    kind = decide(res, started)
    print("nightly gate", res, (run or {}).get("html_url", (run or {}).get("id")), kind)
    if kind != "none":
        try:
            file_issue(api, repo, token, branch, run, kind)
        except Exception as e:  # noqa: BLE001
            print("issue could not be filed:", type(e).__name__, e); return 1
    return 1 if kind == "unfollowed" else 0


def main(argv):
    if len(argv) == 4 and argv[0] == "run":
        tok = os.environ.get("TOKEN")
        if not tok:
            print("TOKEN missing"); return 1
        return run_gate(argv[1], argv[2], argv[3], tok)
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
