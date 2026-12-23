#!/usr/bin/env python3
"""Lint GitHub Actions workflows for one point of the Actions budget.

Usage: lint_actions_budget.py [--fetch] <workflow.yml | owner/repo[@branch]> ...   (exit 0 = ok, 1 = rule broken, 2 = unreadable)
With --fetch each argument is a public GitHub repository: its `.github/workflows/*.y*ml` are read by a shallow `git clone` over HTTPS (no token, read only)
and judged, and the messages name `owner/repo:` and the file.

Rule (docs/pipeline-products.md, "GitHub Actions budget"): a job that runs on a macOS runner and is started by a
push of a branch must have `concurrency` with `cancel-in-progress: true` on the workflow or on the job, so a newer
push replaces the run still going. A workflow that does not trigger on push is not judged. A push whose only filter
is `tags` is the release-tag path (macOS is meant to run there) and is not judged: cancel-in-progress on a release
would drop the publish. A job whose `if` excludes `push` is not judged. Other runners are not judged: Windows,
coverage, CodeQL, fuzz, sharded Miri and ARM stay off the push path by the written rule, and this check is the
part a pull request can decide.

Second rule (devsys#2336, docs/ci-waste.md cause `superseded`): a workflow that triggers on `pull_request` must have `concurrency`
on the workflow (or on every job) whose `group` names the pull request (`github.event.pull_request.number`, `github.head_ref` or
`github.ref`) and whose `cancel-in-progress` is `true`, or an expression that names the `pull_request` event (for a workflow that
also runs on push or tags: `${{ github.event_name == 'pull_request' }}`). A workflow that also triggers on tags, or on release,
must use that expression: a literal `true` there could cancel a release run and drop the publish. This only removes superseded
runs; no check is added, removed or loosened.
`on` is read both as the string key and as the boolean key YAML 1.1 gives it.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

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


PR_GROUP = re.compile(r"github\.event\.pull_request\.number|github\.head_ref|github\.ref\b|github\.event\.number")
PR_ONLY = re.compile(r"\$\{\{\s*github\.event_name\s*==\s*['\"]pull_request['\"]\s*\}\}")
RELEASE_TRIGGERS = ("release", "create")


def triggers(on):
    if isinstance(on, str):
        return {on}
    if isinstance(on, list):
        return set(map(str, on))
    return set(map(str, on)) if isinstance(on, dict) else set()


def has_tag_path(on):
    """The workflow can run for a tag or a release: cancelling there may drop a publish."""
    t = triggers(on)
    if t & set(RELEASE_TRIGGERS):
        return True
    if isinstance(on, dict) and isinstance(on.get("push"), dict):
        return bool(on["push"].get("tags"))
    return False


def pr_cancels(node, tag_path):
    """concurrency of `node` is keyed on the pull request and cancels (for the pull-request event only where a tag path exists)."""
    c = node.get("concurrency") if isinstance(node, dict) else None
    if not isinstance(c, dict) or not PR_GROUP.search(str(c.get("group") or "")):
        return False
    v = c.get("cancel-in-progress")
    if isinstance(v, str) and PR_ONLY.fullmatch(v.strip()):
        return True
    return v is True and not tag_path


# Documented exception (owner, 23 Dec 2026): the default branch gets a verdict on every commit, so its runs are never cancelled.
# `cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}` still cancels every other branch, which is what the budget rule is for.
KEEP_MAIN = re.compile(r"\$\{\{\s*github\.ref\s*!=\s*['\"]refs/heads/main['\"]\s*\}\}")


def cancels(node):
    c = node.get("concurrency") if isinstance(node, dict) else None
    if not isinstance(c, dict):
        return False
    v = c.get("cancel-in-progress")
    return v is True or (isinstance(v, str) and bool(KEEP_MAIN.fullmatch(v.strip())))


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
    if not isinstance(doc, dict):
        return True, []
    on = on_block(doc)
    errs = []
    jobs = [(k, v) for k, v in (doc.get("jobs") or {}).items() if isinstance(v, dict)]
    if "pull_request" in triggers(on):
        tag_path = has_tag_path(on)
        if not pr_cancels(doc, tag_path) and not (jobs and all(pr_cancels(j, tag_path) for _, j in jobs)):
            errs.append("%s: pull_request workflow without concurrency (group with the PR number or ref, cancel-in-progress true%s) so a newer push replaces the run (docs/ci-waste.md superseded)" % (path, " as `${{ github.event_name == 'pull_request' }}` because the workflow also runs for tags or releases" if tag_path else ""))
    if not pushes_branches(on) or cancels(doc):
        return True, errs
    for jid, job in (doc.get("jobs") or {}).items():
        if not isinstance(job, dict) or not macos_job(job) or not_on_push(job) or cancels(job):
            continue
        errs.append("%s: job %s is a push-triggered macOS job without concurrency cancel-in-progress (GitHub Actions budget)" % (path, jid))
    return True, errs


def fetch(spec, tmp):
    """Shallow-clone a public repository (no API, no token) and copy its workflow files into tmp; return [(label, path)]."""
    repo, _, ref = spec.partition("@")
    work = tempfile.mkdtemp(prefix="clone-", dir=tmp)
    cmd = ["git", "clone", "-q", "--depth", "1"] + (["--branch", ref] if ref else []) + ["https://github.com/%s.git" % repo, work]
    subprocess.run(cmd, check=True, timeout=120, stdin=subprocess.DEVNULL, env=dict(os.environ, GIT_TERMINAL_PROMPT="0"))
    out = []
    wf = os.path.join(work, ".github", "workflows")
    # a fetched repository is untrusted: never follow a symlink (a file or a directory) to a path on this host
    if os.path.islink(os.path.join(work, ".github")) or os.path.islink(wf):
        wf = ""
    for name in sorted(os.listdir(wf)) if wf and os.path.isdir(wf) else []:
        src = os.path.join(wf, name)
        if name.endswith((".yml", ".yaml")) and os.path.isfile(src) and not os.path.islink(src):
            dest = os.path.join(tmp, repo.replace("/", "_") + "__" + name)
            shutil.copyfile(src, dest)
            out.append(("%s:%s" % (repo, name), dest))
    shutil.rmtree(work)
    return out


def main(argv):
    bad = unreadable = 0
    targets = []
    tmp = None
    if argv and argv[0] == "--fetch":
        tmp = tempfile.mkdtemp(prefix="lint-fetch-")
        for spec in argv[1:]:
            try:
                targets += fetch(spec, tmp)
            except Exception as e:  # network or missing repository
                print("FAIL %s: cannot fetch: %s" % (spec, e))
                unreadable = 1
    else:
        targets = [(p, p) for p in argv]
    for label, p in targets:
        ok, errs = lint(p)
        if ok is None:
            unreadable = 1
        for e in errs:
            print("FAIL " + (e.replace(p, label, 1) if label != p else e))
            bad = 1
    if tmp:
        shutil.rmtree(tmp, ignore_errors=True)
    return 2 if unreadable else bad


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
