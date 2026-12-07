#!/usr/bin/python3 -I
"""published_text: fail a pull request that ADDS internal-only text to a file the mirror publishes (devsys issue 667).

The mirror pushes the whole product repository, so every file outside `.forgejo/` is public. Reads a unified diff on stdin and a pattern file
(one case-insensitive regular expression per line, `#` comments) given as the first argument. Only added lines and new file names are checked;
the files under `.forgejo/` are skipped (the pipeline files carry runner labels on purpose and are reviewed paths). Prints file and pattern, never the line.
Exit 0 clean, 1 hits, 2 no usable pattern list (fails closed)."""
import re, sys

SKIP = (".forgejo/",)


def load(path):
    try:
        lines = [l.strip() for l in open(path, encoding="utf-8")]
    except OSError:
        return []
    return [re.compile(l, re.I) for l in lines if l and not l.startswith("#")]


def scan(diff, rxs):
    hits, path = set(), None
    for line in diff.splitlines():
        if line.startswith("diff --git "):
            path = None
        elif line.startswith("+++ "):
            path = line[6:] if line.startswith("+++ b/") else None
            if path and not path.startswith(SKIP):
                hits |= {(path, rx.pattern) for rx in rxs if rx.search(path)}
        elif line.startswith("+") and path and not path.startswith(SKIP):
            hits |= {(path, rx.pattern) for rx in rxs if rx.search(line[1:])}
    return sorted(hits)


def main(argv):
    rxs = load(argv[1]) if len(argv) > 1 else []
    if not rxs:
        print("published-text: no pattern list: failing closed"); return 2
    hits = scan(sys.stdin.read(), rxs)
    for p, rx in hits:
        print("published-text: %s adds internal-only text (pattern %s)" % (p, rx))
    if hits:
        print("Internal notes belong in the product brief of the setup repository, not in a published file.")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
