#!/usr/bin/env python3
"""Lint GitHub Actions workflows for one point of the Actions budget.

Usage: lint_actions_budget.py <workflow.yml> ...   (exit 0 = ok, 1 = rule broken, 2 = unreadable)

Rule (docs/pipeline-products.md, "GitHub Actions budget"): a job that runs on a macOS runner and is started by a
push of a branch must have `concurrency` with `cancel-in-progress: true` on the workflow or on the job, so a newer
push replaces the run still going. A workflow that does not trigger on push is not judged. A push whose only filter
is `tags` is the release-tag path (macOS is meant to run there) and is not judged: cancel-in-progress on a release
would drop the publish. A job whose `if` excludes `push` is not judged. Other runners are not judged: Windows,
coverage, CodeQL, fuzz, sharded Miri and ARM stay off the push path by the written rule, and this check is the
part a pull request can decide.
`on` is read both as the string key and as the boolean key YAML 1.1 gives it.
"""
import re
import sys

import yaml

MACOS = re.compile(r"macos|darwin", re.I)
EXCLUDES_PUSH = re.compile(r"event_name\s*!=\s*['\"]push['\"]")
NAMES_PUSH = re.compile(r"['\"]push['\"]")


def on_block(doc):
    if not isinstance(doc, dict):
        return None
    if "on" in doc:
        return doc["on"]
    if True in doc:
        return doc[True]
    return None


def pushes_branches(on):
    """A push of a branch starts this workflow. A push filtered to tags only does not."""
    if isinstance(on, str):
        return on == "push"
    if isinstance(on, list):
        return "push" in on
    if not isinstance(on, dict) or "push" not in on:
        return False
    spec = on["push"]
    if not isinstance(spec, dict):
        return True
    if spec.get("branches") or spec.get("branches-ignore"):
        return True
    if spec.get("tags") or spec.get("tags-ignore"):
        return False
    return True


def cancels(node):
    c = node.get("concurrency") if isinstance(node, dict) else None
    return isinstance(c, dict) and c.get("cancel-in-progress") is True


def macos_job(job):
    blob = " ".join(str(job.get(k) or "") for k in ("runs-on", "strategy"))
    return bool(MACOS.search(blob))


def not_on_push(job):
    """True when the job's `if` keeps it off a push event."""
    cond = job.get("if")
    if not isinstance(cond, str) or "github.event_name" not in cond:
        return False
    if EXCLUDES_PUSH.search(cond):
        return True
    return not NAMES_PUSH.search(cond)


def lint(path):
    try:
        doc = yaml.safe_load(open(path))
    except (OSError, yaml.YAMLError) as e:
        return None, ["%s: unreadable: %s" % (path, e)]
    if not isinstance(doc, dict) or not pushes_branches(on_block(doc)):
        return True, []
    if cancels(doc):
        return True, []
    errs = []
    for jid, job in (doc.get("jobs") or {}).items():
        if not isinstance(job, dict) or not macos_job(job) or not_on_push(job) or cancels(job):
            continue
        errs.append("%s: job %s is a push-triggered macOS job without concurrency cancel-in-progress (GitHub Actions budget)" % (path, jid))
    return True, errs


def main(argv):
    bad = unreadable = 0
    for p in argv:
        ok, errs = lint(p)
        if ok is None:
            unreadable = 1
        for e in errs:
            print("FAIL " + e)
            bad = 1
    return 2 if unreadable else bad


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
