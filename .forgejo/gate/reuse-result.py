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
import hashlib, json, os, sys, urllib.error, urllib.request

MAX_RUNS = 60  # newest successful pull-request runs looked at
MAX_PAGES = 5  # of 50 runs (the server's page size), push runs included
LIST_TIMEOUT = 90  # seconds: the server's list of runs is slow under load (25 to 60 s seen), whatever its length; the step in candidate-gate.yml allows 240 s in all
STEP = "The CLI is a 32-bit x86 program"  # the last step of test-i686 in ci.yml; it runs only when the pull request has code changes


def get(api, token, path):
    req = urllib.request.Request(api + path, headers={"Authorization": "token " + token})
    with urllib.request.urlopen(req, timeout=LIST_TIMEOUT if "/actions/runs?" in path else 30) as r:
        return json.load(r)


def why(call, e):
    """Name the call and the error (with the HTTP status), so a refused token and a slow server are told apart in the log."""
    return f"unreadable: {call}: {type(e).__name__}" + (f" {e.code}" if isinstance(e, urllib.error.HTTPError) else "")


def tree_id(fetch, repo, sha):
    """The git tree id of a commit, computed from its root listing. This server never names it: `commit.tree.sha` and the `sha` of /git/trees/ID both
    repeat the COMMIT id (checked live, 23 Dec 2026), so a merge or tag commit would never match its pull request head. Raises on a partial listing."""
    d = fetch(f"/repos/{repo}/git/trees/{sha}?per_page=1000")
    entries = d["tree"]
    if d.get("truncated") or not entries:
        raise ValueError("partial tree listing")
    # git's object format: "<mode> <name>\0<20 bytes>" per entry, sorted by name with a directory sorted as "name/"
    rows = sorted((e["path"].encode() + (b"/" if e["type"] == "tree" else b""), e["mode"].lstrip("0").encode() + b" " + e["path"].encode() + b"\0" + bytes.fromhex(e["sha"])) for e in entries)
    body = b"".join(r for _, r in rows)
    return hashlib.sha1(b"tree %d\0" % len(body) + body).hexdigest()


def pr_runs(fetch, repo, workflow):
    """The newest successful pull-request runs of the workflow. The event is checked here and not in the query: the server's `event=pull_request` filter leaves out
    every run started by a further push to an open pull request, though it reports the same event for them. `limit` works only together with `page` (both checked live, 23 Dec 2026)."""
    found = {}
    for page in range(1, MAX_PAGES + 1):
        rows = fetch(f"/repos/{repo}/actions/runs?workflow_id={workflow}&status=success&limit=50&page={page}")["workflow_runs"]
        found.update((r["id"], r) for r in rows if r.get("workflow_id") == workflow and r.get("event") == "pull_request")
        if not rows or len(found) >= MAX_RUNS:
            break
    return [found[i] for i in sorted(found, reverse=True)[:MAX_RUNS]]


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
        tree = tree_id(fetch, repo, sha)
        call = "list of runs"
        runs = pr_runs(fetch, repo, workflow)
    except Exception as e:  # unreadable is not a result
        return False, why(call, e)
    seen, failed = {}, ""
    for r in runs:
        c = r["commit_sha"]
        try:
            if c not in seen:
                seen[c] = tree_id(fetch, repo, c)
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
    # tree_id gives git's own ids: this one is `git mktree` of a file `a.b`, a directory `a` and a file `a0`, listed out of order
    listing = lambda x: [{"path": "f", "mode": "100644", "type": "blob", "sha": x.encode().hex().ljust(40, "0")}]
    odd = [{"path": "a", "mode": "040000", "type": "tree", "sha": "1" * 40}, {"path": "a0", "mode": "100755", "type": "blob", "sha": "3" * 40}, {"path": "a.b", "mode": "100644", "type": "blob", "sha": "2" * 40}]
    assert tree_id(lambda p: {"tree": odd}, "r", "c") == "d957ea8d0b139baed01a741d86403d121cf01b98"
    for bad in ({"tree": odd, "truncated": True}, {"tree": []}):
        assert decide(lambda p: bad, "r", "tag", "test-i686") == (False, "unreadable: commit: ValueError")

    def mk(tree_of, runs, jobs):
        def f(p):
            if "/git/trees/" in p:  # as on the server: `sha` repeats the commit id, only the entries tell the tree
                c = p.rsplit("/", 1)[1].split("?")[0]
                return {"sha": c, "truncated": False, "tree": listing(tree_of[c])}
            if "/actions/runs?" in p:
                assert "event=" not in p  # the server's event filter loses runs
                n = int(p.rsplit("page=", 1)[1])
                return {"workflow_runs": runs[50 * (n - 1):50 * n]}
            if p.endswith("/jobs"):
                return [{k: v for k, v in j.items() if k != "steps"} for j in jobs[p.split('/')[-2]]]
            if "/actions/jobs/" in p:
                return next(j for js in jobs.values() for j in js if j["id"] == int(p.rsplit('/', 1)[1]))
            raise KeyError(p)
        return f
    run = lambda i, c, w="ci.yml": {"id": i, "index_in_repo": i, "commit_sha": c, "workflow_id": w, "event": "pull_request"}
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
    assert decide(mk(t, [run(2, "pr"), run(1, "pr")], {"2": doc, "1": ok("success")}), "r", "tag", "test-i686") == (True, "run=1 commit=pr tree=" + tree_id(mk(t, [], {}), "r", "pr")[:12])
    # push runs do not use up the list: the run on the second page is found; beyond MAX_RUNS pull-request runs it is not
    others = lambda n, ev: [dict(run(i, "old"), event=ev) for i in range(n + 1, 1, -1)]
    assert decide(mk(t, others(70, "push") + [run(1, "pr")], {"1": ok("success")}), "r", "tag", "test-i686")[0]
    assert not decide(mk(t, others(MAX_RUNS, "pull_request") + [run(1, "pr")], {"1": ok("success")}), "r", "tag", "test-i686")[0]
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
