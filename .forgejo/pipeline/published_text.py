#!/usr/bin/python3 -I
"""published_text: fail a pull request that ADDS internal-only text to a file the mirror publishes (devsys issue 667).

The mirror pushes the whole product repository, so every file outside `.forgejo/` is public. Reads a unified diff, or a mailbox patch of every commit of a pull request (issue 2479), on stdin and a pattern file
(one case-insensitive regular expression per line, `#` comments) given as the first argument. Only added lines and new file names are checked;
the files under `.forgejo/` are skipped (the pipeline files carry runner labels on purpose and are reviewed paths). Prints file and pattern, never the line.
Exit 0 clean, 1 hits, 2 no usable pattern list (fails closed)."""
import re, sys

SKIP = (".forgejo/",)
# A private lab name (issue 1547). Built in, NOT in internal-text.txt: the mirror's watch reads that list over the whole public tree and the
# products' own private-names checks and their fixtures name the domain on purpose. The exact addresses the mirror's ADDR_OK lets through are
# removed first; the left boundary makes an agent address with a prefix before the allowed one a hit, as it is at publish.
_DOM = "ho" + "me" + r"\." + "ar" + "pa"  # written in parts so this file does not carry the name
HOME_ARPA = re.compile(r"\b" + _DOM + r"\b", re.I)
ALLOWED = re.compile(r"(?<![\w.@-])(?:[a-z0-9][a-z0-9-]*-agent@noreply\." + _DOM + r"|pipeline@" + _DOM + r")(?![\w.@-])", re.I)


FROM = re.compile(r"^From [0-9a-f]{40} ")   # start of a commit in a mailbox patch: its message lines are not added file lines


def load(path):
    try:
        lines = [l.strip() for l in open(path, encoding="utf-8")]
    except OSError:
        return []
    return [re.compile(l, re.I) for l in lines if l and not l.startswith("#")]


def scan(diff, rxs):
    hits, path = set(), None
    for line in diff.splitlines():
        if line.startswith("diff --git ") or FROM.match(line):
            path = None
        elif line.startswith("+++ "):
            path = line[6:] if line.startswith("+++ b/") else None
            if path and not path.startswith(SKIP):
                hits |= {(path, rx.pattern) for rx in rxs if rx.search(path)}
                if HOME_ARPA.search(path):
                    hits.add((path, HOME_ARPA.pattern))
        elif line.startswith("+") and path and not path.startswith(SKIP):
            hits |= {(path, rx.pattern) for rx in rxs if rx.search(line[1:])}
            if HOME_ARPA.search(ALLOWED.sub("", line[1:])):
                hits.add((path, HOME_ARPA.pattern))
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
