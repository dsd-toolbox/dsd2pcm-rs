#!/usr/bin/env python3
"""Can the candidate gate reuse a finished job of the pull-request CI for this exact commit?

  reuse-result.py API REPO SHA JOB [WORKFLOW]      prints `reuse=true run=N` or `reuse=false why=...` (always exit 0; the gate runs the job on false)
  reuse-result.py --self-test

Key: the commit's TREE (not its id): the pull request head and the merge or tag commit carry the same files, so the same Cargo.lock, toolchain pins,
scripts, workflows and image recipe (.forgejo/dsd2pcm-gate.Containerfile). A reuse needs a finished SUCCESS of the named job of WORKFLOW (default ci.yml)
whose step "The CLI is a 32-bit x86 program" (the last step, skipped on a documentation-only pull request) also succeeded, on a pull_request run whose commit has that tree. A missing, failed, cancelled, skipped, older-tree or unreadable result is `false`: the gate then runs the job itself,
so a reuse can only save time, never turn a red or missing result into green. Limits: the image is named by tag (localhost/lab/ci-dsd2pcm:1) and a job cannot read
its own image digest, so a rebuild of the image under the same tag with the same Containerfile is not seen (Lab Ops: label the image with its digest, then add it to the key).
Needs TOKEN in the environment."""
import json, os, sys, urllib.error, urllib.request

MAX_RUNS = 60
LIST_TIMEOUT = 90  # seconds: the server's list of runs is slow under load (25 to 60 s seen), whatever its length; the step in candidate-gate.yml allows 240 s in all
STEP = "The CLI is a 32-bit x86 program"  # the last step of test-i686 in ci.yml; it runs only when the pull request has code changes


def get(api, token, path):
    req = urllib.request.Request(api + path, headers={"Authorization": "token " + token})
    with urllib.request.urlopen(req, timeout=LIST_TIMEOUT if "/actions/runs?" in path else 30) as r:
        return json.load(r)


def why(call, e):
    """Name the call and the error (with the HTTP status), so a refused token and a slow server are told apart in the log."""
    return f"unreadable: {call}: {type(e).__name__}" + (f" {e.code}" if isinstance(e, urllib.error.HTTPError) else "")


def proved(j, step):
    """True only when the job succeeded AND the named step is listed with a success result: a documentation-only run ends the job in success without it (skipped step), and a job without step data proves nothing."""
    if j.get("status") != "success":
        return False
    for s in j.get("steps") or []:
        if s.get("name") == step:
            return (s.get("conclusion") or s.get("status")) == "success"
    return False


def decide(fetch, repo, sha, job, workflow="ci.yml", step=STEP):
    """fetch(path) -> parsed JSON. Returns (reuse, text)."""
    call = "commit"
    try:
        tree = fetch(f"/repos/{repo}/git/commits/{sha}")["commit"]["tree"]["sha"]
        call = "list of runs"
        runs = fetch(f"/repos/{repo}/actions/runs?event=pull_request&status=success&limit={MAX_RUNS}")["workflow_runs"]
    except Exception as e:  # unreadable is not a result
        return False, why(call, e)
    seen, failed = {}, ""
    for r in runs:
        if r.get("workflow_id") != workflow or r.get("event", "pull_request") != "pull_request":
            continue
        c = r["commit_sha"]
        try:
            if c not in seen:
                seen[c] = fetch(f"/repos/{repo}/git/commits/{c}")["commit"]["tree"]["sha"]
            if seen[c] != tree:
                continue
            jobs = fetch(f"/repos/{repo}/actions/runs/{r['id']}/jobs")
        except Exception as e:
            failed = failed or why(f"run {r.get('index_in_repo')}", e)
            continue
        for j in jobs:
            if j.get("name") != job or j.get("status") != "success":
                continue
            try:  # the list of a run has no steps on this server (checked live, 23 Dec 2026): the single job has them
                if "steps" not in j:
                    j = fetch(f"/repos/{repo}/actions/jobs/{j['id']}")
            except Exception as e:
                failed = failed or why(f"job of run {r.get('index_in_repo')}", e)
                continue
            if proved(j, step):
                return True, f"run={r['index_in_repo']} commit={c[:12]} tree={tree[:12]}"
    return False, f"no successful {job} of {workflow} on tree {tree[:12]}" + (f" ({failed})" if failed else "")


def self_test():
    def mk(tree_of, runs, jobs):
        def f(p):
            if "/git/commits/" in p:
                return {"commit": {"tree": {"sha": tree_of[p.rsplit('/', 1)[1]]}}}
            if "/actions/runs?" in p:
                return {"workflow_runs": runs}
            if p.endswith("/jobs"):
                return [{k: v for k, v in j.items() if k != "steps"} for j in jobs[p.split('/')[-2]]]
            if "/actions/jobs/" in p:
                return next(j for js in jobs.values() for j in js if j["id"] == int(p.rsplit('/', 1)[1]))
            raise KeyError(p)
        return f
    run = lambda i, c, w="ci.yml": {"id": i, "index_in_repo": i, "commit_sha": c, "workflow_id": w}
    ok = lambda s, st="success": [{"id": 7, "name": "test-i686", "status": s, "steps": [{"name": "Documentation-only pull request", "conclusion": "success"}, {"name": STEP, "conclusion": st}]}]
    t = {"tag": "T", "pr": "T", "old": "U"}
    assert decide(mk(t, [run(1, "pr")], {"1": ok("success")}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, [run(1, "pr")], {"1": ok("failure")}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, [run(1, "pr")], {"1": ok("skipped")}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, [run(1, "old")], {"1": ok("success")}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, [run(1, "pr", "other.yml")], {"1": ok("success")}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, [], {}), "r", "tag", "test-i686")[0]
    # documentation-only run: job success, the CLI step skipped (or absent): never a reuse
    assert not decide(mk(t, [run(1, "pr")], {"1": ok("success", "skipped")}), "r", "tag", "test-i686")[0]
    doc = [{"id": 8, "name": "test-i686", "status": "success", "steps": [{"name": "Documentation-only pull request", "conclusion": "success"}]}]
    assert not decide(mk(t, [run(1, "pr")], {"1": doc}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, [run(1, "pr")], {"1": [{"id": 7, "name": "test-i686", "status": "success"}]}), "r", "tag", "test-i686")[0]
    # a docs-only run of the same tree does not hide a later code run
    assert decide(mk(t, [run(2, "pr"), run(1, "pr")], {"2": doc, "1": ok("success")}), "r", "tag", "test-i686") == (True, "run=1 commit=pr tree=T")
    assert not decide(mk(t, [dict(run(1, "pr"), event="push")], {"1": ok("success")}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, [run(1, "pr")], {"1": [{"id": 7, "name": "x", "status": "success"}]}), "r", "tag", "test-i686")[0]
    def boom(p): raise OSError("down")
    assert decide(boom, "r", "tag", "test-i686") == (False, "unreadable: commit: OSError")
    good = mk(t, [run(1, "pr")], {"1": ok("success")})
    def broken(part, e):
        def f(p):
            if part in p:
                raise e
            return good(p)
        return f
    refused = urllib.error.HTTPError("u", 403, "Forbidden", None, None)
    assert decide(broken("/actions/runs?", TimeoutError()), "r", "tag", "test-i686") == (False, "unreadable: list of runs: TimeoutError")
    # a refused run or job is not a reuse, and the reason says so
    for part, name in (("/actions/runs/1/jobs", "run 1"), ("/actions/jobs/", "job of run 1")):
        no, text = decide(broken(part, refused), "r", "tag", "test-i686")
        assert not no and text.endswith(f"(unreadable: {name}: HTTPError 403)"), text
    print("OK reuse-result self-test")


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        self_test(); sys.exit(0)
    api, repo, sha, job = sys.argv[1:5]
    wf = sys.argv[5] if len(sys.argv) > 5 else "ci.yml"
    token = os.environ.get("TOKEN", "")
    ok, text = decide(lambda p: get(api, token, p), repo, sha, job, wf) if token else (False, "no TOKEN")
    print(("reuse=true " if ok else "reuse=false why=") + text)
