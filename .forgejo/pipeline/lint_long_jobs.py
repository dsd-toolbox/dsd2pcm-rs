#!/usr/bin/env python3
"""Lint product workflows: a job known to run over 25 minutes must not use a label that the perf host serves (devsys#2687).

Usage: lint_long_jobs.py <workflow.yml> ...   (exit 0 = ok, 1 = rule broken, 2 = unreadable)

A perf job drains its host: the other runners of the host take no new job until their longest running job ends, and the perf job
itself waits for that (30 minute start deadline, devsys#2672). A job that runs over 25 minutes on the perf host's general labels
therefore keeps the perf job waiting and, after the drain, keeps the host's seats away from everything else. The long jobs
ask for `lab-long` (the long lane on the two other x86 hosts) or `lab-fuse-long` (the FUSE runner that is not on the perf host).
The long lane has a low CPU weight (runner/long-lane), so a job that runs for a fixed TIME (TIMED_JOBS: soak, fuzz, hour-run) must not use it
either: with less CPU it does less work and nobody sees it. Those ask for `lab-soak`, or `lab-fuse-long` when they need FUSE.
Exception, declared in the job itself: `env: {COUNTS_WORK: "<what is counted, and what turns red when the job gets less>"}` (20 characters or more).
It is for a job whose NAME says fuzz or soak but which counts work or CPU time and fails when it does not get it. It opens the long lane
only, never the perf host's labels, and a Reviewer reads the sentence against the script.
Second rule: a workflow that proves or builds a release never turns the shared build cache on (`ci-cache enable`): every CI job can write to that cache.
It covers workflow files whose name has gate, release, tag, publish, wheels, installer or deep-campaign as a word (COLD_FILES).
Scope: the labels the perf host serves and the long jobs ask for in general: lab-container, lab-container-rust,
lab-container-python and lab-fuse. lab-gate, lab-bigmem, lab-soak and the perf labels are not touched by this rule.
A job whose own `timeout-minutes` is a number of 25 or less cannot run longer, so the perf-host rule does not apply to it (devsys#2853);
an expression or no limit gives no such proof, and the rule for fixed-time jobs on `lab-long` stays.
LONG_JOBS lists job ids and names (normalised as in lint_fast_lane.py) with a measured duration over 25 minutes
(candidate gates 20 to 23 Dec 2026). Add a name when a job of that name takes more than 25 minutes; never remove one to make a workflow pass."""
import os
import re
import sys

import yaml

PERF_HOST_LABELS = {"lab-container", "lab-container-rust", "lab-container-python", "lab-fuse"}
MAX_MINUTES = 25
TIMED_JOBS = re.compile(r"(soak.*|fuzz|fuzz-(?!build|smoke).+|hour-run)")
LONG_JOBS = re.compile(
    r"(soak.*|fuzz|fuzz-(?!build|smoke).+|heap-flat|memcheck.*|hour-run|stability|"
    r"miri-?containers.*|miri-?lib.*)")


COLD_FILES = re.compile(r"(?:^|[-_.])(gate|release|tag|publish|wheels|installer|deep-campaign)(?=[-_.])")
CACHE_ON = re.compile(r"ci-cache(\.sh)?[\"']?\s+[\"']?enable\b")


def norm(name):
    """A job name without matrix parts: `soak (${{ matrix.x }})` -> `soak`."""
    n = re.sub(r"\(.*\)", "", re.sub(r"\$\{\{.*?\}\}", "", str(name))).strip().lower()
    return re.sub(r"\s+", "", n)


def labels_of(job):
    ro = job.get("runs-on")
    if isinstance(ro, dict):  # the mapping form: runs-on: {group: ..., labels: [...]}
        ro = ro.get("labels")
    return [str(x) for x in (ro if isinstance(ro, list) else [ro]) if x is not None]


def capped(job):
    """The job's own limit proves that it ends within MAX_MINUTES."""
    t = job.get("timeout-minutes")
    return isinstance(t, (int, float)) and not isinstance(t, bool) and 0 < t <= MAX_MINUTES


def lint(path):
    try:
        doc = yaml.safe_load(open(path))
    except (OSError, yaml.YAMLError) as e:
        return None, ["%s: unreadable: %s" % (path, e)]
    errs = []
    cold = COLD_FILES.search(os.path.basename(path))
    for jid, job in ((doc or {}).get("jobs") or {}).items():
        if not isinstance(job, dict):
            continue
        if cold and any(CACHE_ON.search(str(s.get("run") or "")) for s in job.get("steps") or [] if isinstance(s, dict)):
            errs.append("%s: job %s turns the shared build cache on (ci-cache enable); a gate or release workflow builds without it" % (path, jid))
        labels = set(labels_of(job))
        for what in (jid, job.get("name")):
            if what is None or not LONG_JOBS.fullmatch(norm(what)):
                continue
            timed = TIMED_JOBS.fullmatch(norm(what))
            counts = isinstance(job.get("env"), dict) and len(str(job["env"].get("COUNTS_WORK") or "").strip()) >= 20
            used = sorted(labels & ((set() if capped(job) else PERF_HOST_LABELS) | ({"lab-long"} if timed and not counts else set())))
            if used:
                use = "lab-fuse-long" if "lab-fuse" in used else "lab-soak (lab-fuse-long if it needs FUSE)" if timed else "lab-long"
                why = "runs for a fixed time and must not use the low-weight long lane" if used == ["lab-long"] else (
                    "runs over 25 minutes and must not use a label the perf host serves")
                errs.append("%s: job %s (%r) %s: %s; use %s" % (path, jid, str(what), why, ", ".join(used), use))
                break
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
