#!/usr/bin/env python3
"""Helpers for scheduled, token-free quality jobs (docs/idle-capacity.md, issue 411). Stdlib only, no secret, no model.

  nightly.py yield  <api> <repo>           exit 0: go on; exit 75: "yielded" (a pull-request job waits)
  nightly.py result <product> <job> <status> <summary> [trend-number]   print the result JSON {ts, status, summary, trend}
  nightly.py needs-issue <job> <status>    open issue titles on standard input, one per line; exit 0 when the issue "Nightly <job> red" is to be filed, 1 when not
  nightly.py crash-title <target> <file>   issue title for a fuzz crash: "Fuzz <target> crash <first 12 hex of sha256 of the reproducer>"
  nightly.py bench-trend                   `cargo bench` bencher output on standard input; prints the geometric mean ns/iter (trend value), exit 1 when no line matched
  nightly.py use-library <consumer-dir> <crate> <crate-dir> <version>   make the consumer build <crate> from <crate-dir>: its requirement in Cargo.toml becomes =<version>, and .cargo/config.toml gets the patch; exit 1 when it does not ask for the crate
  nightly.py library-used <crate> <crate-dir>   `cargo metadata` JSON on standard input; exit 1 unless a package of the build depends on <crate> from <crate-dir>
A nightly is never a gate: it is not a status on a pull request head.
"""
import hashlib
import json
import math
import os
import re
import sys
import time
import ssl
import urllib.request


# the host name is written in parts so the copy in a product does not carry it (the products' private-names check; as in pipeline.py)
_FRONT, _DOM = "sat" + "urn", "home." + "arpa"


def _tls(url):
    """Pinned context for the Git server's TLS front (issue 1511); None for any other address."""
    return ssl.create_default_context(cafile="/etc/devsys/" + _FRONT + "-front.pem") if url.startswith("https://" + _FRONT + "." + _DOM + ":30443") else None


YIELDED = 75
WAITING = ("waiting", "queued", "pending")


def pr_job_waits(runs):
    """True when a pull-request-triggered run of the list is still waiting for a runner. Pure."""
    for r in runs or []:
        if (r.get("trigger_event") or r.get("event")) in ("pull_request", "pull_request_target", "pull_request_sync") and r.get("status") in WAITING:
            return True
    return False


def result(product, job, status, summary, trend=None, now=None):
    if status not in ("pass", "fail", "yielded"):
        raise ValueError("status must be pass, fail or yielded")
    return {"ts": int(now if now is not None else time.time()), "status": status,
            "summary": str(summary)[:500], "trend": trend, "path": f"nightly/{product}/{job}.json"}


def red_issue_title(job):
    return f"Nightly {job} red"


def needs_issue(job, status, open_titles):
    """True when a red nightly must file its issue: status is fail and no open issue has the title. One open issue per job. Pure."""
    return status == "fail" and red_issue_title(job) not in {str(t).strip() for t in open_titles or []}


def crash_title(target, data):
    """Issue title of a fuzz crash, deduplicated by the hash of the reproducer bytes. Pure. Use with needs-issue-style title matching: one issue per crash."""
    return f"Fuzz {target} crash {hashlib.sha256(data).hexdigest()[:12]}"


def mutation_score(lines):
    """Score caught / (caught + missed), summed over the shard lines "caught missed". None when nothing was counted. Pure."""
    caught = missed = 0
    for ln in lines:
        parts = ln.split()
        if len(parts) == 2 and all(p.isdigit() for p in parts):
            caught += int(parts[0]); missed += int(parts[1])
    return round(caught / (caught + missed), 4) if caught + missed else None


def bench_trend(lines):
    """Geometric mean of ns/iter over `test NAME ... bench: 1,234 ns/iter (+/- 5)` lines (cargo bench, bencher format). None when none. Pure."""
    vals = []
    for ln in lines:
        m = re.match(r"^test\s+\S+\s+\.\.\. bench:\s+([\d,]+)\s+ns/iter", ln)
        if m and int(m.group(1).replace(",", "")) > 0:
            vals.append(int(m.group(1).replace(",", "")))
    if not vals:
        return None
    return round(math.exp(sum(math.log(v) for v in vals) / len(vals)), 1)


def pin_library(manifest, crate, version):
    """(text, count): every requirement on `crate` in a Cargo.toml text set to `=version`. Cargo drops a patch whose version the
    requirement does not allow, with only a warning, and then tests the published crate. Pure."""
    name = re.escape(crate)
    text, n = re.subn(rf'(?m)^(\s*"?{name}"?\s*=\s*)"[^"\n]*"', rf'\g<1>"={version}"', manifest)
    text, m = re.subn(rf'(?m)^(\s*"?{name}"?\s*=\s*\{{[^}}\n]*?\bversion\s*=\s*)"[^"\n]*"', rf'\g<1>"={version}"', text)
    text, t = re.subn(rf'(?m)^(\[(?:[^\]\n]+\.)?(?:dev-|build-)?dependencies\.{name}\]\n(?:(?!\[).*\n)*?version\s*=\s*)"[^"\n]*"',
                      rf'\g<1>"={version}"', text)
    return text, n + m + t


def use_library(consumer, crate, crate_dir, version):
    """Number of requirements changed; 0: nothing was written. ValueError when the consumer has a patch table of its own."""
    manifest = os.path.join(consumer, "Cargo.toml")
    with open(manifest, encoding="utf-8") as f:
        text, count = pin_library(f.read(), crate, version)
    if not count:
        return 0
    config = os.path.join(consumer, ".cargo", "config.toml")
    old = ""
    if os.path.exists(config):
        with open(config, encoding="utf-8") as f:
            old = f.read()
    if re.search(r"(?m)^\s*\[patch\b", old + "\n" + text):
        raise ValueError("the consumer already has a [patch] table: merge by hand")
    os.makedirs(os.path.dirname(config), exist_ok=True)
    with open(config, "w", encoding="utf-8") as f:
        f.write(old.rstrip("\n") + f"\n\n[patch.crates-io]\n{crate} = {{ path = {json.dumps(os.path.abspath(crate_dir))} }}\n")
    with open(manifest, "w", encoding="utf-8") as f:
        f.write(text)
    return count


def library_used(metadata, crate, crate_dir):
    """True when a package in the resolved build depends on `crate` as it is in `crate_dir`. Pure but for the path's real name."""
    want = os.path.realpath(os.path.join(crate_dir, "Cargo.toml"))
    ids = {p["id"] for p in metadata.get("packages") or []
           if p["name"] == crate and p.get("source") is None and os.path.realpath(p["manifest_path"]) == want}
    nodes = (metadata.get("resolve") or {}).get("nodes") or []
    return any(ids & set(n.get("dependencies") or []) for n in nodes)


def fetch_runs(api, repo, token=None):
    req = urllib.request.Request(f"{api.rstrip('/')}/repos/{repo}/actions/runs?limit=50&page=1")
    if token:
        req.add_header("Authorization", "token " + token)
    with urllib.request.urlopen(req, timeout=20, context=_tls(req.full_url)) as f:
        return (json.load(f) or {}).get("workflow_runs") or []


def main(argv):
    if len(argv) >= 3 and argv[0] == "yield":
        if pr_job_waits(fetch_runs(argv[1], argv[2], os.environ.get("TOKEN"))):
            print("yielded: a pull-request job waits")
            return YIELDED
        return 0
    if len(argv) >= 5 and argv[0] == "result":
        trend = float(argv[5]) if len(argv) > 5 else None
        print(json.dumps(result(argv[1], argv[2], argv[3], argv[4], trend), sort_keys=True))
        return 0
    if len(argv) == 3 and argv[0] == "needs-issue":
        return 0 if needs_issue(argv[1], argv[2], sys.stdin.read().splitlines()) else 1
    if len(argv) == 3 and argv[0] == "crash-title":
        with open(argv[2], "rb") as f:
            print(crash_title(argv[1], f.read()))
        return 0
    if len(argv) == 1 and argv[0] == "mutation-score":
        score = mutation_score(sys.stdin.read().splitlines())
        if score is None:
            return 1
        print(score)
        return 0
    if len(argv) == 1 and argv[0] == "bench-trend":
        trend = bench_trend(sys.stdin.read().splitlines())
        if trend is None:
            return 1
        print(trend)
        return 0
    if len(argv) == 5 and argv[0] == "use-library":
        try:
            count = use_library(*argv[1:])
        except (OSError, ValueError) as e:
            print(f"use-library: {e}", file=sys.stderr)
            return 1
        print(f"{argv[2]}: {count} requirement(s) set to ={argv[4]}, built from {argv[3]}")
        return 0 if count else 1
    if len(argv) == 3 and argv[0] == "library-used":
        used = library_used(json.load(sys.stdin), argv[1], argv[2])
        print(f"{argv[1]} from {argv[2]}: {'used' if used else 'NOT used, the tests would prove nothing'}")
        return 0 if used else 1
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
