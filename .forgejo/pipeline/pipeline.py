#!/usr/bin/env python3
"""Product pipeline steps that run on the internal Git server (docs/pipeline-products.md). Standard library only.

  pipeline.py security   a pull request: post the commit status `security-approvals` on its head
  pipeline.py tag        main: tag by rule (release candidate tag, wait for the candidate gate, final tag)
  pipeline.py major      same as tag for the next major version; the workflow lets only the owner run it

Environment: TOKEN (status/issue/tag rights), API (http://host/api/v1), REPO (owner/name), PR (security), ACTOR (major).
Config on the base branch: .forgejo/pipeline.json {"reviewers":[..],"need":2,"paths_file":".forgejo/security-paths","gate":"candidate-gate / verdict"}.
Everything is read through the API; no code of a pull request is run."""
import base64, json, os, re, sys, urllib.error, urllib.parse, urllib.request

FOOT = "\n\n(pipeline step, no agent involved)"
GATE_DEFAULT = "candidate-gate / verdict"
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
LOCK_NAMES = re.compile(r"(^|/)(Cargo\.lock|poetry\.lock|uv\.lock|Pipfile\.lock|[^/]*requirements[^/]*\.(txt|in)|[^/]*\.lock)$|(^|/)locks/")
MANIFESTS = re.compile(r"(^|/)(Cargo\.toml|pyproject\.toml)$")
NOT_DEPS = {"classifiers", "keywords", "authors", "maintainers", "license-files", "requires-python", "readme", "description", "urls", "scripts", "gui-scripts", "entry-points"}


def lock_additions(diff):
    """New package names or package sources in the lock files of a unified diff. Version changes do not count."""
    add, rem, cur = set(), set(), None
    for line in diff.splitlines():
        if line.startswith("diff --git "):
            cur = line.split(" b/", 1)[-1]
            continue
        if cur is None or not LOCK_NAMES.search(cur) or line.startswith(("+++", "---")) or not line[:1] in "+-":
            continue
        tgt = add if line[0] == "+" else rem
        m = re.match(r'^[+-]name = "([^"]+)"', line)
        if m:
            tgt.add(m.group(1))
        m = re.match(r'^[+-]source = "([^"]+)"', line)
        if m:
            tgt.add("source:" + m.group(1))
        m = re.match(r"^[+-]([A-Za-z0-9][A-Za-z0-9_.\-]*)(\[[^\]]*\])?==", line)
        if m:
            tgt.add(m.group(1).lower().replace("_", "-"))
        m = re.match(r"^[+-]\s*(--index-url|--extra-index-url|-i|--find-links|-f)[ =]+(\S+)", line)
        if m:
            tgt.add("source:" + m.group(2))
    return sorted(add - rem)


def manifest_deps(text, path):
    """Dependency names (and git/registry sources) declared in a Cargo.toml or pyproject.toml."""
    out, sec, key, cargo = set(), "", None, path.endswith("Cargo.toml")
    for raw in text.splitlines():
        s = raw.strip()
        m = re.match(r"^\[([^\[\]]+)\]$", s)
        if m:
            sec, key = m.group(1).strip(), None
            mm = re.match(r".*dependencies\.([^.\s]+)$", sec)
            if mm:
                out.add(mm.group(1))
            continue
        if cargo:
            if sec.endswith("dependencies") and not sec.endswith("dependencies."):
                mm = re.match(r"^([A-Za-z0-9_\-]+)\s*=\s*(.*)$", s)
                if mm:
                    out.add(mm.group(1))
                    for k in ("git", "registry"):
                        sm = re.search(k + r'\s*=\s*"([^"]+)"', mm.group(2))
                        if sm:
                            out.add("source:%s:%s" % (mm.group(1), sm.group(1)))
            elif re.match(r".*dependencies\.[^.\s]+$", sec):
                for k in ("git", "registry"):
                    sm = re.match(r'^%s\s*=\s*"([^"]+)"' % k, s)
                    if sm:
                        out.add("source:%s:%s" % (sec.rsplit(".", 1)[-1], sm.group(1)))
            continue
        # pyproject
        mm = re.match(r"^([A-Za-z0-9_\-]+)\s*=\s*\[", s)
        if mm:
            key = mm.group(1)
        elif re.match(r"^[A-Za-z0-9_\-\"]+\s*=", s):
            key = None
        is_dep_array = sec in ("project", "build-system", "dependency-groups") or sec.startswith(("project.optional-dependencies", "dependency-groups"))
        if key and key not in NOT_DEPS and is_dep_array and (sec != "project" or key == "dependencies") and (sec != "build-system" or key == "requires"):
            for q in re.findall(r'"([^"]+)"', s):
                dm = re.match(r"^([A-Za-z0-9][A-Za-z0-9_.\-]*)\s*(\[[^\]]*\])?\s*(?:[<>=!~;@ ,(]|$)", q)
                if dm and (q == s.strip('",') or s.startswith('"') or "= [" in s or "=[" in s):
                    out.add(dm.group(1).lower().replace("_", "-"))
                    um = re.search(r"@\s*(\S+)", q)
                    if um:
                        out.add("source:%s:%s" % (dm.group(1).lower(), um.group(1)))
        if s.endswith("]") and not s.startswith('"') and "= [" not in s:
            key = None
        elif s == "]":
            key = None
    return out


# ---- security-approvals evaluation ----------------------------------------------------------------
def evaluate(touched, deps, reviews, head, author, reviewers, need):
    """-> (state, description)"""
    latest = {}
    for r in reviews:
        if r.get("state") not in ("APPROVED", "REQUEST_CHANGES") or r.get("dismissed"):
            continue
        latest[r["user"]["login"]] = r
    blocking = sorted(u for u, r in latest.items() if r["state"] == "REQUEST_CHANGES" and u in reviewers)
    ok = sorted(u for u, r in latest.items() if r["state"] == "APPROVED" and u in reviewers and u != author and r.get("commit_id") == head)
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
        m = re.match(r"^(\w+)(\([^)]*\))?(!)?:\s", subj)
        if (m and m.group(3)) or re.search(r"^BREAKING[ -]CHANGE:", body, re.M):
            return "breaking"
        if m and m.group(1) == "feat":
            kinds.add("minor")
        elif m and m.group(1) == "fix":
            kinds.add("patch")
    return "minor" if "minor" in kinds else "patch" if "patch" in kinds else None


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
        for line in (texts.get(path) or "").splitlines():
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


def decide(commits, tags, tip_tags, manifest, changelog, verdict, major_forced=False, gh=None):
    """-> (action, detail). action: none | issue-major | issue-prep | rc | wait | issue-failed | tag. detail = version or text."""
    if any(STABLE.match(t) for t in tip_tags):
        return "none", "the tip already carries a release tag"
    last = last_stable(tags)
    if last is None:
        return "none", "no stable tag yet: the first tag is made by hand"
    nxt = "%d.0.0" % (last[0] + 1)
    owner_started = any(re.match(r"^v%s-rc\.?\d+$" % re.escape(nxt), t) for t in tip_tags)   # only the owner's workflow creates this rc tag
    kind = "major" if (major_forced or owner_started) else classify(commits)
    if kind is None:
        return "none", "no feat or fix commit since v%d.%d.%d" % last
    if kind == "breaking":
        return "issue-major", "breaking change since v%d.%d.%d: the owner starts the major release" % last
    version = "%d.%d.%d" % bump(last, kind)
    if manifest != version or not changelog_names(changelog, version):
        return "issue-prep", "release v%s: the manifest says %s and CHANGELOG %s v%s" % (version, manifest, "names" if changelog_names(changelog, version) else "does not name", version)
    if verdict == "success":
        # GitHub's own checks run after the mirror pushed this commit (owner decision 30 Nov 2026): no tag while they run or are red.
        # gh: None = not required (no public repo configured), else (state, names) with state ok | running | absent | red
        if gh is None or gh[0] == "ok":
            return "tag", version
        if gh[0] == "red":
            return "issue-ghred", "GitHub checks red on the tip: %s" % ", ".join(gh[1])
        return "wait", "GitHub checks %s for v%s" % ("not started: the commit is not on public main yet (the mirror is off or behind)" if gh[0] == "absent" else "still running", version)
    if verdict in ("failure", "error"):
        return "issue-failed", version
    if any(re.match(r"^v%s-rc\.?\d+$" % re.escape(version), t) for t in tip_tags):
        return "wait", "candidate gate for v%s running" % version
    return "rc", version


def github_state(runs, combined):
    """runs: GitHub check runs of a commit; combined: its combined legacy status. -> (state, names of the red ones)"""
    bad, running = [], False
    for r in runs:
        if r.get("status") != "completed":
            running = True
        elif r.get("conclusion") not in ("success", "neutral", "skipped"):
            bad.append(r.get("name", "?"))
    for st in combined.get("statuses", []):
        if st.get("state") in ("failure", "error"):
            bad.append(st.get("context", "?"))
        elif st.get("state") == "pending":
            running = True
    if bad:
        return "red", sorted(set(bad))
    return ("running" if running or not runs else "ok"), []


def github_checks(public, sha, token=None):
    """Public GitHub API without a token (60 requests an hour per address; called only once the internal gate is green, so a few a day). ('absent', []) when the commit is not public."""
    base = os.environ.get("GITHUB_API", "https://api.github.com")
    def get(p):
        rq = urllib.request.Request(base + p, headers={"Accept": "application/vnd.github+json", "User-Agent": "product-pipeline", **({"Authorization": "Bearer " + token} if token else {})})
        try:
            with urllib.request.urlopen(rq, timeout=30) as r:
                return r.status, json.loads(r.read())
        except urllib.error.HTTPError as e:
            return e.code, None
    c, j = get("/repos/%s/commits/%s/check-runs?per_page=100" % (public, sha))
    if c in (404, 422):
        return "absent", []
    if c != 200:
        raise RuntimeError("GitHub API %s" % c)
    c2, st = get("/repos/%s/commits/%s/status" % (public, sha))
    return github_state(j.get("check_runs", []), st or {})


# ---- Forgejo API ------------------------------------------------------------------------------------
class Api:
    def __init__(self, base, token):
        self.base, self.token = base, token

    def call(self, method, path, body=None, raw=False):
        rq = urllib.request.Request(self.base + path, method=method, data=None if body is None else json.dumps(body).encode(),
                                    headers={"Authorization": "token " + self.token, "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(rq, timeout=60) as r:
                t = r.read()
                return r.status, (t.decode() if raw else (json.loads(t) if t else None))
        except urllib.error.HTTPError as e:
            t = e.read()
            try:
                return e.code, json.loads(t)
            except ValueError:
                return e.code, None

    def get(self, path, raw=False):
        c, j = self.call("GET", path, raw=raw)
        if c != 200:
            raise RuntimeError("GET %s -> %s" % (path.split("?")[0], c))
        return j

    def pages(self, path):
        out, n = [], 1
        while True:
            chunk = self.get("%s%slimit=50&page=%d" % (path, "&" if "?" in path else "?", n))
            chunk = chunk if isinstance(chunk, list) else chunk.get("commits", [])
            out += chunk
            if len(chunk) < 50:
                return out
            n += 1

    def file(self, repo, path, ref):
        c, j = self.call("GET", "/repos/%s/contents/%s?ref=%s" % (repo, urllib.parse.quote(path), urllib.parse.quote(ref, safe="")))
        return base64.b64decode(j["content"]).decode(errors="replace") if c == 200 and j and j.get("content") is not None else None


def cmd_security(env):
    api, repo, pr_no = Api(env["API"], env["TOKEN"]), env["REPO"], env["PR"]
    pr = api.get("/repos/%s/pulls/%s" % (repo, pr_no))
    head, base_sha, author = pr["head"]["sha"], pr["base"]["sha"], pr["user"]["login"]
    base_ref = pr["base"]["ref"]
    state, desc = "failure", "check could not run"
    try:
        cfg = json.loads(api.file(repo, ".forgejo/pipeline.json", base_ref) or "{}")
        pats = read_patterns(api.file(repo, cfg.get("paths_file", ".forgejo/security-paths"), base_ref) or "")
        files = api.pages("/repos/%s/pulls/%s/files" % (repo, pr_no))
        names = [n for f in files for n in (f["filename"], f.get("previous_filename")) if n]
        touched = path_hits(names, pats)
        deps = lock_additions(api.get("/repos/%s/pulls/%s.diff" % (repo, pr_no), raw=True))
        for n in sorted({f["filename"] for f in files if MANIFESTS.search(f["filename"]) and f.get("status") != "removed"}):
            old = api.file(repo, n, pr.get("merge_base") or base_sha) or ""
            deps += [d for d in sorted(manifest_deps(api.file(repo, n, head) or "", n) - manifest_deps(old, n))]
        reviews = api.pages("/repos/%s/pulls/%s/reviews" % (repo, pr_no))
        state, desc = evaluate(touched, deps, reviews, head, author, cfg.get("reviewers", []), int(cfg.get("need", 2)))
    except Exception as e:
        desc = "check could not run: %s" % type(e).__name__
    if state == "pending":      # ask the two reviewer seats: the dispatcher wakes a Reviewer for a pull request that asks for it (also for a new dependency, which no path list shows)
        want = [u for u in cfg.get("reviewers", []) if u != author and u not in [(r or {}).get("login") for r in (pr.get("requested_reviewers") or [])]]
        if want:
            api.call("POST", "/repos/%s/pulls/%s/requested_reviewers" % (repo, pr_no), {"reviewers": want})
    c, _ = api.call("POST", "/repos/%s/statuses/%s" % (repo, head), {"context": "security-approvals", "state": state, "description": desc[:140]})
    print("security-approvals", state, desc, "(status post %s)" % c)
    if c != 201 or desc.startswith("check could not run"):
        sys.exit(1)


def label_id(api, repo, name):
    for l in api.pages("/repos/%s/labels" % repo):
        if l["name"] == name:
            return l["id"]
    c, j = api.call("POST", "/repos/%s/labels" % repo, {"name": name, "color": "#0e8a16"})
    return j["id"] if c == 201 else None


def issue_once(api, repo, title, body, labels):
    prefix = title.split(":")[0] + ":" if title.startswith("Release preparation:") else ("GitHub checks red on " + title.split(" ")[4]) if title.startswith("GitHub checks red on ") else None
    for i in api.pages("/repos/%s/issues?state=open&type=issues" % repo):
        if i["title"] == title:
            return
        if prefix and i["title"].startswith(prefix):      # an older preparation issue for a version that is not the next one any more
            api.call("PATCH", "/repos/%s/issues/%d" % (repo, i["number"]), {"state": "closed"})
    ids = [x for x in (label_id(api, repo, l) for l in labels) if x]
    api.call("POST", "/repos/%s/issues" % repo, {"title": title, "body": body + FOOT, "labels": ids})
    print("issue opened:", title)


def cmd_tag(env, major=False):
    api, repo = Api(env["API"], env["TOKEN"]), env["REPO"]
    cfg = json.loads(api.file(repo, ".forgejo/pipeline.json", "main") or "{}")
    gate = cfg.get("gate", GATE_DEFAULT)
    branch = api.get("/repos/%s" % repo)["default_branch"]
    tip = api.get("/repos/%s/branches/%s" % (repo, branch))["commit"]["id"]
    tags = {t["name"]: (t.get("commit") or {}).get("sha") for t in api.pages("/repos/%s/tags" % repo)}
    tip_tags = [n for n, s in tags.items() if s == tip]
    last = last_stable(tags)
    commits = []
    if last:
        cmp_ = api.get("/repos/%s/compare/v%d.%d.%d...%s" % (repo, *last, tip))
        for c in cmp_.get("commits", []):
            if len(c.get("parents") or []) <= 1:
                msg = c["commit"]["message"]
                commits.append((msg.split("\n", 1)[0], msg))
    texts = {p: api.file(repo, p, tip) for p in ("Cargo.toml", "pyproject.toml")}
    changelog = api.file(repo, cfg.get("changelog", "CHANGELOG.md"), tip)
    st = api.get("/repos/%s/commits/%s/statuses?limit=100" % (repo, tip))
    verdict = None
    for s in sorted(st, key=lambda s: s["id"]):
        if s["context"] == gate:
            verdict = s["status"]
    gh = None
    if verdict == "success" and cfg.get("public"):
        gh = github_checks(cfg["public"], tip)
    action, detail = decide(commits, list(tags), tip_tags, manifest_version(texts), changelog, verdict, major, gh)
    print(action, detail, "(tip %s)" % tip[:8])
    if env.get("DRY"):
        return
    if action == "issue-major":
        issue_once(api, repo, "Major release needs the owner", detail + ". The owner runs the workflow release-major.", ["owner"])
    elif action == "issue-prep":
        issue_once(api, repo, "Release preparation: " + detail.split(":")[0], detail + ". Prepare the manifest version and the changelog entry, then merge.", ["agent: go"])
    elif action == "issue-ghred":
        issue_once(api, repo, "GitHub checks red on %s: %s" % (tip[:8], ", ".join(gh[1])[:120]), detail + ". The commit is public; fix it with an internal pull request. No tag is made for a commit with red GitHub checks.", ["agent: go"])
    elif action == "issue-failed":
        issue_once(api, repo, "Candidate gate failed for v%s on %s" % (detail, tip[:8]), "The candidate gate verdict is red for the tip of %s. Find the cause, fix it, merge." % branch, ["agent: go"])
    elif action == "rc":
        n = 1 + max([int(m.group(1)) for t in tags for m in [re.match(r"^v%s-rc\.?(\d+)$" % re.escape(detail), t)] if m] or [0])
        c, j = api.call("POST", "/repos/%s/tags" % repo, {"tag_name": "v%s-rc%d" % (detail, n), "target": tip, "message": "release candidate v%s-rc%d" % (detail, n)})
        print("rc tag v%s-rc%d http %s" % (detail, n, c))
        if c not in (201, 409):
            sys.exit(1)
    elif action == "tag":
        c, j = api.call("POST", "/repos/%s/tags" % repo, {"tag_name": "v" + detail, "target": tip, "message": "release v%s" % detail})
        print("tag v%s http %s" % (detail, c))
        if c not in (201, 409):
            sys.exit(1)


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
