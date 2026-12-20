#!/usr/bin/env python3
"""Lint product workflows for the fast lane: only short jobs may run on `lab-fast`.

Usage: lint_fast_lane.py <workflow.yml> ...   (exit 0 = ok, 1 = rule broken, 2 = unreadable)

The fast lane (runner/runners.yml, runners `pipeline-fast-*`) has two slots per CI host, 4 CPUs and 6 GB per job, and cancels every job at 10 minutes, so
that the short jobs that gate everything behind them (path filter, lint, deny, docs, the candidate gate's resolve and verdict) never queue behind
the 10 to 40 minute test legs. A long job placed there would hold a slot until the limit cancels it and fail for no reason of its own, so the
workflow is refused before it runs. A job on `lab-fast` must:
  1. set `timeout-minutes` to a number of 10 or less (the runner's limit is the hard stop; the workflow says so too);
  2. not be one of the known-long jobs (KNOWN_LONG: test matrices, sanitizers, Miri, musl, valgrind, quality, fuzz runs, soak, perf, wheels ...), by job id or by name.
Measured medians (19 Dec 2026, Forgejo tasks API, six product repositories): every job that belongs on the lane runs 3 minutes or less; every KNOWN_LONG one 5 minutes or more.
Add a name to KNOWN_LONG when a job of that name takes more than 5 minutes; never remove one to make a workflow pass."""
import re
import sys

import yaml

LANE = "lab-fast"
MAX_MINUTES = 10
KNOWN_LONG = re.compile(
    r"(tests?|tests?-.+|.+-tests?|lint-tests?|lint\+tests?.*|tsan|asan|msan|ubsan|miri.*|musl|valgrind|memcheck|sanitizers?|"
    r"quality.*|fuzz|fuzz-(?!build).+|soak.*|perf.*|stability|hour-run|heap-flat|coverage|oracle|filter-tables|suite|accuracy|dsd256.*|"
    r"repeat.*|example-reports|cache-jobs|fresh-install|c-leak|bytes-at-exit|wheel.*|installer.*|players|bench.*|mutation.*|nightly.*|try|"
    r"tests-i686|check-full)")


def norm(name):
    """A job name without matrix parts: `lint + tests (${{ matrix.python }})` -> `lint+tests`."""
    n = re.sub(r"\(.*\)", "", re.sub(r"\$\{\{.*?\}\}", "", str(name))).strip().lower()
    return re.sub(r"\s+", "", n)


def on_lane(job):
    ro = job.get("runs-on")
    return LANE in (ro if isinstance(ro, list) else [ro])


def lint(path):
    try:
        doc = yaml.safe_load(open(path))
    except (OSError, yaml.YAMLError) as e:
        return None, ["%s: unreadable: %s" % (path, e)]
    errs = []
    for jid, job in ((doc or {}).get("jobs") or {}).items():
        if not isinstance(job, dict) or not on_lane(job):
            continue
        t = job.get("timeout-minutes")
        if not isinstance(t, (int, float)) or isinstance(t, bool) or t > MAX_MINUTES:
            errs.append("%s: job %s runs on %s and must set timeout-minutes to %d or less (has %r)" % (path, jid, LANE, MAX_MINUTES, t))
        for what in (jid, job.get("name")):
            if what is not None and KNOWN_LONG.fullmatch(norm(what)):
                errs.append("%s: job %s runs on %s but %r is a known long job (5 minutes or more): keep it on lab-container* or lab-fuse" % (path, jid, LANE, str(what)))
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
