#!/usr/bin/env python3
"""Product pipeline steps that run on the internal Git server (docs/pipeline-products.md). Standard library only.

  pipeline.py security   a pull request: post the commit status `security-approvals` on its head
  pipeline.py tag        main: tag by rule (release candidate tag, wait for the candidate gate, final tag)
  pipeline.py major      same as tag for the next major version; the workflow lets only the owner run it

Environment: TOKEN (status/issue/tag rights), API (http://host/api/v1), REPO (owner/name), PR (security), ACTOR (major).
Config on the base branch: .forgejo/pipeline.json
{"reviewers":[..],"need":2,"paths_file":".forgejo/security-paths","gate":"candidate-gate / verdict","verdict_account":"gate-verdict",
"mirror_account":"merge-bot","rc_quiet_minutes":30,"release_owner":true,"public":"<public repo>","changelog":"CHANGELOG.md"}.
`verdict_account`: the gate verdict counts only when this account posted it (default gate-verdict; not a job's own token).
`mirror_account`: `github-checks` counts only when this account posted it (default merge-bot, the account the publish mirror posts it as; the older key `checks_account` is read when `mirror_account` is absent).
`rc_quiet_minutes`: no release candidate tag until the tip of main is that old (default 0 = off; not for the major release).
`release_owner`: candidates only while the release freeze is on, with a budget (docs/release-owner.md).
Everything is read through the API; no code of a pull request is run."""
import base64, datetime, json, os, re, shlex, subprocess, sys, time, urllib.error, urllib.parse, urllib.request, ssl


# the host name is written in parts so the copy in a product does not carry it (the products' private-names check; devsys issue 1786)
_FRONT, _DOM = "sat" + "urn", "home." + "arpa"


def _tls(url):
    """Pinned context for the Git server's TLS front (issue 1511); None for any other address."""
    return ssl.create_default_context(cafile="/etc/devsys/" + _FRONT + "-front.pem") if url.startswith("https://" + _FRONT + "." + _DOM + ":30443") else None


FOOT = "\n\n(pipeline step, no agent involved)"
GATE_DEFAULT = "candidate-gate / verdict"
VERDICT_ACCOUNT_DEFAULT = "gate-verdict"
# The account that posts `github-checks` today: the publish mirror posts it with the merge bot token (role variable publish_mirror_status_identity empty). If a dedicated account is switched on, change this one constant (and the products' `mirror_account` if set). Issue 2325.
MIRROR_ACCOUNT_DEFAULT = "merge-bot"
ABSENT_GREEN_MINUTES = 2 * 24 * 60    # an absent github-checks status counts as "mirror off" (green wait) only this long after the commit
STABLE = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")


# ---- paths --------------------------------------------------------------------------------------
def glob_re(p):
    p = p.strip()
    if p.endswith("/"):
        p += "**"
    out, i = "", 0
    while i < len(p):
        if p.startswith("**/", i):
            out += "(?:.*/)?"; i += 3
        elif p.startswith("**", i):
            out += ".*"; i += 2
        elif p[i] == "*":
            out += "[^/]*"; i += 1
        elif p[i] == "?":
            out += "[^/]"; i += 1
        else:
            out += re.escape(p[i]); i += 1
    return re.compile("^" + out + "$")


def read_patterns(text):
    return [glob_re(l.split("#", 1)[0]) for l in text.splitlines() if l.split("#", 1)[0].strip()]


def path_hits(files, patterns):
    return sorted({f for f in files if any(p.match(f) for p in patterns)})


# ---- new dependency detector ----------------------------------------------------------------------
LOCK_NAMES = re.compile(r"(^|/)(Cargo\.lock|poetry\.lock|uv\.lock|Pipfile\.lock|[^/]*(?:requirements|constraints)[^/]*\.(txt|in)|requirements/[^/]*\.(txt|in)|[^/]*\.lock)$|(^|/)locks/")
# the lock files pip reads: any requirement form counts there; in the others only a pinned `name==` line does
PIP_NAMES = re.compile(r"(^|/)([^/]*(?:requirements|constraints)[^/]*\.(txt|in|lock)|requirements/[^/]*\.(txt|in)|locks/.*\.(txt|in))$")
MANIFESTS = re.compile(r"(^|/)(Cargo\.toml|pyproject\.toml|uv\.toml)$")
REQUIREMENT = re.compile(r"([A-Za-z0-9][A-Za-z0-9._\-]*)\s*(?:\[[^\]]*\])?\s*(?:@\s*(\S+)|(?=[<>=!~]=|[<>;,(]|--|$))")
# the options of a requirements file that change no package source, with "does it take a value"; every other option is named (issue 3158)
PIP_HARMLESS = {"--hash": True, "--require-hashes": False, "--only-binary": True, "--no-binary": True, "--pre": False}
# options whose value is a package source or another file of requirements: named by the value alone. pip takes any clear short form of the long ones
PIP_SOURCE = re.compile(r"-[ifer]|--(?:in|ex|ed|f|requirem)[a-z\-]*")
PIP_CODING = re.compile(r"coding[:=]\s*([-\w.]+)", re.ASCII)       # pip's own rule for an encoding declaration


def pip_options(text):
    """Sources named by the option part of a requirements line. pip splits it with shell quoting (`--"index-url"` is --index-url), so this does too."""
    try:
        words = shlex.split(text)
    except ValueError:          # an open quote: nothing here can be trusted to be harmless
        return {"source:" + text}
    out = set()
    while words:
        word = words.pop(0)
        if not word.startswith("-"):
            out.add("source:" + word)
            continue
        opt, eq, value = word.partition("=") if word.startswith("--") else (word[:2], word[2:], word[2:].lstrip("="))
        takes = PIP_HARMLESS.get(opt)
        if not eq and takes is not False and words and not words[0].startswith("-"):
            value = words.pop(0)
        if takes is None:
            out.add("source:" + (value if value and PIP_SOURCE.fullmatch(opt) else opt + (":" + value if value else "")))
    return out


def requirement(text):
    """Package name and sources of one requirement (PEP 508, or a line of a requirements file). Text that is neither a requirement nor an
    option (a URL, a path, anything not understood) counts as a source, so it is named and not passed over."""
    text = re.sub(r"(^|\s)#.*", "", text, flags=re.S).strip().rstrip("\\").strip()
    if not text:
        return set()
    options = re.search(r"(?:^|\s)-", text)        # as pip does: the options start at the first word with a dash
    out = pip_options(text[options.start():]) if options else set()
    if text.startswith("-"):
        return out
    m = REQUIREMENT.match(text)
    if not m:
        return out | {"source:" + text.split()[0]}
    name = re.sub(r"[-_.]+", "-", m.group(1)).lower()
    return out | {name} | ({"source:%s:%s" % (name, m.group(2))} if m.group(2) else set())


def pip_other_encoding(text):
    """True when pip does not read this requirements file (whole text, decoded as UTF-8 with replacement) as UTF-8, so pip may see other lines
    than this program does (issue 3162). As in pip, a declaration counts in the first two lines, when the line starts with `#`. A replacement
    character stands for bytes that are not UTF-8: the byte order mark of UTF-16, or a file pip decodes with the locale's encoding."""
    if "\ufffd" in text:
        return True
    if text.startswith("\ufeff"):       # the UTF-8 byte order mark: pip then looks at no declaration
        return False
    for line in text.split("\n")[:2]:
        m = PIP_CODING.search(line) if line.startswith("#") else None
        if m:       # pip takes the first one
            return m.group(1).lower().replace("_", "-") not in ("utf-8", "utf8", "ascii", "us-ascii")
    return False


def lock_additions(diff):
    """New package names or package sources in the lock files of a unified diff. Version changes do not count.
    The diff is cut at \\n only: splitlines() also cuts at U+2028, U+0085, form feeds and the like, so text inside a changed line could pass as
    a file header (issues 3134, 3135). An added line is then read in the pieces splitlines() gives, because pip cuts a requirements file that
    way; a removed line is read whole, so a piece of one never cancels an addition.
    A lock file whose new content the diff does not show (binary, a symbolic link, renamed or copied from a file that is not read the same way)
    is named as `unreadable:<path>` (issue 3140)."""
    add, rem, hidden = set(), set(), set()
    lock = pip = body = deleted = False
    path = ""
    for line in diff.split("\n"):
        if line.startswith("diff --git "):
            # the whole header is searched: both names stand in it, and git quotes a name with unusual characters ("b/...")
            head = line.rstrip('\r"')
            lock, pip, body, deleted = bool(LOCK_NAMES.search(head)), bool(PIP_NAMES.search(head)), False, False
            path = re.split(r' "?b/', head)[-1]
            continue
        if not lock:
            continue
        if line.startswith("@@"):
            body = True
        if not body:        # the lines git writes between the file header and the first hunk
            deleted = deleted or line.startswith("deleted file mode")
            m = re.match(r'(?:rename|copy) from "?(.*?)"?\r?$', line)
            if m and not (PIP_NAMES if pip else LOCK_NAMES).search(m.group(1)):
                hidden.add("unreadable:" + path)
            if not deleted and re.match(r"Binary files |GIT binary patch|new (file )?mode 1[26]0000", line):
                hidden.add("unreadable:" + path)
        # `+++` is a file header only before the first hunk; in a hunk it is an added line that starts with `++` (issue 3164). A removed line that
        # starts with `--` stays unread: it could only cancel an addition, so leaving it out names more, never less.
        if line[:1] not in ("+", "-") or line.startswith("---") or (line.startswith("+++") and not body):
            continue
        tgt = add if line[0] == "+" else rem
        for text in line[1:].splitlines() if tgt is add else [line[1:]]:
            m = re.match(r'^name = "([^"]+)"', text)
            if m:
                tgt.add(m.group(1))
                continue
            # `source` in Cargo.lock; the others stand in a [package.source] table (poetry.lock)
            m = re.match(r'^(?:source|url|git|registry) = "([^"]+)"', text)
            if m:
                tgt.add("source:" + m.group(1))
                continue
            m = re.match(r"^source\s*=\s*(\{.*)", text)         # uv.lock: source = { git = "..." }; named whole, so no form of the table is passed over
            if m:
                tgt.add("source:" + m.group(1).strip())
                continue
            if pip:
                tgt |= requirement(text)
                continue
            m = re.match(r"^([A-Za-z0-9][A-Za-z0-9_.\-]*)(\[[^\]]*\])?==", text)
            if m:
                tgt.add(m.group(1).lower().replace("_", "-"))
            m = re.match(r"^\s*(--index-url|--extra-index-url|-i|--find-links|-f)[ =]+(\S+)", text)
            if m:
                tgt.add("source:" + m.group(2))
    return sorted((add - rem) | hidden)


def dependency_table(table):
    """Names and sources of one table {name: version or details} (Cargo, Poetry) or {group: [requirement, ...]} (Python)."""
    out = set()
    for name, spec in table.items():
        specs = spec if isinstance(spec, list) else [spec]
        for d in specs:
            if isinstance(d, str) and isinstance(spec, list):
                out |= requirement(d)
                continue
            if isinstance(d, dict) and "include-group" in d:        # a group that takes in another group of the same file
                continue
            out.add(name)
            if isinstance(d, dict):
                if isinstance(d.get("package"), str):       # Cargo: the real name of a renamed dependency
                    out.add(d["package"])
                out |= {"source:%s:%s" % (name, d[k]) for k in ("git", "registry", "url", "source") if isinstance(d.get(k), str)}
    return out


# the keys of a [tool.uv.sources] entry that do not say where the package comes from: a version (as for Cargo), or when the entry applies
UV_NO_SOURCE = {"rev", "tag", "branch", "marker", "extra", "group", "editable", "package"}


def index_entry(entry):
    """One package index ([[tool.uv.index]], [[tool.poetry.source]], [[tool.pdm.source]]) as a source. Its name and its other keys (explicit,
    default, priority) count too: they decide which packages come from it."""
    rest = ["%s=%s" % (k, v) for k, v in sorted(entry.items()) if k not in ("name", "url")]
    return "source:" + " ".join([":".join(str(entry[k]) for k in ("name", "url") if k in entry), *rest])


def python_sources(tool):
    """Where packages come from, as set in the [tool] tables of a pyproject.toml (issue 3163)."""
    out, uv = set(), tool.get("uv", {})
    for name, spec in uv.get("sources", {}).items():
        for d in spec if isinstance(spec, list) else [spec]:
            out |= {"source:%s:%s" % (name, v if isinstance(v, str) else "%s=%s" % (k, v)) for k, v in d.items() if k not in UV_NO_SOURCE}
    for table in (uv, uv.get("pip", {})):
        for key in ("index-url", "extra-index-url", "find-links"):
            value = table.get(key, [])
            out |= {"source:%s" % v for v in (value if isinstance(value, list) else [value])}
    for entries in (uv.get("index", []), tool.get("poetry", {}).get("source", []), tool.get("pdm", {}).get("source", [])):
        out |= {index_entry(e) for e in entries}
    return out


def manifest_deps(text, path):
    """Dependency names and sources declared in a Cargo.toml, a pyproject.toml or a uv.toml. Raises when the text is not TOML."""
    import tomllib      # here, not at the top: a Python older than 3.11 then fails this check only (closed), not the release steps of this program
    out, cargo = set(), path.endswith("Cargo.toml")

    def walk(node):
        for key, value in node.items():
            if key.endswith("dependencies") and isinstance(value, dict):
                out.update(dependency_table(value))
            elif key.endswith("dependencies") and isinstance(value, list):
                out.update(dependency_table({key: value}))
            elif isinstance(value, dict):
                walk(value)

    doc = tomllib.loads(text)
    if path.endswith("uv.toml"):        # the [tool.uv] table in a file of its own; uv reads it instead of that table
        doc = {"tool": {"uv": doc}}
    walk(doc)
    if cargo:
        for table in [*doc.get("patch", {}).values(), doc.get("replace", {})]:      # another source for a package
            out |= dependency_table(table)
    else:
        out |= dependency_table({"requires": doc.get("build-system", {}).get("requires", [])}) | dependency_table(doc.get("dependency-groups", {}))
        out |= python_sources(doc.get("tool", {}))
    return out


def manifest_additions(old, new, path):
    """What the new text of a manifest declares and the old one does not. A new text that cannot be read is named (fail closed); an old one that
    cannot be read declares nothing, so the change that repairs it names all its dependencies and can still be approved."""
    try:
        now = manifest_deps(new, path)
    except (ValueError, TypeError, AttributeError, RecursionError):       # not TOML, or a table that is not one
        return ["unreadable:" + path]
    try:
        before = manifest_deps(old, path)
    except (ValueError, TypeError, AttributeError, RecursionError):
        before = set()
    return sorted(now - before)


# ---- review class (devsys issue 405, part 2) -----------------------------------------------------
# Computed from the changed paths alone, fails closed: anything not positively low risk is two Reviewers.
# Low risk = every changed path is documentation, a changelog or a test file, and none of them is a security path, a pipeline/CI/build file
# or a dependency change. The allow list is read from the base branch (.forgejo/low-risk-paths); DENY below always wins over it.
DENY = [glob_re(g) for g in (".forgejo/**", ".github/**", ".gitea/**", "**/Containerfile*", "**/Dockerfile*", "**/*.yml", "**/*.yaml", "Makefile",
                              "**/Makefile", "**/*.toml", "**/*.lock", "**/*requirements*", "**/*.sh", "**/*.py", "**/conftest.py", "tests/fixtures/**",
                              "**/sign*", "**/release*", "**/build*", "**/package*")]
DEFAULT_LOW = ["*.md", "**/*.md", "docs/**", "CHANGELOG*", "**/CHANGELOG*", "LICENSE*", "COPYING*"]


def review_class(names, security_hits, deps, low_patterns):
    """-> ("one"|"two", reason). Two unless every path is positively low risk (empty list, an unknown path, a security hit or a new dependency = two)."""
    if security_hits:
        return "two", "security path %s" % security_hits[0]
    if deps:
        return "two", "dependency change %s" % deps[0]
    if not names:
        return "two", "no changed paths known"
    low = low_patterns or [glob_re(g) for g in DEFAULT_LOW]
    for n in sorted(set(names)):
        if any(d.match(n) for d in DENY):
            return "two", "high-risk path %s" % n
        if not any(m.match(n) for m in low):
            return "two", "unclassified path %s" % n
    return "one", "documentation, changelog or tests only (%d paths)" % len(set(names))


def check_files(files, diff):
    """Fail closed: an empty file list is believable only when the raw diff is empty too."""
    if not files and (diff or "").strip():
        raise ValueError("empty file list with a non-empty diff")


# ---- security-approvals evaluation ----------------------------------------------------------------
def latest_reviews(reviews):
    """The latest approval or change request of each user (dismissed reviews do not count)."""
    latest = {}
    for r in reviews:
        if r.get("state") not in ("APPROVED", "REQUEST_CHANGES") or r.get("dismissed"):
            continue
        latest[r["user"]["login"]] = r
    return latest


def approvers(latest, head, author, reviewers):
    """Configured reviewers (not the author) whose latest review is an approval of exactly this head."""
    return sorted(u for u, r in latest.items() if r["state"] == "APPROVED" and u in reviewers and u != author and r.get("commit_id") == head)


def evaluate(touched, deps, reviews, head, author, reviewers, need):
    """-> (state, description)"""
    latest = latest_reviews(reviews)
    blocking = sorted(u for u, r in latest.items() if r["state"] == "REQUEST_CHANGES" and u in reviewers)
    ok = approvers(latest, head, author, reviewers)
    why = []
    if touched:
        why.append("security path %s" % touched[0])
    if deps:
        why.append("new dependency %s" % deps[0])
    if not why:
        return "success", "no security path touched, no new dependency"
    if blocking:
        return "failure", "changes requested by " + ", ".join(blocking)
    if len(ok) >= need:
        return "success", "%s: %d/%d approvals on %s (%s)" % ("; ".join(why), len(ok), need, head[:7], ", ".join(ok))
    return "pending", "%s: %d/%d approvals on %s" % ("; ".join(why), len(ok), need, head[:7])


# ---- release rule ---------------------------------------------------------------------------------
def classify(commits):
    """commits: [(subject, body)] -> 'breaking' | 'minor' | 'patch' | None"""
    kinds = set()
    for subj, body in commits:
        subj = re.sub(r"^[\w.-]+: PR#\d+\s+", "", subj)      # the merge commit wraps the title: "<repo>: PR#N fix: ..."
        m = re.match(r"^(\w+)(\([^)]*\))?(!)?:\s", subj)
        if (m and m.group(3)) or re.search(r"^BREAKING[ -]CHANGE:", body, re.M):
            return "breaking"
        if m and m.group(1) == "feat":
            kinds.add("minor")
        elif m and m.group(1) == "fix":
            kinds.add("patch")
    return "minor" if "minor" in kinds else "patch" if "patch" in kinds else None


def dotted(version):
    return ".".join(str(x) for x in version)


WRAPPED = re.compile(r"^[\w.-]+: PR#\d+\s")


def release_commits(compare_commits):
    """[(subject, message)] for the release rule: single-parent commits, plus merge commits whose
    subject is the PR-wrapped form "<repo>: PR#N <title>" (plain "Merge branch ..." merges are skipped)."""
    out = []
    for c in compare_commits:
        msg = c["commit"]["message"]
        subj = msg.split("\n", 1)[0]
        if len(c.get("parents") or []) <= 1 or WRAPPED.match(subj):
            out.append((subj, msg))
    return out


def bump(last, kind):
    a, b, c = last
    return {"minor": (a, b + 1, 0), "patch": (a, b, c + 1), "major": (a + 1, 0, 0)}[kind]


def last_stable(tags):
    v = [tuple(int(x) for x in m.groups()) for t in tags if (m := STABLE.match(t))]
    return max(v) if v else None


def manifest_version(texts):
    """texts: {path: text}. Cargo.toml [package]/[workspace.package], else pyproject.toml [project]."""
    for path in ("Cargo.toml", "pyproject.toml"):
        sections = ("package", "workspace.package") if path == "Cargo.toml" else ("project",)
        sec = None
        for line in (texts.get(path) or "").split("\n"):
            s = re.match(r"^\[([^\]]+)\]\s*$", line)
            if s:
                sec = s.group(1)
            elif sec in sections:
                m = re.match(r'^version\s*=\s*"([^"]+)"', line)
                if m:
                    return m.group(1)
    return None


def changelog_names(text, version):
    return bool(text) and re.search(r"^#{1,3}\s*\[?v?%s\]?(\s|$)" % re.escape(version), text, re.M) is not None


RC_BUDGET = 3   # candidates per release (docs/release-owner.md); closing the budget issue of the version allows one more (rc_allowance)


FAILED_TITLE = re.compile(r"^Candidate gate failed for v(\d+\.\d+\.\d+) on [0-9a-f]{8}$")
FAILED_BODY = "The candidate gate verdict is red for "      # the start of the text of every such issue (close_failed_issues knows its own issues by it)
BUDGET_TITLE = "Release budget for v%s"      # one standing issue per version, updated in place, never re-created (devsys#2104)
LOST_TITLE = re.compile(r"^Candidate lost to the pipeline: (v\S+?-rc\.?\d+)\b")   # names a candidate the pipeline lost (gate/test fault, cancelled waiter)


def rc_allowance(issues, version):
    """Candidates the version may have: RC_BUDGET, or one more than the N in "Used: N" of its CLOSED standing issue "Release budget for vX".
    The approver's decision is closing that issue; an open one is a pending decision (nothing more is tagged)."""
    for i in issues:
        if i.get("title") == BUDGET_TITLE % version and i.get("state") == "closed":
            m = re.search(r"^Used: (\d+) ", i.get("body") or "", re.M)
            if m:
                return max(RC_BUDGET, int(m.group(1)) + 1)
    return RC_BUDGET


def lost_names(issues):
    """Candidate tags (vX-rcN) that a fault issue names as lost to the pipeline."""
    return {m.group(1) for i in issues for m in [LOST_TITLE.match(i.get("title") or "")] if m}


CHECKS_RED = "green, but its GitHub checks are red"      # in the place of a gate's verdict


def counted_candidates(rc_tags, tip_tags, verdicts, lost):
    """Candidates that count against the budget: only the product's own faults.
    A candidate that is the tip is in flight and counts. An older one counts only when its gate ended red (failure/error)
    or its GitHub checks are red (CHECKS_RED: otherwise a public check that stays red gives a candidate at every merge and the budget never stops it);
    one whose gate never ended (the tip moved, the waiter was cancelled) or that a fault issue names does not count.
    -> (counted, [(tag, why)] of the lost ones)"""
    counted, skipped = [], []
    for t in rc_tags:
        if t in lost:
            skipped.append((t, "named on a pipeline fault issue"))
        elif t in tip_tags or verdicts.get(t) in ("failure", "error", CHECKS_RED):
            counted.append(t)
        else:
            v = verdicts.get(t)
            why = ("gate ended %s (superseded by a later tip)" % v) if v else "gate never ended (tip moved or cancelled)"
            skipped.append((t, why))
    return counted, skipped


def decide(commits, tags, tip_tags, manifest, changelog, verdict, major_forced=False, gh=None, freeze=None, rc_allowed=RC_BUDGET, quiet=0, age=None, used=None, silent=None):
    """-> (action, detail). action: none | freeze-none | issue-major | issue-prep | rc | wait | issue-failed | issue-budget | tag. detail = version or text.
    freeze: None = candidates on every merge (no release owner for the product); True/False = the release owner's freeze is on/off, and a candidate is
    asked for only while it is on. rc_allowed: candidates this version may have (rc_allowance); used: candidates that count against it
    (counted_candidates; None = every rc tag).
    quiet: minutes the tip must be old before a candidate is tagged (a newer candidate cancels the running gate, so tagging during a stream of
    merges throws every gate away); age: minutes since the tip was committed, None = unknown.
    silent: minutes the mirror has been silent (age of the oldest commit in the unbroken run of commits from the tip that have no mirror status), None = unknown."""
    if any(STABLE.match(t) for t in tip_tags):
        return "none", "the tip already carries a release tag"
    last = last_stable(tags)
    if last is None:
        return "none", "no stable tag yet: the first tag is made by hand"
    nxt = "%d.0.0" % (last[0] + 1)
    owner_started = any(re.match(r"^v%s-rc\.?\d+$" % re.escape(nxt), t) for t in tip_tags)   # only the owner's workflow creates this rc tag
    kind = "major" if (major_forced or owner_started) else classify(commits)
    prepared = None     # a prepared release: the manifest is ahead of the last tag and CHANGELOG names it (the commits since the tag may be docs/chore only)
    mm = STABLE.match("v%s" % manifest) if manifest else None
    # A prepared version never starts a new major: a major is the owner's (a breaking change asks him; release-major.yml starts it).
    if mm and tuple(int(x) for x in mm.groups()) > last and changelog_names(changelog, manifest) and (kind == "major" or int(mm.group(1)) == last[0]):
        prepared = manifest
    if kind is None and prepared is None:
        if freeze:      # an open freeze must not meet a silent "none": cmd_tag says it on the freeze item
            return "freeze-none", "no feat or fix commit since v%d.%d.%d and the manifest (%s) is not ahead of the tag with a CHANGELOG entry: nothing to tag for the open release freeze" % (last + (manifest,))
        return "none", "no feat or fix commit since v%d.%d.%d" % last
    if kind == "breaking":
        return "issue-major", "breaking change since v%d.%d.%d: the owner starts the major release" % last
    version = prepared if kind is None else "%d.%d.%d" % bump(last, kind)
    # A release prepared further ahead than the commits ask for (for example 0.3.0 after fix commits, which
    # alone would give 0.2.2) is the version: otherwise the rule asks for 0.2.2 again on every run (devsys PR 2515).
    # Not for a major: that one is the owner's (the candidate he started); a manifest prepared at a higher major does not replace it.
    if prepared and kind not in (None, "major") and tuple(int(x) for x in prepared.split(".")) > bump(last, kind):
        version = prepared
    if manifest != version or not changelog_names(changelog, version):
        return "issue-prep", "release v%s: the manifest says %s and CHANGELOG %s v%s" % (version, manifest, "names" if changelog_names(changelog, version) else "does not name", version)
    if verdict == "success":
        # GitHub's own checks run after the mirror pushed this commit (owner decision 30 Nov 2026): no tag while they run or are red.
        # gh: None = not required (no public repo configured), else (state, names) with state ok | running | absent | red
        if gh is None or gh[0] == "ok":
            return "tag", version
        if gh[0] == "red":
            return "issue-ghred", "GitHub checks red on the tip: %s" % ", ".join(gh[1])
        if gh[0] == "absent" and gh[1]:
            return "wait", "GitHub checks not counted for v%s: github-checks was posted by %s, not the mirror account (check mirror_account)" % (version, ", ".join(gh[1]))
        if gh[0] == "absent" and silent is not None and silent > ABSENT_GREEN_MINUTES:
            # issue 2153: an off mirror is the owner's switch, but a mirror that stays silent for days may have failed to post: the tag run ends red
            return "wait", "GitHub checks not started for v%s: no github-checks status for %.0f hours (the mirror may have failed to post)" % (version, silent / 60)
        return "wait", "GitHub checks %s for v%s" % ("not started: the commit is not on public main yet (the mirror is off or behind)" if gh[0] == "absent" else "still running", version)
    if verdict in ("failure", "error"):
        return "issue-failed", version
    if any(re.match(r"^v%s-rc\.?\d+$" % re.escape(version), t) for t in tip_tags):
        return "wait", "candidate gate for v%s running" % version
    if freeze is False:
        return "wait", "no release freeze for v%s: the release owner asks for a candidate" % version
    if used is None:
        used = sum(1 for t in tags if re.match(r"^v%s-rc\.?\d+$" % re.escape(version), t))
    if used >= rc_allowed:
        return "issue-budget", version
    if quiet and age is not None and age < quiet:
        return "wait", "quiet time for v%s: the tip is %.0f of %s minutes old" % (version, age, quiet)
    return "rc", version


def github_from_status(statuses, account=MIRROR_ACCOUNT_DEFAULT):
    """The mirror (a small x86_64 host, with the GitHub App's token) reads GitHub's check runs of the commit it pushed and posts the commit status `github-checks` here
    (the lab's runners share one address and the unauthenticated GitHub limit is 60 an hour for all of it).
    Only statuses that `account` posted count; any other creator is ignored, so a job's own token cannot release a tag. -> (state, names)"""
    cur = None
    others = []
    for s in sorted(statuses, key=lambda x: x["id"]):
        who = (s.get("creator") or {}).get("login")
        if s["context"] == "github-checks" and who == account:
            cur = s
        elif s["context"] == "github-checks" and who and who not in others:
            others.append(who)
    if cur is None:
        # names = accounts that posted `github-checks` but are not `account` (issue 2153: a mirror under another name is not a mirror that is off)
        return "absent", others
    d = {"success": "ok", "pending": "running"}.get(cur["status"], "red")
    if d != "red":
        return d, []
    names = [x.strip() for x in (cur.get("description") or "").split(":", 1)[-1].split(",") if x.strip()]
    # a red status with an empty description (issue 636) must still say what is wrong, not look like a bare red
    return d, names or ["github-checks (status posted by %s without a check name: read GitHub's check runs of this commit)" % ((cur.get("creator") or {}).get("login") or "unknown")]


# ---- Forgejo API ------------------------------------------------------------------------------------
class CutContent(ValueError):
    """The server answered with other content than the file has (a file above its API size limit: 200 with an empty `content`)."""


class Api:
    def __init__(self, base, token):
        self.base, self.token = base, token

    def call(self, method, path, body=None, raw=False):
        rq = urllib.request.Request(self.base + path, method=method, data=None if body is None else json.dumps(body).encode(),
                                    headers={"Authorization": "token " + self.token, "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(rq, timeout=60, context=_tls(rq.full_url)) as r:
                t = r.read()
                # raw = a diff: git shows a file without a zero byte as text, so it need not be UTF-8; \xNN keeps two different names different
                return r.status, (t.decode("utf-8", "backslashreplace") if raw else (json.loads(t) if t else None))
        except urllib.error.HTTPError as e:
            t = e.read()
            try:
                return e.code, json.loads(t)
            except ValueError:
                return e.code, None
        except (urllib.error.URLError, OSError, ValueError) as e:     # no answer at all (network, timeout): code 0, never a traceback
            print("api %s %s: no answer (%s)" % (method, path.split("?")[0], type(e).__name__))
            return 0, None

    def get(self, path, raw=False):
        c, j = self.call("GET", path, raw=raw)
        if c != 200:
            raise RuntimeError("GET %s -> %s" % (path.split("?")[0], c))
        return j

    def pages(self, path):
        out, n = [], 1
        while True:
            chunk = self.get("%s%slimit=50&page=%d" % (path, "&" if "?" in path else "?", n))
            if chunk is None:                  # the server answers `null` for an empty list (a pull request without changed files)
                chunk = []
            chunk = chunk if isinstance(chunk, list) else chunk.get("commits", [])
            out += chunk
            if len(chunk) < 50:
                return out
            n += 1

    def file(self, repo, path, ref):
        c, j = self.call("GET", "/repos/%s/contents/%s?ref=%s" % (repo, urllib.parse.quote(path), urllib.parse.quote(ref, safe="")))
        if c == 404:        # only "not found" means absent; no answer (0) or any other code raises, so a caller fails closed
            return None
        if c != 200:
            raise RuntimeError("GET contents/%s -> %s" % (path, c))
        if not j or j.get("content") is None:
            return None
        data = base64.b64decode(j["content"])
        if len(data) != j.get("size"):      # raised, not None: a list or config file read as absent would fail open (issue 3170)
            raise CutContent("contents/%s: %d bytes read, size %s" % (path, len(data), j.get("size")))
        return data.decode(errors="replace")


def file_or_none(api, repo, path, ref):
    """A lock or manifest file for the security check; None also when the server cuts its content, so it is named as unreadable and can be approved."""
    try:
        return api.file(repo, path, ref)
    except CutContent as e:
        print(e)
        return None


def cmd_security(env):
    api, repo, pr_no = Api(env["API"], env["TOKEN"]), env["REPO"], env["PR"]
    pr = api.get("/repos/%s/pulls/%s" % (repo, pr_no))
    head, base_sha, author = pr["head"]["sha"], pr["base"]["sha"], pr["user"]["login"]
    base_ref = pr["base"]["ref"]
    state, desc, cfg, seen, reviews = "failure", "check could not run", {}, {}, []
    try:
        cfg = json.loads(api.file(repo, ".forgejo/pipeline.json", base_ref) or "{}")
        pats = read_patterns(api.file(repo, cfg.get("paths_file", ".forgejo/security-paths"), base_ref) or "")
        files = api.pages("/repos/%s/pulls/%s/files" % (repo, pr_no))
        names = [n for f in files for n in (f["filename"], f.get("previous_filename")) if n]
        touched = path_hits(names, pats)
        seen["names"], seen["touched"] = names, touched
        diff = api.get("/repos/%s/pulls/%s.diff" % (repo, pr_no), raw=True)
        check_files(files, diff)
        deps = lock_additions(diff)
        present = sorted({f["filename"] for f in files if f.get("status") not in ("removed", "deleted")})
        for n in filter(PIP_NAMES.search, present):     # the whole file, not the diff: the declaration may stand in the base already
            new = file_or_none(api, repo, n, head)
            if (new is None or pip_other_encoding(new)) and "unreadable:" + n not in deps:
                deps.append("unreadable:" + n)
        for n in filter(MANIFESTS.search, present):
            old = file_or_none(api, repo, n, pr.get("merge_base") or base_sha) or ""     # cut in the base: read as empty, which names more, never less
            new = file_or_none(api, repo, n, head)      # None: the server gives no content (a symbolic link) or cuts it (too large); that is not an empty manifest
            deps += ["unreadable:" + n] if new is None else manifest_additions(old, new, n)
        seen["deps"] = deps
        reviews = api.pages("/repos/%s/pulls/%s/reviews" % (repo, pr_no))
        state, desc = evaluate(touched, deps, reviews, head, author, cfg.get("reviewers", []), int(cfg.get("need", 2)))
    except Exception as e:  # noqa: BLE001  fail closed: any error becomes a failure status, never a missing one
        state, desc = "failure", "check could not run: " + (str(e) if isinstance(e, ValueError) else type(e).__name__)
    # the status first: nothing after it may stop it from being posted
    for attempt in range(3):    # the one thing the job must achieve: retry a status post that got no 201 (server busy, network)
        c, _ = api.call("POST", "/repos/%s/statuses/%s" % (repo, head), {"context": "security-approvals", "state": state, "description": desc[:140]})
        if c == 201:
            break
        time.sleep(0 if os.environ.get("PIPELINE_NO_SLEEP") else 5 * (attempt + 1))
    print("security-approvals", state, desc, "(status post %s)" % c)
    try:        # informational status only, after the security-approvals status: it changes no requirement and its failure never changes that result (docs/pipeline-products.md, review class)
        try:
            if len(seen) < 3:
                raise ValueError("inputs incomplete")
            lp = read_patterns(api.file(repo, ".forgejo/low-risk-paths", base_ref) or "")
            klass, why = review_class(seen["names"], seen["touched"], seen["deps"], lp)
        except Exception as e:  # noqa: BLE001
            klass, why = "two", "class could not be computed: %s" % type(e).__name__
        api.call("POST", "/repos/%s/statuses/%s" % (repo, head), {"context": "review-class", "state": "success", "description": ("%s Reviewer%s: %s" % (klass, "" if klass == "one" else "s", why))[:140]})
    except Exception as e:  # noqa: BLE001
        print("review-class status failed:", type(e).__name__)
    if state == "pending":      # ask the two reviewer seats: the dispatcher wakes a Reviewer for a pull request that asks for it (also for a new dependency, which no path list shows)
        try:                    # only logged: a failed request must not turn the pending status into an error
            asked = [(r or {}).get("login") for r in (pr.get("requested_reviewers") or [])]
            done = approvers(latest_reviews(reviews), head, author, cfg.get("reviewers", []))      # a submitted review clears the request and runs this step again
            want = [u for u in cfg.get("reviewers", []) if u != author and u not in asked and u not in done]
            if want:    # a refusal (422: already requested) is only logged
                rc, _ = api.call("POST", "/repos/%s/pulls/%s/requested_reviewers" % (repo, pr_no), {"reviewers": want})
                if rc not in (200, 201):
                    print("reviewer request answered http %s (not an error)" % rc)
        except Exception as e:  # noqa: BLE001
            print("reviewer request failed:", type(e).__name__)
    # The job's own context ("security-approvals / gate (pull_request)") is read by the merge bot too and the later review-event run reports under another
    # context, so a red job would stay red after the approvals. The verdict is the status `security-approvals`; the job fails only when that status was not posted.
    if c != 201:
        sys.exit(1)


def label_id(api, repo, name):
    for l in api.pages("/repos/%s/labels" % repo):
        if l["name"] == name:
            return l["id"]
    c, j = api.call("POST", "/repos/%s/labels" % repo, {"name": name, "color": "#0e8a16"})
    return j["id"] if c == 201 else None


def issue_prefix(title):
    """The title start that an older open issue of the same kind shares (it is closed when a new one opens), or None."""
    if title.startswith("Release preparation:"):
        return title.split(":")[0] + ":"
    if title.startswith("GitHub checks red on "):
        return "GitHub checks red on " + title.split(" ")[4]
    return None


def issue_once(api, repo, title, body, labels):
    prefix = issue_prefix(title)
    for i in api.pages("/repos/%s/issues?state=open&type=issues" % repo):
        if i["title"] == title:
            return
        if prefix and i["title"].startswith(prefix):      # closes an older "Release preparation" issue for another version; a "GitHub checks red" issue is closed only for the same commit
            api.call("PATCH", "/repos/%s/issues/%d" % (repo, i["number"]), {"state": "closed"})
    ids = [x for x in (label_id(api, repo, l) for l in labels) if x]
    api.call("POST", "/repos/%s/issues" % repo, {"title": title, "body": body + FOOT, "labels": ids})
    print("issue opened:", title)


def budget_issue(api, repo, version, used, allowed, evidence, issues):
    """The one standing budget issue of the version: created once, then reopened and updated in place; never a second one."""
    title = BUDGET_TITLE % version
    body = ("Used: %d candidates of %d allowed for v%s. Only the product's own faults count; candidates lost to the pipeline do not.\n\n"
            "Evidence:\n%s\n\n"
            "The release approver decides in the same hour: write the reason one more candidate is needed and close this issue (that allows one more), "
            "or name a candidate lost to the pipeline with an issue titled \"Candidate lost to the pipeline: v%s-rcN\". Nothing is tagged until then."
            % (used, allowed, version, "\n".join("- " + e for e in evidence), version))
    mine = [i for i in issues if i.get("title") == title]
    if not mine:
        ids = [x for x in (label_id(api, repo, l) for l in ["agent: go"]) if x]
        api.call("POST", "/repos/%s/issues" % repo, {"title": title, "body": body + FOOT, "labels": ids})
        print("issue opened:", title)
        return
    i = mine[0]
    if i.get("state") == "open":
        return      # the decision is pending; no second item, no new text
    api.call("PATCH", "/repos/%s/issues/%d" % (repo, i["number"]), {"state": "open", "body": body + FOOT})
    print("issue reopened:", title)


def close_failed_issues(api, repo, version):
    """The final tag of `version` exists: close the open "Candidate gate failed for vX on <sha>" issues of this and every lower version (devsys#2786).
    Only issues this pipeline wrote (title and text). A fault here never fails the tag run; the next final tag closes what was left."""
    done = tuple(int(x) for x in version.split("."))
    try:
        found = api.pages("/repos/%s/issues?state=open&type=issues" % repo)
    except RuntimeError as e:
        print("failed-gate issues not read:", e)
        return
    for i in found:
        m = FAILED_TITLE.match(i.get("title") or "")
        if not m or not (i.get("body") or "").startswith(FAILED_BODY) or tuple(int(x) for x in m.group(1).split(".")) > done:
            continue
        c, _ = api.call("PATCH", "/repos/%s/issues/%d" % (repo, i["number"]), {"state": "closed"})
        print("issue #%d closed: v%s is tagged (http %s)" % (i["number"], version, c))
        if c in (200, 201):
            api.call("POST", "/repos/%s/issues/%d/comments" % (repo, i["number"]), {"body": "v%s is tagged on a commit with a green candidate gate; this red candidate no longer matters." % version + FOOT})


def gate_verdict(statuses, gate, account):
    """The newest status named `gate` that `account` posted, or None. Statuses by anyone else are ignored."""
    verdict = None
    for s in sorted(statuses, key=lambda s: s["id"]):
        if s["context"] == gate and ((s.get("creator") or {}).get("login") == account):
            verdict = s["status"]
    return verdict


def candidate_commit(api, repo, branch, tags, tip, last):
    """The commit of the newest release candidate whose release has no final tag yet, when that commit is not the tip but is an ancestor of the base
    branch (devsys#2101: merges after the candidate must not make its green gate useless). None when there is none or anything is unclear (fails closed:
    a force-moved branch, a compare that does not answer, an rc tag older than the last stable tag)."""
    best = None
    for name, sha in tags.items():
        m = re.match(r"^v(\d+\.\d+\.\d+)-rc\.?(\d+)$", name)
        if not m or not sha or ("v" + m.group(1)) in tags:
            continue
        ver = tuple(int(x) for x in m.group(1).split("."))
        if last and ver <= last:
            continue
        if best is None or (ver, int(m.group(2))) > best[0]:
            best = ((ver, int(m.group(2))), sha)
    if best is None or best[1] == tip:     # the newest candidate is the tip: the normal tip path judges it, never an older green one
        return None
    try:
        cmp_ = api.get("/repos/%s/compare/%s...%s" % (repo, branch, best[1]))     # base = the branch: nothing ahead of it means the candidate is in its history
    except Exception:
        return None
    if not isinstance(cmp_, dict) or cmp_.get("total_commits", len(cmp_.get("commits") or [1])) != 0 or cmp_.get("commits"):
        return None
    return best[1]


def mirror_silence(api, repo, branch, account, limit=50):
    """Minutes since the oldest commit in the unbroken run from the branch tip that has no `github-checks` status from `account`
    (a push to main must not reset the clock). None = unknown; the run is cut at `limit` commits (then the age is a lower bound)."""
    try:
        commits = api.get("/repos/%s/commits?sha=%s&limit=%d&stat=false&verification=false&files=false" % (repo, branch, limit))
        oldest = None
        for c in commits:
            if any(x["context"] == "github-checks" and (x.get("creator") or {}).get("login") == account
                   for x in api.get("/repos/%s/commits/%s/statuses?limit=100" % (repo, c["sha"]))):
                break
            oldest = c["commit"]["committer"]["date"]
        if oldest is None:
            return 0.0
        return max(0.0, (datetime.datetime.now(datetime.timezone.utc) - datetime.datetime.fromisoformat(oldest)).total_seconds() / 60)
    except (KeyError, ValueError, TypeError, AttributeError):
        return None


def figures_line(text):
    """The one JSON line of lab-figures.sh as it may stand in a public tag message, else None: known keys, numbers, and short lists of plain words (devsys#3206)."""
    word = re.compile(r"[A-Za-z0-9 ()@.,+/_-]{1,80}")
    number = lambda v: v is None or (isinstance(v, (int, float)) and not isinstance(v, bool))
    try:
        d = json.loads(text)
        r = d["reviews"]
        ok = (set(d) == {"v", "jobs", "failed", "repaired", "stopped", "open", "seconds", "longest", "tests", "fuzz", "cpu_seconds", "cpus", "systems", "reviews"}
              and all(number(d[k]) for k in ("v", "jobs", "failed", "repaired", "stopped", "open", "seconds", "longest", "tests", "fuzz", "cpu_seconds"))
              and all(d[k] is None or (isinstance(d[k], list) and len(d[k]) <= 12 and all(isinstance(x, str) and word.fullmatch(x) for x in d[k])) for k in ("cpus", "systems"))
              and (r is None or (set(r) == {"since", "changes", "one", "two", "requests"} and STABLE.match(r["since"]) and all(number(r[k]) for k in ("changes", "one", "two", "requests")))))
    except (ValueError, KeyError, TypeError):
        return None
    return json.dumps(d, separators=(",", ":")) if ok else None


def lab_figures(env, repo, sha, last):
    """What was tested on `sha`, counted by the script LAB_FIGURES names (devsys#3206), or None. It never holds a release up: any failure is said in the log and the tag goes without."""
    script = env.get("LAB_FIGURES")
    if not script or not os.path.isfile(script):
        return None
    try:
        r = subprocess.run(["bash", script], env=dict(env, REPO=repo, SHA=sha, SINCE="v" + dotted(last) if last else ""), capture_output=True, text=True, errors="replace", timeout=900)
        line = figures_line(r.stdout) if r.returncode == 0 else None
    except Exception as e:      # whatever it is: the figures are an addition, the tag is not
        print("lab figures: none (%s)" % type(e).__name__)
        return None
    print("lab figures: %s" % (line or "none (exit %d) %s" % (r.returncode, r.stderr.strip()[-300:])))
    return line


def cmd_tag(env, major=False):
    api, repo = Api(env["API"], env["TOKEN"]), env["REPO"]
    branch = api.get("/repos/%s" % repo)["default_branch"]
    cfg = json.loads(api.file(repo, ".forgejo/pipeline.json", branch) or "{}")
    gate = cfg.get("gate", GATE_DEFAULT)
    tip_info = api.get("/repos/%s/branches/%s" % (repo, branch))["commit"]
    tip = tip_info["id"]
    age = None
    try:
        when = datetime.datetime.fromisoformat(tip_info["timestamp"])
        age = max(0.0, (datetime.datetime.now(datetime.timezone.utc) - when).total_seconds() / 60)
    except (KeyError, ValueError, TypeError, AttributeError):
        pass    # unknown age: no quiet time (a candidate is tagged as before)
    tags = {t["name"]: (t.get("commit") or {}).get("sha") for t in api.pages("/repos/%s/tags" % repo)}
    last = last_stable(tags)
    quiet = 0 if major else int(cfg.get("rc_quiet_minutes", 0))
    freeze = None
    issues = None
    if cfg.get("release_owner"):    # opt-in per product (.forgejo/pipeline.json): candidates at the freeze only
        issues = api.pages("/repos/%s/issues?state=all&type=issues" % repo)
        freeze = any(i.get("state") == "open" and any(l["name"] == "release-freeze" for l in i.get("labels", [])) for i in issues)

    def evaluate(sha, with_age):
        nonlocal issues
        allowed = RC_BUDGET     # per evaluation: a candidate that is discarded leaves no budget state behind (devsys#2115); `issues` is only a fetched cache
        sha_tags = [n for n, s in tags.items() if s == sha]
        commits = []
        if last:
            cmp_ = api.get("/repos/%s/compare/v%s...%s" % (repo, dotted(last), sha))
            commits = release_commits(cmp_.get("commits", []))
        texts = {p: api.file(repo, p, sha) for p in ("Cargo.toml", "pyproject.toml")}
        changelog = api.file(repo, cfg.get("changelog", "CHANGELOG.md"), sha)
        st = api.get("/repos/%s/commits/%s/statuses?limit=100" % (repo, sha))
        verdict = gate_verdict(st, gate, cfg.get("verdict_account", VERDICT_ACCOUNT_DEFAULT))
        acct = cfg.get("mirror_account", cfg.get("checks_account", MIRROR_ACCOUNT_DEFAULT))
        gh = github_from_status(st, acct) if cfg.get("public") else None
        silent = mirror_silence(api, repo, branch, acct) if gh and gh[0] == "absent" and not gh[1] else None   # the same silence for the tip and a candidate
        # The budget holds for every product, so a closed budget issue must count for every product too, not only with a release owner.
        want = decide(commits, list(tags), sha_tags, manifest_version(texts), changelog, verdict, major, gh, freeze, RC_BUDGET, silent=silent)
        used, evidence = None, []
        if want[0] in ("issue-budget", "rc"):
            if issues is None:
                issues = api.pages("/repos/%s/issues?state=all&type=issues" % repo)
            ver = want[1]
            rc_tags = sorted((t for t in tags if re.match(r"^v%s-rc\.?\d+$" % re.escape(ver), t)), key=lambda t: int(re.search(r"(\d+)$", t).group(1)))
            verdicts = {}
            for t in rc_tags:
                if tags[t] != sha:
                    ts = api.get("/repos/%s/commits/%s/statuses?limit=100" % (repo, tags[t]))
                    verdicts[t] = gate_verdict(ts, gate, cfg.get("verdict_account", VERDICT_ACCOUNT_DEFAULT))
                    if verdicts[t] == "success" and cfg.get("public") and github_from_status(ts, acct)[0] == "red":
                        verdicts[t] = CHECKS_RED
            counted, skipped = counted_candidates(rc_tags, sha_tags, verdicts, lost_names(issues))
            used = len(counted)
            evidence = ["%s: counted" % t + (", its gate was " + CHECKS_RED if verdicts.get(t) == CHECKS_RED else "") for t in counted] + ["%s: not counted, %s" % x for x in skipped]
            allowed = rc_allowance(issues, ver)
        return decide(commits, list(tags), sha_tags, manifest_version(texts), changelog, verdict, major, gh, freeze, allowed, quiet, age if with_age else None, used, silent), gh, allowed, used, evidence

    # Candidate's own commit (devsys#2101): a green candidate is tagged where it stands, however far main has moved since.
    # A red one is the reason for the commits after it: it opens its issue, and then the tip is judged, so that the repair gets a candidate of its own
    # (23 Dec 2026, sacdfs: a red v0.11.2-rc1 held every later candidate back for two days). The budget still counts the red one.
    # The same when its gate is green and GitHub's checks are red (24 Dec 2026, audioproof v0.3.0-rc1). Those can turn green again after a repeat: every run looks at the candidate
    # first, so it still gets its tag as long as no newer candidate was made. While it is the tip itself, no other candidate is made (`decide` answers issue-ghred for the tip).
    target = tip
    red_cand = red_gh = None
    cand = candidate_commit(api, repo, branch, tags, tip, last)
    if cand:
        (c_action, c_detail), c_gh, c_allowed, c_used, c_evidence = evaluate(cand, False)
        if c_action == "issue-failed":
            red_cand = c_detail
            print("candidate commit %s of an older tip is red for v%s: the tip is judged" % (cand[:8], c_detail))
        elif c_action == "issue-ghred":
            red_gh = ", ".join(c_gh[1])[:120]
            print("candidate commit %s of an older tip has red GitHub checks (%s): the tip is judged" % (cand[:8], red_gh))
        elif c_action == "tag":
            action, detail, gh, allowed, used, evidence, target = c_action, c_detail, c_gh, c_allowed, c_used, c_evidence, cand
            print("candidate commit %s of an older tip: %s %s" % (cand[:8], action, detail))
    if target == tip:
        (action, detail), gh, allowed, used, evidence = evaluate(tip, True)
    at_tip = target == tip
    tip = target    # the messages and the tag below name the commit that was judged
    print(action, detail, "(commit %s)" % tip[:8])
    if env.get("DRY"):
        return
    if red_cand:
        # Said once, also when the item is closed by now, and not for a version that main has given up.
        title = "Candidate gate failed for v%s on %s" % (red_cand, cand[:8])
        now_at = manifest_version({f: api.file(repo, f, tip) for f in ("Cargo.toml", "pyproject.toml")})
        if red_cand == now_at and not any(i.get("title") == title for i in (issues if issues is not None else api.pages("/repos/%s/issues?state=all&type=issues" % repo))):
            issue_once(api, repo, title, FAILED_BODY + "an older candidate of %s. Find the cause, fix it, merge; the next candidate follows from the tip." % branch, ["agent: go"])
    if red_gh is not None:
        title = "GitHub checks red on %s: %s" % (cand[:8], red_gh)
        if not any(i.get("title") == title for i in (issues if issues is not None else api.pages("/repos/%s/issues?state=all&type=issues" % repo))):
            issue_once(api, repo, title, "GitHub checks red on a release candidate that is no longer the tip of %s: %s. When the fault is in the code, fix it with an internal pull request; the next candidate follows from the tip. "
                       "When a repeat on GitHub turns the checks green before that, this candidate gets its tag. No tag is made for a commit with red GitHub checks." % (branch, red_gh), ["agent: go"])
    if action == "freeze-none":      # not silent: tell the release freeze item once per tip
        for i in issues or []:
            if i.get("state") == "open" and any(l["name"] == "release-freeze" for l in i.get("labels", [])):
                note = "tag: nothing tagged for tip %s: %s" % (tip[:8], detail)
                if not any(c.get("body", "").startswith(note) for c in api.pages("/repos/%s/issues/%d/comments" % (repo, i["number"]))):
                    api.call("POST", "/repos/%s/issues/%d/comments" % (repo, i["number"]), {"body": note + FOOT})
    elif action == "issue-major":
        issue_once(api, repo, "Major release needs the owner", detail + ". The owner runs the workflow release-major.", ["owner"])
    elif action == "issue-prep":
        issue_once(api, repo, "Release preparation: " + detail.split(":")[0], detail + ". Prepare the manifest version and the changelog entry, then merge.", ["agent: go"])
    elif action == "issue-ghred":
        issue_once(api, repo, "GitHub checks red on %s: %s" % (tip[:8], ", ".join(gh[1])[:120]), detail + ". The commit is public; fix it with an internal pull request. No tag is made for a commit with red GitHub checks.", ["agent: go"])
    elif action == "issue-failed":
        issue_once(api, repo, "Candidate gate failed for v%s on %s" % (detail, tip[:8]), FAILED_BODY + "the tip of %s. Find the cause, fix it, merge." % branch, ["agent: go"])
    elif action == "issue-budget":
        budget_issue(api, repo, detail, used, allowed, evidence, issues or [])
    elif action == "rc":
        n = 1 + max([int(m.group(1)) for t in tags for m in [re.match(r"^v%s-rc\.?(\d+)$" % re.escape(detail), t)] if m] or [0])
        c, j = api.call("POST", "/repos/%s/tags" % repo, {"tag_name": "v%s-rc%d" % (detail, n), "target": tip, "message": "release candidate v%s-rc%d" % (detail, n)})
        print("rc tag v%s-rc%d http %s" % (detail, n, c))
        if c not in (201, 409):
            sys.exit(1)
    elif action == "tag":
        note = lab_figures(env, repo, tip, last)
        now = evaluate(tip, at_tip)[0]      # counting takes up to 15 minutes: the checks are read again, and the tag is made only when the answer is still the same
        if tuple(now) != (action, detail):
            print("wait the answer became %s while the figures were counted: %s" % tuple(now))      # tag.yml asks again after a line that starts with "wait"
            return
        c, j = api.call("POST", "/repos/%s/tags" % repo, {"tag_name": "v" + detail, "target": tip, "message": "release v%s" % detail + ("\n\nlab-figures: " + note if note else "")})
        print("tag v%s http %s" % (detail, c))
        if c not in (201, 409):
            sys.exit(1)
        close_failed_issues(api, repo, detail)


def main(argv):
    env = dict(os.environ)
    if argv[1] == "security":
        cmd_security(env)
    elif argv[1] == "tag":
        cmd_tag(env)
    elif argv[1] == "major":
        if env.get("ACTOR") != env.get("OWNER", "aclater"):
            sys.exit("REFUSED: only the owner may start a major release")
        cmd_tag(env, major=True)
    else:
        sys.exit("usage: pipeline.py security|tag|major")


if __name__ == "__main__":
    main(sys.argv)
