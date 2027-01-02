#!/usr/bin/env python3
"""Standing candidate gate on a product's default branch (issue 364, point 4). Stdlib only, no model.

  nightly_gate.py run <api> <repo> <branch>   dispatch candidate-gate.yml with ref=<branch>, wait for its run, file "Nightly candidate gate red" when it ends red
  nightly_gate.py armwatch <api> <repo>       candidates tagged since ARM_ADVISORY_SINCE with no `candidate-gate / arm` status after 48 h -> one "Lab anomaly" issue for all of them
  nightly_gate.py arm <api> <repo>            judge the last scheduled ARM run (the product's ARM workflow, on the arm64 runner): red or missing -> issue "Nightly ARM run red"; green -> close it (issue 1198)
Needs TOKEN (the repository's BOT_TOKEN secret). Exit 0: gate green or issue filed/already open; 1: the gate could not be started or followed.
Not a gate itself: it posts no status on a pull request head. One open issue per product (title below), label `agent: go`.
"""
import json
import os
import re
import sys
import time
import urllib.request

WORKFLOW = "candidate-gate.yml"
TITLE = "Nightly candidate gate red"
DONE = ("success", "failure", "cancelled", "skipped")


ARM_WORKFLOW = "nightly-arm.yml"
ARM_WORKFLOW_OF = {"dsd-measure": "arm64.yml", "sacdfs": "arm64.yml"}   # a product whose ARM workflow has another name (dsd-measure has no nightly-arm.yml, only arm64.yml; devsys issue 1293)


def arm_workflow_for(name):
    return ARM_WORKFLOW_OF.get(name, ARM_WORKFLOW)


def arm_workflow():
    """The workflow the watch judges: the watch job's ARM_WORKFLOW (set from ARM_WORKFLOW_OF when the file is installed), else the default."""
    return os.environ.get("ARM_WORKFLOW") or ARM_WORKFLOW
ARM_TITLE = "Nightly ARM run red"
ARM_SUSPENDED_PRODUCTS = ("dsd-upsample-rs", "dsd2pcm-rs", "sacdfs")   # devsys issue 1405 (owner, 14 Dec 2026): ARM suspended, no product keeps the watch; to lift, set ARM_PRODUCTS = ARM_SUSPENDED_PRODUCTS
ARM_PRODUCTS = ()   # dsd-measure left out (issue 1293): it has no ARM watch yet; sacdfs is in since issue 1322 (arm64.yml; skipped ARM legs count as not judged, issue 1300)
ARM_WATCH_START = {"dsd-upsample-rs": (6, 47), "dsd2pcm-rs": (7, 17), "sacdfs": (7, 47)}   # UTC, after the ARM runs (02:17 to 03:37); 30 minutes apart, more than the 25-minute job timeout, so at most one watch holds a pipeline-small seat; each waits up to ARM_WAIT (15 min) for a run still going
ARM_AGE = 20 * 3600            # a run older than this is not last night's: the ARM run did not happen


NIGHTLY_HOUR = {"sacdfs": 0, "pysacd": 2, "dsd2pcm-rs": 4, "dsd-upsample-rs": 5, "dsd-measure": 6, "dsd-toolbox-app": 8, "flac-rs": 9}   # dsd-toolbox-app: onboarding 19 Dec 2026 (devsys#1962); flac-rs: onboarding 20 Dec 2026; undo: remove the entry (falls back to 03:07)


def nightly_cron(name):
    """Staggered start (UTC) so the lab hosts are not all busy at once; unknown products 03:07. Pure."""
    return "7 %d * * *" % NIGHTLY_HOUR.get(name, 3)


def arm_watch_cron(name):
    """Cron of a product's ARM watch (own start time, 30 minutes apart from the others). Pure."""
    h, m = ARM_WATCH_START.get(name, (8, 17))
    return "%d %d * * *" % (m, h)


def event_of(r):
    """What started a run. Forgejo leaves `event` empty in its run lists and fills `trigger_event`; a run that names neither gives "". Pure."""
    return r.get("trigger_event") or r.get("event") or ""


def pick_run(runs, before, workflow=WORKFLOW, branch=None):
    """The first gate run made by our dispatch: lowest id above `before` (highest run id read before the dispatch) among workflow_dispatch runs of the gate; a run that names no event at all is not ours. Pure.
    Matched by id, not by time, so clock offset and missing time fields do not matter (as forge try does).
    With `branch`, a run whose own branch field (prettyref or head_branch) is present and differs is skipped, so a hand dispatch on another ref is not followed."""
    best = None
    for r in runs or []:
        rid = r.get("id")
        if not isinstance(rid, int) or rid <= before or event_of(r) != "workflow_dispatch":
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


VERDICT_JOB = "verdict"   # the nightly judges the gate's verdict job, not the whole run; ARM is advisory only where that product's candidate-gate.yml leaves the arm jobs out of the verdict (owner decision 19 Dec 2026)


def verdict_outcome(jobs):
    """'pass', 'fail' or None (verdict job not finished or not in the list) from a job list (list or {jobs|workflow_jobs: [...]}). Pure."""
    if isinstance(jobs, dict):
        jobs = jobs.get("jobs") or jobs.get("workflow_jobs") or []
    for j in jobs or []:
        if isinstance(j, dict) and str(j.get("name", "")).strip().split("/")[-1].strip() == VERDICT_JOB:
            return outcome(j)
    return None


def gate_result(run, jobs, final=True):
    """Result of a nightly gate run: the verdict job when it can be read. With no readable job list (None) there is no result while the gate is followed (final=False: retry); at the end (final=True,
    the default) the run's own outcome stands in, as the products' selftest expects (devsys issue 2098). An empty list is an answer (the run's own outcome). The run outcome
    outcome includes an advisory arm64 leg. Without a verdict job in a readable list the run's outcome counts only when no job is an ARM leg. Pure."""
    v = verdict_outcome(jobs)
    if v:
        return v
    if isinstance(jobs, dict):
        jobs = jobs.get("jobs") or jobs.get("workflow_jobs") or []
    names = [str(j.get("name", "")).strip() for j in jobs or [] if isinstance(j, dict)]
    if (jobs is None and not final) or any(n.split("/")[-1].strip() == VERDICT_JOB for n in names) or any(re.search(r"(?<![a-z])arm(?![a-z])", n.lower()) for n in names):
        return None
    return outcome(run)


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


ARM_TESTS_JOB = "tests (arm64)"   # the job whose success makes an ARM run green; a run with only the notice job (LAB_ARM64 not 1) judges nothing


def arm_legs_ran(jobs):
    """True when the ARM tests job of a run succeeded (job list as for failed_jobs). Pure."""
    if isinstance(jobs, dict):
        jobs = jobs.get("jobs") or jobs.get("workflow_jobs") or []
    return any(isinstance(j, dict) and str(j.get("name", "")).strip() == ARM_TESTS_JOB and (j.get("conclusion") or j.get("status")) == "success"
               for j in jobs or [])


def arm_verdict(runs, now, max_age=ARM_AGE, workflow=None, branch=None):
    """Judge the newest scheduled run of the ARM workflow (event schedule; with `branch`, a run whose own branch field is present and differs is skipped:
    proof, tag and hand runs of the same workflow are not the night's run). -> ('green'|'red'|'missing'|'running', run or None). Pure.
    `now` and the run's `created`/`started` (epoch seconds, or ISO text) are compared; a run without a readable time is taken as current."""
    workflow = workflow or arm_workflow()
    mine = [r for r in runs or [] if isinstance(r, dict) and isinstance(r.get("id"), int)
            and event_of(r) == "schedule"
            and (str(r.get("workflow_id", "")).split("@")[0].endswith(workflow) or str(r.get("path", "")).split("@")[0].endswith(workflow))
            and not (branch and (r.get("prettyref") or r.get("head_branch")) and str(r.get("prettyref") or r.get("head_branch")).split("/")[-1] != branch.split("/")[-1])]
    if not mine:
        return "missing", None
    run = max(mine, key=lambda r: r["id"])
    t = _epoch(run.get("created") or run.get("started") or run.get("created_at"))
    if t is not None and now - t > max_age:
        return "missing", run
    o = outcome(run)
    return ("green" if o == "pass" else "red" if o == "fail" else "running"), run


def _epoch(v):
    if isinstance(v, (int, float)):
        return float(v)
    if isinstance(v, str) and v:
        import datetime
        try:
            return datetime.datetime.fromisoformat(v.replace("Z", "+00:00")).timestamp()
        except ValueError:
            return None
    return None


def arm_body(repo, verdict, run, jobs):
    if verdict == "missing":
        head = (f"The nightly ARM run of {repo} did not run last night (no run of `{arm_workflow()}` in the last 20 hours).\n\n"
                f"Last run seen: {(run or {}).get('html_url', (run or {}).get('id', 'none'))}\n")
        task = "Task: find out why it did not start (schedule, the ARM runner's label and slot, workflow file), fix it or say what the pipeline needs. "
    elif verdict == "unfinished":
        head = (f"The nightly ARM run of {repo} had still not finished when the watch stopped waiting.\n\nRun: {(run or {}).get('html_url', (run or {}).get('id'))}\n")
        task = "Task: find out why the run is still queued or running (the ARM runner, its label and slot), fix it or say what the pipeline needs. "
    else:
        failed = "".join(f"- {j}\n" for j in jobs) or "- (jobs not readable; open the run)\n"
        head = f"The nightly ARM run of {repo} ended red.\n\nRun: {run.get('html_url', run.get('id'))}\n\nFailed jobs:\n{failed}"
        task = "Task: read the failed jobs, classify each as product fault or lab fault with the evidence, fix a product fault, and say on this issue what a lab fault needs. "
    return (head + "Found by the nightly ARM watch, not by a person. ARM releases may lag the others, but they must come.\n\n" + task
            + "It is closed when a later ARM run is green.\n\n\U0001F916 AI agent (Claude Code) · nightly ARM watch")


def failed_jobs(jobs):
    """Names of the jobs that did not succeed, from a job list (list or {jobs|workflow_jobs: [...]}). Pure."""
    if isinstance(jobs, dict):
        jobs = jobs.get("jobs") or jobs.get("workflow_jobs") or []
    return [str(j.get("name", j.get("id"))) for j in jobs or [] if isinstance(j, dict)
            and (j.get("conclusion") or j.get("status")) in ("failure", "cancelled", "timed_out")]


def open_issues(api, repo, token, state="open"):
    out, page = [], 1
    while True:
        part = call(api, token, "GET", f"/repos/{repo}/issues?state={state}&type=issues&limit=50&page={page}") or []
        out += part
        if len(part) < 50 or page >= 40:
            return out
        page += 1


def add_label(api, repo, token, number):
    for pg in range(1, 10):
        lab = call(api, token, "GET", f"/repos/{repo}/labels?limit=50&page={pg}") or []
        ids = [x["id"] for x in lab if x.get("name") == "agent: go"]
        if ids:
            call(api, token, "POST", f"/repos/{repo}/issues/{number}/labels", {"labels": ids}); return
        if len(lab) < 50:
            return


def arm_runs(api, repo, token, now, max_pages=40, branch=None):
    """Read the run list page by page (newest first) until a run of ARM_WORKFLOW is found, a run older than ARM_AGE
    is seen, or the pages end. -> list of runs, or None when the first page cannot be read."""
    out = []
    for page in range(1, max_pages + 1):
        d = soft(api, token, "GET", f"/repos/{repo}/actions/runs?limit=50&page={page}")
        if not isinstance(d, dict):
            return out if page > 1 else None
        part = d.get("workflow_runs") or []
        out += part
        if arm_verdict(part, now, branch=branch)[1] is not None:
            break
        times = [_epoch(r.get("created") or r.get("started") or r.get("created_at")) for r in part if isinstance(r, dict)]
        if any(t is not None and now - t > ARM_AGE for t in times) or len(part) < 50:
            break
    return out


def run_arm(api, repo, token, wait=int(os.environ.get("ARM_WAIT", "900")), poll=120, now=time.time):
    """Judge last night's scheduled ARM run (green only when its tests job succeeded; skipped legs are not judged): red or missing -> one open issue ARM_TITLE (not filed twice); green -> close it. Returns 0, or 1 when the run list cannot be read."""
    deadline = time.time() + wait
    info = soft(api, token, "GET", f"/repos/{repo}")
    branch = info.get("default_branch") if isinstance(info, dict) else None
    while True:
        runs = arm_runs(api, repo, token, now(), branch=branch)
        if runs is None:
            verdict, run = "unread", None
        else:
            verdict, run = arm_verdict(runs, now(), branch=branch)
        if verdict != "running" and verdict != "unread" or time.time() >= deadline:
            break
        time.sleep(poll)
    print("nightly arm", verdict, (run or {}).get("html_url", (run or {}).get("id")))
    if verdict == "unread":
        return 1
    if verdict == "green":
        jobs = soft(api, token, "GET", f"/repos/{repo}/actions/runs/{run['id']}/jobs")
        if not arm_legs_ran(jobs):
            print("nightly arm not judged: the ARM tests job did not succeed (legs skipped or jobs unreadable); issues left as they are")
            return 0
    if verdict == "running":
        verdict = "missing" if run is None else "unfinished"   # still going after the wait: judy is stuck, which is a fault to look at
    try:
        mine = [i for i in open_issues(api, repo, token) if i.get("title", "").strip() == ARM_TITLE]
        if verdict == "green":
            for i in mine:
                call(api, token, "POST", f"/repos/{repo}/issues/{i['number']}/comments", {"body": "A later nightly ARM run is green; closing.\n\n\U0001F916 AI agent (Claude Code) · nightly ARM watch"})
                call(api, token, "PATCH", f"/repos/{repo}/issues/{i['number']}", {"state": "closed"})
                print("issue closed", i["number"])
            return 0
        if mine:
            print("issue already open"); return 0
        jobs = []
        if run is not None and verdict == "red":
            jobs = failed_jobs(soft(api, token, "GET", f"/repos/{repo}/actions/runs/{run['id']}/jobs"))
        made = call(api, token, "POST", f"/repos/{repo}/issues", {"title": ARM_TITLE, "body": arm_body(repo, verdict, run, jobs)})
        add_label(api, repo, token, made["number"])
        print("issue filed", made["number"])
    except Exception as e:  # noqa: BLE001
        print("issue could not be filed or closed:", type(e).__name__, e); return 1
    return 0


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


KNOWN_AGE = 36 * 3600   # a red verdict on this very commit counts for 36 h: the next night skips, the one after runs again (its issue waits for a green nightly, so a lab fix must show soon)
GREEN_AGE = 156 * 3600   # a green one counts for 6.5 days: a branch nobody changes is gated once a week, not every second night (devsys issue 3304)


def full_gate(r, sha):
    """False for a hand-started gate run whose answer is not the whole gate of commit `sha`: a probe (`only`), a dry run, or a run that tested another `ref` than its own.
    Inputs that cannot be read are no full gate; a run without inputs (a tag push) is one. Pure."""
    try:
        d = json.loads(r.get("event_payload") or "{}")
        inp = d.get("inputs") or {}
        ref = str(inp.get("ref") or "")
        for pre in ("refs/heads/", "refs/tags/"):
            ref = ref[len(pre):] if ref.startswith(pre) else ref
        return not inp.get("only") and str(inp.get("dry") or "false").lower() == "false" and ref in ("", sha, r.get("prettyref"))
    except (ValueError, AttributeError, TypeError):
        return False


def known_verdict(runs, sha, now, max_age=KNOWN_AGE, workflow=WORKFLOW, green_age=GREEN_AGE):
    """The newest finished run of the candidate gate on commit `sha` (any trigger: nightly, release candidate tag, by hand), not older than `green_age` when it
    is green, `max_age` when it is not.
    A run that was not the full gate of this commit (full_gate) is passed over. -> 'pass', 'fail' or None (no such run, still going, cancelled or skipped). Pure. Same commit, same checks: a second run of it only repeats the answer."""
    best = None
    for r in runs or []:
        if not isinstance(r, dict) or not isinstance(r.get("id"), int) or (r.get("commit_sha") or r.get("head_sha")) != sha:
            continue
        if not (str(r.get("workflow_id", "")).split("@")[0].endswith(workflow) or str(r.get("path", "")).split("@")[0].endswith(workflow)):
            continue
        if not full_gate(r, sha):
            continue
        if best is None or r["id"] > best["id"]:
            best = r
    if best is None:
        return None
    t = _epoch(best.get("created") or best.get("started") or best.get("created_at"))
    if t is None or now - t > max(max_age, green_age):  # an unreadable time is not known: the age bound is what makes a stale answer run again
        return None
    if (best.get("conclusion") or best.get("status")) in ("cancelled", "canceled", "skipped"):
        return None  # the gate never answered for this commit
    verdict = outcome(best)
    return verdict if now - t <= (green_age if verdict == "pass" else max_age) else None


def skip_dispatch(verdict, red_issue_open):
    """Nothing new to learn from another run: the commit already has a green gate, or it has a red one whose issue is still open. Pure."""
    return verdict == "pass" or (verdict == "fail" and red_issue_open)


def already_known(api, repo, branch, token, now=time.time):
    """True when the tip of `branch` already has a finished candidate-gate run that makes tonight's run a repeat (see skip_dispatch). Any read error: False, run the gate."""
    try:
        sha = ((soft(api, token, "GET", f"/repos/{repo}/branches/{branch}") or {}).get("commit") or {}).get("id")
        if not sha:
            return False
        d = soft(api, token, "GET", f"/repos/{repo}/actions/runs?head_sha={sha}&limit=50&page=1")
        if not isinstance(d, dict):
            return False
        verdict = known_verdict(d.get("workflow_runs"), sha, now())
        red_open = verdict == "fail" and any(i.get("title", "").strip() == TITLE for i in open_issues(api, repo, token))
        if skip_dispatch(verdict, red_open):
            print(f"nightly gate skipped: {branch} is still at {sha[:12]}, which already has a {'green' if verdict == 'pass' else 'red (issue open)'} candidate gate")
            return True
    except Exception as e:  # noqa: BLE001
        print("known-commit check failed, running the gate:", type(e).__name__, e)
    return False


def run_gate(api, repo, branch, token, wait=int(os.environ.get("GATE_WAIT", "28800")), poll=60):
    if already_known(api, repo, branch, token):
        return 0
    started, run = False, None
    try:
        before = before_id(soft(api, token, "GET", f"/repos/{repo}/actions/runs?event=workflow_dispatch&limit=50&page=1"))
        if before is None:
            raise RuntimeError("run list unreadable before dispatch; not dispatching")
        call(api, token, "POST", f"/repos/{repo}/actions/workflows/{WORKFLOW}/dispatches", {"ref": branch, "inputs": {"ref": branch}})
        started = True
    except Exception as e:  # noqa: BLE001
        print("dispatch failed:", type(e).__name__, e)
    deadline = time.time() + wait
    while started and time.time() < deadline:
        time.sleep(poll)
        d = soft(api, token, "GET", f"/repos/{repo}/actions/runs?event=workflow_dispatch&limit=50&page=1")
        if not isinstance(d, dict):
            continue
        runs = d.get("workflow_runs") or []
        if run is None:
            run = pick_run(runs, before, branch=branch)
        if run is not None:
            run = next((r for r in runs if r.get("id") == run["id"]), run)
            res = gate_result(run, soft(api, token, "GET", f"/repos/{repo}/actions/runs/{run['id']}/jobs"), final=False)
            if res:
                break
    res = gate_result(run, soft(api, token, "GET", f"/repos/{repo}/actions/runs/{run['id']}/jobs")) if run else None
    kind = decide(res, started)
    print("nightly gate", res, (run or {}).get("html_url", (run or {}).get("id")), kind)
    if kind != "none":
        try:
            file_issue(api, repo, token, branch, run, kind)
        except Exception as e:  # noqa: BLE001
            print("issue could not be filed:", type(e).__name__, e); return 1
    return 1 if kind == "unfollowed" else 0


ARM_ADVISORY_SINCE = "2026-12-19T00:00:00+00:00"   # merge date of the change that made ARM advisory: older candidates were gated without `candidate-gate / arm`
ARM_STATUS = "candidate-gate / arm"
ARM_ADVISORY_PRODUCTS = ("dsd-upsample-rs",)   # devsys issue 2076: only these candidate-gate.yml files post `candidate-gate / arm`; the arm-watch job is installed for them alone (dsd2pcm-work!246 review)
ARM_RESULT_AFTER = 48 * 3600
ARM_STATUS_REPOS = ("aclater/dsd-upsample-rs",)   # products whose candidate gate posts `candidate-gate / arm` (dsd2pcm-work does not yet: add it when it does); the watch judges no other (devsys issue 2068)
ARM_ANOMALY = "Lab anomaly: no ARM result for %s after 48 h"      # titles until 27 Dec 2026, one issue per candidate: still read, so none of those candidates is named again
ARM_LIST = "Lab anomaly: release candidates without an ARM result (standing list)"      # one issue per product (devsys issue 3356)


def arm_overdue(tags, statuses_of, now, since=ARM_ADVISORY_SINCE, after=ARM_RESULT_AFTER):
    """Release candidates (name has -rc) created on or after `since`, older than `after` seconds, with no ARM status. `statuses_of(sha)` -> status list. -> [(name, sha)]. Pure."""
    t0 = _epoch(since)
    out = []
    for t in tags or []:
        c = t.get("commit") or {}
        made = _epoch(c.get("created"))
        if "-rc" not in t.get("name", "") or made is None or made < t0 or now - made < after:
            continue
        if not any(s.get("context") == ARM_STATUS for s in statuses_of(c.get("sha")) or []):
            out.append((t["name"], c.get("sha")))
    return out


def all_tags(api, repo, token):
    out, page = [], 1
    while True:
        part = call(api, token, "GET", f"/repos/{repo}/tags?limit=50&page={page}") or []
        out += part
        if len(part) < 50 or page >= 40:
            return out
        page += 1


def gate_posts_arm(text):
    """True when the product's candidate-gate.yml names the ARM status: a gate that never posts it cannot be judged for it. Pure."""
    return ARM_STATUS in (text or "")


def read_gate_file(api, repo, token):
    req = urllib.request.Request(api.rstrip("/") + f"/repos/{repo}/raw/.forgejo/workflows/candidate-gate.yml", headers={"Authorization": "token " + token})
    with urllib.request.urlopen(req, timeout=30) as f:
        return f.read().decode("utf-8", "replace")


def run_armwatch(api, repo, token, now=time.time):
    if repo not in ARM_STATUS_REPOS:
        print("arm watch skipped: the candidate gate of", repo, "has no arm job"); return 0
    try:
        if not gate_posts_arm(read_gate_file(api, repo, token)):
            print("arm watch: candidate-gate.yml does not post", ARM_STATUS, "- nothing to judge"); return 0
        tags = all_tags(api, repo, token)
        over = arm_overdue(tags, lambda sha: call(api, token, "GET", f"/repos/{repo}/commits/{sha}/statuses?limit=50&page=1"), now())
        if not over:
            return 0
        issues = open_issues(api, repo, token, "all")      # closed ones count: a candidate is named once, not every night
        titles = {i.get("title", "").strip() for i in issues}
        have = max((i for i in issues if i.get("title", "").strip() == ARM_LIST), key=lambda i: i["number"], default=None)
        old = (have or {}).get("body") or ""
        new = [f"- {name} ({sha})" for name, sha in over if ARM_ANOMALY % name not in titles and f"- {name} (" not in old]
        if not new:
            return 0
        if have:
            call(api, token, "PATCH", f"/repos/{repo}/issues/{have['number']}", {"state": "open", "body": old.rstrip() + "\n" + "\n".join(new)})
            call(api, token, "POST", f"/repos/{repo}/issues/{have['number']}/comments", {"body": "New in the list:\n" + "\n".join(new)})
            number = have["number"]
        else:
            body = (f"These candidates have no `{ARM_STATUS}` status 48 h after the tag. ARM is advisory but must get done (owner decision 19 Dec 2026). "
                    "Check the lab-arm64 runner and the arm64 job of the candidate-gate run. One issue for all candidates: a new one is added here.\n\n" + "\n".join(new))
            number = call(api, token, "POST", f"/repos/{repo}/issues", {"title": ARM_LIST, "body": body})["number"]
        add_label(api, repo, token, number)
        print("issue", number)
    except Exception as e:  # noqa: BLE001
        print("arm watch failed:", type(e).__name__, e); return 1
    return 0


def main(argv):
    if len(argv) == 4 and argv[0] == "run":
        tok = os.environ.get("TOKEN")
        if not tok:
            print("TOKEN missing"); return 1
        return run_gate(argv[1], argv[2], argv[3], tok)
    if len(argv) == 3 and argv[0] == "armwatch":
        tok = os.environ.get("TOKEN")
        if not tok:
            print("TOKEN missing"); return 1
        return run_armwatch(argv[1], argv[2], tok)
    if len(argv) == 3 and argv[0] == "arm":
        tok = os.environ.get("TOKEN")
        if not tok:
            print("TOKEN missing"); return 1
        return run_arm(argv[1], argv[2], tok)
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
