"""Product pipeline steps that run on the internal Git server (docs/pipeline-products.md). Standard library only.

  pipeline.py security   a pull request: post the commit status `security-approvals` on its head
  pipeline.py tag        main: tag by rule (release candidate tag, wait for the candidate gate, final tag)
  pipeline.py major      same as tag for the next major version; the workflow lets only the owner run it

Environment: TOKEN (status/issue/tag rights), API (http://host/api/v1), REPO (owner/name), PR (security), ACTOR (major).
Config on the base branch: .forgejo/pipeline.json
{"reviewers":[..],"need":2,"paths_file":".forgejo/security-paths","gate":"candidate-gate / verdict",
"verdict_account":"gate-verdict"}.
The gate verdict counts only when the account `verdict_account` posted it (not a job's own token).
Everything is read through the API; no code of a pull request is run."""
import base64
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

FOOT = "\n\n(pipeline step, no agent involved)"
GATE_DEFAULT = "candidate-gate / verdict"
VERDICT_ACCOUNT_DEFAULT = "gate-verdict"
STABLE = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")


# ---- paths --------------------------------------------------------------------------------------
def glob_re(p):
    p = p.strip()
    if p.endswith("/"):
        p += "**"
    out, i = "", 0
    while i < len(p):
        if p.startswith("**/", i):
            out += "(?:.*/)?"
            i += 3
        elif p.startswith("**", i):
            out += ".*"
            i += 2
        elif p[i] == "*":
            out += "[^/]*"
            i += 1
        elif p[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(p[i])
            i += 1
    return re.compile("^" + out + "$")


def read_patterns(text):
    lines = [line.split("#", 1)[0] for line in text.splitlines()]
    return [glob_re(line) for line in lines if line.strip()]


def path_hits(files, patterns):
    return sorted({f for f in files if any(p.match(f) for p in patterns)})


# ---- new dependency detector ----------------------------------------------------------------------
LOCK_NAMES = re.compile(
    r"(^|/)(Cargo\.lock|poetry\.lock|uv\.lock|Pipfile\.lock|[^/]*requirements[^/]*\.(txt|in)|[^/]*\.lock)$|(^|/)locks/")
MANIFESTS = re.compile(r"(^|/)(Cargo\.toml|pyproject\.toml)$")
NOT_DEPS = {"classifiers", "keywords", "authors", "maintainers", "license-files", "requires-python", "readme",
            "description", "urls", "scripts", "gui-scripts", "entry-points"}


def lock_additions(diff):
    """New package names or package sources in the lock files of a unified diff. Version changes do not count."""
    add, rem, cur = set(), set(), None
    for line in diff.splitlines():
        if line.startswith("diff --git "):
            cur = line.split(" b/", 1)[-1]
            continue
        if cur is None or not LOCK_NAMES.search(cur) or line.startswith(("+++", "---")) or line[:1] not in ("+", "-"):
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
                            out.add(f"source:{mm.group(1)}:{sm.group(1)}")
            elif re.match(r".*dependencies\.[^.\s]+$", sec):
                for k in ("git", "registry"):
                    sm = re.match(rf'^{k}\s*=\s*"([^"]+)"', s)
                    if sm:
                        out.add(f"source:{sec.rsplit('.', 1)[-1]}:{sm.group(1)}")
            continue
        # pyproject
        mm = re.match(r"^([A-Za-z0-9_\-]+)\s*=\s*\[", s)
        if mm:
            key = mm.group(1)
        elif re.match(r"^[A-Za-z0-9_\-\"]+\s*=", s):
            key = None
        is_dep_array = (sec in ("project", "build-system", "dependency-groups")
                        or sec.startswith(("project.optional-dependencies", "dependency-groups")))
        if (key and key not in NOT_DEPS and is_dep_array and (sec != "project" or key == "dependencies")
                and (sec != "build-system" or key == "requires")):
            for q in re.findall(r'"([^"]+)"', s):
                dm = re.match(r"^([A-Za-z0-9][A-Za-z0-9_.\-]*)\s*(\[[^\]]*\])?\s*(?:[<>=!~;@ ,(]|$)", q)
                if dm and (q == s.strip('",') or s.startswith('"') or "= [" in s or "=[" in s):
                    out.add(dm.group(1).lower().replace("_", "-"))
                    um = re.search(r"@\s*(\S+)", q)
                    if um:
                        out.add(f"source:{dm.group(1).lower()}:{um.group(1)}")
        if (s.endswith("]") and not s.startswith('"') and "= [" not in s) or s == "]":
            key = None
    return out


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
    return sorted(u for u, r in latest.items()
                  if r["state"] == "APPROVED" and u in reviewers and u != author and r.get("commit_id") == head)


def evaluate(touched, deps, reviews, head, author, reviewers, need):
    """-> (state, description)"""
    latest = latest_reviews(reviews)
    blocking = sorted(u for u, r in latest.items() if r["state"] == "REQUEST_CHANGES" and u in reviewers)
    ok = approvers(latest, head, author, reviewers)
    why = []
    if touched:
        why.append(f"security path {touched[0]}")
    if deps:
        why.append(f"new dependency {deps[0]}")
    if not why:
        return "success", "no security path touched, no new dependency"
    if blocking:
        return "failure", "changes requested by " + ", ".join(blocking)
    text = f"{'; '.join(why)}: {len(ok)}/{need} approvals on {head[:7]}"
    if len(ok) >= need:
        return "success", f"{text} ({', '.join(ok)})"
    return "pending", text


# ---- release rule ---------------------------------------------------------------------------------
def classify(commits):
    """commits: [(subject, body)] -> 'breaking' | 'minor' | 'patch' | None"""
    kinds = set()
    for subj, body in commits:
        m = re.match(r"^(\w+)(\([^)]*\))?(!)?:\s", subj)
        if (m and m.group(3)) or re.search(r"^BREAKING[ -]CHANGE:", body, re.MULTILINE):
            return "breaking"
        if m and m.group(1) == "feat":
            kinds.add("minor")
        elif m and m.group(1) == "fix":
            kinds.add("patch")
    return "minor" if "minor" in kinds else "patch" if "patch" in kinds else None


def dotted(version):
    return ".".join(str(x) for x in version)


def bump(last, kind):
    a, b, c = last
    return {"minor": (a, b + 1, 0), "patch": (a, b, c + 1), "major": (a + 1, 0, 0)}[kind]


def last_stable(tags):
    found = [tuple(int(x) for x in m.groups()) for t in tags if (m := STABLE.match(t))]
    return max(found) if found else None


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
    return bool(text) and re.search(rf"^#{{1,3}}\s*\[?v?{re.escape(version)}\]?(\s|$)", text, re.MULTILINE) is not None


def decide(commits, tags, tip_tags, manifest, changelog, verdict, major_forced=False, gh=None):
    """-> (action, detail).
    action: none | issue-major | issue-prep | rc | wait | issue-ghred | issue-failed | tag. detail = version or text."""
    if any(STABLE.match(t) for t in tip_tags):
        return "none", "the tip already carries a release tag"
    last = last_stable(tags)
    if last is None:
        return "none", "no stable tag yet: the first tag is made by hand"
    nxt = f"{last[0] + 1}.0.0"
    # only the owner's workflow creates this rc tag
    owner_started = any(re.match(rf"^v{re.escape(nxt)}-rc\.?\d+$", t) for t in tip_tags)
    kind = "major" if (major_forced or owner_started) else classify(commits)
    if kind is None:
        return "none", f"no feat or fix commit since v{dotted(last)}"
    if kind == "breaking":
        return "issue-major", f"breaking change since v{dotted(last)}: the owner starts the major release"
    version = dotted(bump(last, kind))
    if manifest != version or not changelog_names(changelog, version):
        has = "names" if changelog_names(changelog, version) else "does not name"
        return "issue-prep", f"release v{version}: the manifest says {manifest} and CHANGELOG {has} v{version}"
    if verdict == "success":
        # GitHub's own checks run after the mirror pushed this commit (owner decision 30 Nov 2026):
        # no tag while they run or are red.
        # gh: None = not required (no public repo configured), else (state, names), state ok | running | absent | red
        if gh is None or gh[0] == "ok":
            return "tag", version
        if gh[0] == "red":
            return "issue-ghred", f"GitHub checks red on the tip: {', '.join(gh[1])}"
        late = ("not started: the commit is not on public main yet (the mirror is off or behind)"
                if gh[0] == "absent" else "still running")
        return "wait", f"GitHub checks {late} for v{version}"
    if verdict in ("failure", "error"):
        return "issue-failed", version
    if any(re.match(rf"^v{re.escape(version)}-rc\.?\d+$", t) for t in tip_tags):
        return "wait", f"candidate gate for v{version} running"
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


def github_from_status(statuses):
    """The mirror (venus, with the GitHub App's token) reads GitHub's check runs of the commit it pushed and posts the
    commit status `github-checks` here (the lab's runners share one address and the unauthenticated GitHub limit is
    60 an hour for all of it). -> (state, names)"""
    cur = None
    for s in sorted(statuses, key=lambda x: x["id"]):
        if s["context"] == "github-checks":
            cur = s
    if cur is None:
        return "absent", []
    d = {"success": "ok", "pending": "running"}.get(cur["status"], "red")
    if d != "red":
        return d, []
    return d, [x.strip() for x in cur.get("description", "").split(":", 1)[-1].split(",") if x.strip()]


# ---- Forgejo API ------------------------------------------------------------------------------------
class Api:
    def __init__(self, base, token):
        self.base, self.token = base, token

    def call(self, method, path, body=None, raw=False):
        data = None if body is None else json.dumps(body).encode()
        headers = {"Authorization": "token " + self.token, "Content-Type": "application/json"}
        rq = urllib.request.Request(self.base + path, method=method, data=data, headers=headers)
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
            raise RuntimeError(f"GET {path.split('?')[0]} -> {c}")
        return j

    def pages(self, path):
        out, n = [], 1
        while True:
            chunk = self.get(f"{path}{'&' if '?' in path else '?'}limit=50&page={n}")
            chunk = chunk if isinstance(chunk, list) else chunk.get("commits", [])
            out += chunk
            if len(chunk) < 50:
                return out
            n += 1

    def file(self, repo, path, ref):
        q = urllib.parse.quote
        c, j = self.call("GET", f"/repos/{repo}/contents/{q(path)}?ref={q(ref, safe='')}")
        if c == 200 and j and j.get("content") is not None:
            return base64.b64decode(j["content"]).decode(errors="replace")
        return None


def cmd_security(env):
    api, repo, pr_no = Api(env["API"], env["TOKEN"]), env["REPO"], env["PR"]
    pr = api.get(f"/repos/{repo}/pulls/{pr_no}")
    head, base_sha, author = pr["head"]["sha"], pr["base"]["sha"], pr["user"]["login"]
    base_ref = pr["base"]["ref"]
    state, desc, cfg, reviews = "failure", "check could not run", {}, []
    try:
        cfg = json.loads(api.file(repo, ".forgejo/pipeline.json", base_ref) or "{}")
        pats = read_patterns(api.file(repo, cfg.get("paths_file", ".forgejo/security-paths"), base_ref) or "")
        files = api.pages(f"/repos/{repo}/pulls/{pr_no}/files")
        names = [n for f in files for n in (f["filename"], f.get("previous_filename")) if n]
        touched = path_hits(names, pats)
        deps = lock_additions(api.get(f"/repos/{repo}/pulls/{pr_no}.diff", raw=True))
        manifests = {f["filename"] for f in files if MANIFESTS.search(f["filename"]) and f.get("status") != "removed"}
        for n in sorted(manifests):
            old = api.file(repo, n, pr.get("merge_base") or base_sha) or ""
            deps += sorted(manifest_deps(api.file(repo, n, head) or "", n) - manifest_deps(old, n))
        reviews = api.pages(f"/repos/{repo}/pulls/{pr_no}/reviews")
        state, desc = evaluate(touched, deps, reviews, head, author, cfg.get("reviewers", []), int(cfg.get("need", 2)))
    # Any failure posts a red status (never a pass, never no status): a crash must not leave an old green.
    except Exception as e:  # noqa: BLE001
        desc = f"check could not run: {type(e).__name__}"
    if state == "pending":
        # Ask the reviewer seats: the dispatcher wakes a Reviewer for a pull request that asks for it (also for a new
        # dependency, which no path list shows). Not those who asked already, and not those who approved this head:
        # a submitted review clears the request and runs this step again.
        asked = [(r or {}).get("login") for r in (pr.get("requested_reviewers") or [])]
        done = approvers(latest_reviews(reviews), head, author, cfg.get("reviewers", []))
        want = [u for u in cfg.get("reviewers", []) if u != author and u not in asked and u not in done]
        if want:
            try:  # a failed request must never stop the status post below
                # its own name for the answer: `c` is the answer of the status post and decides the exit code below. With one name for both, a 422 here
                # ("already requested") failed the job, and the red `(pull_request)` check outlived the approval.
                rc, _ = api.call("POST", f"/repos/{repo}/pulls/{pr_no}/requested_reviewers", {"reviewers": want})
                print("reviewers requested:", ", ".join(want), f"(http {rc})")
            except Exception as e:  # noqa: BLE001
                print("reviewer request failed:", type(e).__name__)
    c, _ = api.call("POST", f"/repos/{repo}/statuses/{head}",
                    {"context": "security-approvals", "state": state, "description": desc[:140]})
    print("security-approvals", state, desc, f"(status post {c})")
    if c != 201 or desc.startswith("check could not run"):
        sys.exit(1)


def label_id(api, repo, name):
    for label in api.pages(f"/repos/{repo}/labels"):
        if label["name"] == name:
            return label["id"]
    c, j = api.call("POST", f"/repos/{repo}/labels", {"name": name, "color": "#0e8a16"})
    return j["id"] if c == 201 else None


def issue_once(api, repo, title, body, labels):
    prefix = None
    if title.startswith("Release preparation:"):
        prefix = "Release preparation:"
    elif title.startswith("GitHub checks red on "):
        prefix = "GitHub checks red on " + title.split(" ")[4]
    for i in api.pages(f"/repos/{repo}/issues?state=open&type=issues"):
        if i["title"] == title:
            return
        if prefix and i["title"].startswith(prefix):    # an older issue for another version or commit
            api.call("PATCH", f"/repos/{repo}/issues/{i['number']}", {"state": "closed"})
    ids = [x for x in (label_id(api, repo, name) for name in labels) if x]
    api.call("POST", f"/repos/{repo}/issues", {"title": title, "body": body + FOOT, "labels": ids})
    print("issue opened:", title)


def gate_verdict(statuses, gate, account):
    """The newest status named `gate` that `account` posted, or None. Statuses by anyone else are ignored."""
    verdict = None
    for s in sorted(statuses, key=lambda s: s["id"]):
        if s["context"] == gate and ((s.get("creator") or {}).get("login") == account):
            verdict = s["status"]
    return verdict


def cmd_tag(env, major=False):
    api, repo = Api(env["API"], env["TOKEN"]), env["REPO"]
    branch = api.get(f"/repos/{repo}")["default_branch"]
    cfg = json.loads(api.file(repo, ".forgejo/pipeline.json", branch) or "{}")
    gate = cfg.get("gate", GATE_DEFAULT)
    tip = api.get(f"/repos/{repo}/branches/{branch}")["commit"]["id"]
    tags = {t["name"]: (t.get("commit") or {}).get("sha") for t in api.pages(f"/repos/{repo}/tags")}
    tip_tags = [n for n, s in tags.items() if s == tip]
    last = last_stable(tags)
    commits = []
    if last:
        cmp_ = api.get(f"/repos/{repo}/compare/v{dotted(last)}...{tip}")
        for c in cmp_.get("commits", []):
            if len(c.get("parents") or []) <= 1:
                msg = c["commit"]["message"]
                commits.append((msg.split("\n", 1)[0], msg))
    texts = {p: api.file(repo, p, tip) for p in ("Cargo.toml", "pyproject.toml")}
    changelog = api.file(repo, cfg.get("changelog", "CHANGELOG.md"), tip)
    st = api.get(f"/repos/{repo}/commits/{tip}/statuses?limit=100")
    verdict = gate_verdict(st, gate, cfg.get("verdict_account", VERDICT_ACCOUNT_DEFAULT))
    gh = github_from_status(st) if cfg.get("public") else None
    action, detail = decide(commits, list(tags), tip_tags, manifest_version(texts), changelog, verdict, major, gh)
    print(action, detail, f"(tip {tip[:8]})")
    if env.get("DRY"):
        return
    if action == "issue-major":
        issue_once(api, repo, "Major release needs the owner",
                   detail + ". The owner runs the workflow release-major.", ["owner"])
    elif action == "issue-prep":
        issue_once(api, repo, "Release preparation: " + detail.split(":")[0],
                   detail + ". Prepare the manifest version and the changelog entry, then merge.", ["agent: go"])
    elif action == "issue-ghred":
        issue_once(api, repo, f"GitHub checks red on {tip[:8]}: {', '.join(gh[1])[:120]}",
                   detail + ". The commit is public; fix it with an internal pull request. "
                   "No tag is made for a commit with red GitHub checks.", ["agent: go"])
    elif action == "issue-failed":
        issue_once(api, repo, f"Candidate gate failed for v{detail} on {tip[:8]}",
                   f"The candidate gate verdict is red for the tip of {branch}. Find the cause, fix it, merge.",
                   ["agent: go"])
    elif action == "rc":
        found = [int(m.group(1)) for t in tags for m in [re.match(rf"^v{re.escape(detail)}-rc\.?(\d+)$", t)] if m]
        n = 1 + max(found or [0])
        c, _ = api.call("POST", f"/repos/{repo}/tags",
                        {"tag_name": f"v{detail}-rc{n}", "target": tip,
                         "message": f"release candidate v{detail}-rc{n}"})
        print(f"rc tag v{detail}-rc{n} http {c}")
        if c not in (201, 409):
            sys.exit(1)
    elif action == "tag":
        c, _ = api.call("POST", f"/repos/{repo}/tags",
                        {"tag_name": "v" + detail, "target": tip, "message": f"release v{detail}"})
        print(f"tag v{detail} http {c}")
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
