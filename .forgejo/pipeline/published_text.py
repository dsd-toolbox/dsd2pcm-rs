#!/usr/bin/python3 -I
"""published_text: fail a pull request that ADDS internal-only text to a file the mirror publishes (devsys issue 667).

The mirror pushes the whole product repository, so every file outside `.forgejo/` is public. Reads a unified diff, or a mailbox patch of every commit of a pull request (issue 2479), on stdin and a pattern file
(one case-insensitive regular expression per line, `#` comments) given as the first argument. Added lines and new file names are checked from the patch, commit messages from the optional second argument (the pull request's commits as JSON);
the files under `.forgejo/` are not read for the internal-text list (the pipeline files carry runner labels on purpose and are reviewed paths), but they ARE read for what the mirror's outbound check refuses everywhere: the private lab domain, private IP addresses and home directories (issue 2562). Prints file and pattern, never the line.
Exit 0 clean, 1 hits, 2 no usable pattern list (fails closed)."""
import re, sys

SKIP = (".forgejo/",)
# A private lab name (issue 1547). Built in, NOT in internal-text.txt: the mirror's watch reads that list over the whole public tree and the
# products' own private-names checks and their fixtures name the domain on purpose. The exact addresses the mirror's ADDR_OK lets through are
# removed first; the left boundary makes an agent address with a prefix before the allowed one a hit, as it is at publish.
_DOM = "ho" + "me" + r"\." + "ar" + "pa"  # written in parts so this file does not carry the name
HOME_ARPA = re.compile(r"\b" + _DOM + r"\b", re.I)
ALLOWED = re.compile(r"(?<![\w.@-])(?:[a-z0-9][a-z0-9-]*-agent@noreply\." + _DOM + r"|pipeline@" + _DOM + r")(?![\w.@-])", re.I)


# What the mirror's outbound check refuses in every file, `.forgejo/` included (bin/devsys-publish-mirror BASE_ID): private IPv4 ranges and a real account's home directory.
OUTBOUND = re.compile(r"\b192\.168\.\d{1,3}\.\d{1,3}\b|\b10\.\d{1,3}\.\d{1,3}\.\d{1,3}\b|\b172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3}\b"
                      r"|(?<![\w.-])/(?:home|Users)/(?!(?:runner|users?|username|you|your|me|name|example|ubuntu|vscode|node|build|builder|dev|admin|root|git|nobody|john|jane|alice|bob|foo|bar|test|app)(?![\w.-]))[A-Za-z_][\w.-]*", re.I)


def scan_text(text, path, skipped, rxs):
    """Hits of one added line or file name. In a skipped path only the outbound rules apply."""
    hits = set()
    if not skipped:
        hits |= {(path, rx.pattern) for rx in rxs if rx.search(text)}
    if HOME_ARPA.search(ALLOWED.sub("", text)):
        hits.add((path, HOME_ARPA.pattern))
    if OUTBOUND.search(text):
        hits.add((path, OUTBOUND.pattern))
    return hits


FROM = re.compile(r"^From [0-9a-f]{40} ")   # start of a commit in a mailbox patch: its message lines are not added file lines


MESSAGE = "(commit message)"


def load(path):
    try:
        lines = [l.strip() for l in open(path, encoding="utf-8")]
    except OSError:
        return []
    return [re.compile(l, re.I) for l in lines if l and not l.startswith("#")]


def scan_message(text, rxs):
    hits = {(MESSAGE, rx.pattern) for rx in rxs if rx.search(text)}
    if HOME_ARPA.search(ALLOWED.sub("", text)):
        hits.add((MESSAGE, HOME_ARPA.pattern))
    if OUTBOUND.search(text):
        hits.add((MESSAGE, OUTBOUND.pattern))
    return hits


def messages(path):
    """The commit messages from the server's list of the pull request's commits (JSON), as the mirror's check reads them (%B)."""
    import json
    try:
        return [c["commit"]["message"] for c in json.load(open(path, encoding="utf-8"))]
    except (OSError, ValueError, KeyError, TypeError):
        return None


HUNK = re.compile(r"^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@")


def new_path(line):
    """The path of a `+++ ` header line; git quotes a name with special characters: `+++ "b/..."`. None for /dev/null."""
    if line.startswith('+++ "b/'):
        return line[7:].rstrip().removesuffix('"')
    return line[6:] if line.startswith("+++ b/") else None


def scan(diff, rxs):
    """File lines only. A commit's headers, message and diffstat (up to its first file diff) are not file lines; the messages come from messages().
    Inside a hunk the line counts of its `@@` header decide what is content, never the text: an added line `++ x` reads `+++ x` in the patch and is no
    file header. A line that cannot stand in a hunk ends it, so a hunk header written in a commit message cannot swallow the next file."""
    hits, path, msg, old, new = set(), None, False, 0, 0
    for line in diff.split("\n"):      # not splitlines(): it also cuts at form feeds and the like, which are content
        if (old > 0 or new > 0) and line[:1] in ("", " ", "+", "-", "\\"):
            if line.startswith("+"):
                new -= 1
                if path:
                    hits |= scan_text(line[1:], path, path.startswith(SKIP), rxs)
            elif line.startswith("-"):
                old -= 1
            elif not line.startswith("\\"):
                old, new = old - 1, new - 1
            continue
        old = new = 0
        if FROM.match(line):
            path, msg = None, True
        elif line.startswith("diff --git "):
            path, msg = None, False
        elif msg:
            continue
        elif line.startswith("+++ "):
            path = new_path(line)
            if path:
                hits |= scan_text(path, path, path.startswith(SKIP), rxs)
        elif m := HUNK.match(line):
            old, new = (1 if n is None else int(n) for n in m.groups())
        elif line.startswith("+") and path:      # more added lines than the header counts: git writes no such patch; read them all the same
            hits |= scan_text(line[1:], path, path.startswith(SKIP), rxs)
    return sorted(hits)


def main(argv):
    rxs = load(argv[1]) if len(argv) > 1 else []
    if not rxs:
        print("published-text: no pattern list: failing closed"); return 2
    hits = set(scan(sys.stdin.buffer.read().decode("utf-8", "replace"), rxs))
    if len(argv) > 2:
        msgs = messages(argv[2])
        if msgs is None:
            print("published-text: commit list unreadable: failing closed"); return 2
        for m in msgs:
            hits |= scan_message(m, rxs)
    hits = sorted(hits)
    for p, rx in hits:
        print("published-text: %s adds internal-only text (pattern %s)" % (p, rx))
    if hits:
        print("Internal notes belong in the product brief of the setup repository, not in a published file.")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
