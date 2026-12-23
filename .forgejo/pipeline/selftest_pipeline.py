"""Checks of pipeline.py that need no server: python3 -I -B .forgejo/pipeline/selftest_pipeline.py"""
import importlib.util
import pathlib
import unittest

spec = importlib.util.spec_from_file_location("pipeline", pathlib.Path(__file__).with_name("pipeline.py"))
pl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pl)

HEAD, OLD = "a" * 40, "b" * 40


def review(user, state, commit):
    return {"user": {"login": user}, "state": state, "commit_id": commit}


def want(reviews, reviewers=("a", "b"), author="c", asked=()):
    done = pl.approvers(pl.latest_reviews(reviews), HEAD, author, list(reviewers))
    return [u for u in reviewers if u != author and u not in asked and u not in done]


class Selftest(unittest.TestCase):
    def test_approved_reviewer_is_not_asked_again(self):
        self.assertEqual(want([review("a", "APPROVED", HEAD)]), ["b"])

    def test_stale_approval_is_asked_again(self):
        self.assertEqual(want([review("a", "APPROVED", OLD)]), ["a", "b"])

    def test_change_request_is_asked_again(self):
        self.assertEqual(want([review("a", "REQUEST_CHANGES", HEAD)]), ["a", "b"])

    def test_dismissed_approval_is_asked_again(self):
        self.assertEqual(want([dict(review("a", "APPROVED", HEAD), dismissed=True)]), ["a", "b"])

    def test_evaluate_counts_the_same_approvals(self):
        state, _ = pl.evaluate(["x"], [], [review("a", "APPROVED", HEAD)], HEAD, "c", ["a", "b"], 2)
        self.assertEqual(state, "pending")
        both = [review("a", "APPROVED", HEAD), review("b", "APPROVED", HEAD)]
        state, _ = pl.evaluate(["x"], [], both, HEAD, "c", ["a", "b"], 2)
        self.assertEqual(state, "success")

    def test_verdict_counts_only_from_the_verdict_account(self):
        def st(i, who, state, ctx="candidate-gate / verdict"):
            return {"id": i, "context": ctx, "status": state, "creator": {"login": who}}
        gate, acct = "candidate-gate / verdict", "gate-verdict"
        self.assertIsNone(pl.gate_verdict([st(1, "gitea-actions", "success")], gate, acct))
        self.assertIsNone(pl.gate_verdict([{"id": 1, "context": gate, "status": "success"}], gate, acct))
        mixed = [st(1, acct, "failure"), st(2, "gitea-actions", "success")]
        self.assertEqual(pl.gate_verdict(mixed, gate, acct), "failure")
        self.assertEqual(pl.gate_verdict([st(2, acct, "success"), st(1, acct, "failure")], gate, acct), "success")
        self.assertIsNone(pl.gate_verdict([st(1, acct, "success", "other")], gate, acct))

    def test_github_from_status(self):
        def st(i, state, desc="", who=pl.MIRROR_ACCOUNT_DEFAULT):
            return {"id": i, "context": "github-checks", "status": state, "description": desc, "creator": {"login": who}}
        self.assertEqual(pl.github_from_status([]), ("absent", []))
        self.assertEqual(pl.github_from_status([st(1, "pending")]), ("running", []))
        self.assertEqual(pl.github_from_status([st(1, "success")]), ("ok", []))
        self.assertEqual(pl.github_from_status([st(1, "failure", "red: a, b")]), ("red", ["a", "b"]))
        self.assertEqual(pl.github_from_status([st(2, "success"), st(1, "failure", "red: a")]), ("ok", []))
        mixed = [st(1, "success"), st(2, "failure", "red: a", "other")]
        self.assertEqual(pl.github_from_status(mixed, pl.MIRROR_ACCOUNT_DEFAULT), ("ok", []))
        self.assertEqual(pl.github_from_status(mixed, "nobody"), ("absent", [pl.MIRROR_ACCOUNT_DEFAULT, "other"]))

    def test_decide_with_each_github_state(self):
        args = ([("feat: x", "feat: x")], ["v1.0.0"], [], "1.1.0", "## 1.1.0\n", "success")
        self.assertEqual(pl.decide(*args)[0], "tag")
        self.assertEqual(pl.decide(*args, gh=("ok", []))[0], "tag")
        self.assertEqual(pl.decide(*args, gh=("running", []))[0], "wait")
        self.assertEqual(pl.decide(*args, gh=("absent", []))[0], "wait")
        self.assertEqual(pl.decide(*args, gh=("red", ["x"]))[0], "issue-ghred")

    def test_lock_diff_with_an_empty_line(self):
        diff = 'diff --git a/Cargo.lock b/Cargo.lock\n--- a/Cargo.lock\n+++ b/Cargo.lock\n\n+name = "x"\n'
        self.assertEqual(pl.lock_additions(diff), ["x"])

    def test_lock_additions_counts_new_names_and_sources_only(self):
        def lock(path, *lines):
            return f"diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n" + "\n".join(lines) + "\n"

        # a version change of a known package is not an addition
        bump = lock("Cargo.lock", ' name = "a"', '-version = "1.0.0"', '+version = "1.0.1"')
        self.assertEqual(pl.lock_additions(bump), [])
        # new package and new source are reported, sorted; a removed name is not
        new = lock("Cargo.lock", '+name = "zed"', '+source = "git+https://example.org/z"', '+name = "abc"', '-name = "gone"')
        self.assertEqual(pl.lock_additions(new), ["abc", "source:git+https://example.org/z", "zed"])
        # a name that moves inside the diff (removed and added) is not new
        moved = lock("Cargo.lock", '-name = "a"', '+name = "a"')
        self.assertEqual(pl.lock_additions(moved), [])
        # pinned requirements: names are normalised; extras and index options count
        req = lock("requirements.txt", "+My_Pkg[extra]==1.0", "+--extra-index-url https://idx.example/simple", "-old==1")
        self.assertEqual(pl.lock_additions(req), ["my-pkg", "source:https://idx.example/simple"])
        # lines of files that are not lock files, and the +++/--- headers, are ignored
        other = lock("src/lib.rs", '+name = "x"')
        self.assertEqual(pl.lock_additions(other), [])
        self.assertEqual(pl.lock_additions(""), [])

    def test_security_check_that_crashes_posts_red(self):
        posts = []

        class CrashingApi:
            def __init__(self, base, token):
                pass

            def get(self, path, raw=False):
                if path.endswith(".diff"):
                    raise IndexError("any exception, not only the listed ones")
                return {"head": {"sha": HEAD}, "base": {"sha": OLD, "ref": "main"}, "user": {"login": "c"}}

            def file(self, repo, path, ref):
                return None

            def pages(self, path):
                return []

            def call(self, method, path, body=None, raw=False):
                posts.append((method, path, body))
                return 201, {}

        real, pl.Api = pl.Api, CrashingApi
        try:
            pl.cmd_security({"API": "", "TOKEN": "", "REPO": "o/r", "PR": "1"})    # the job stays green: the status carries the verdict
        finally:
            pl.Api = real
        status = [b for m, p, b in posts if p == f"/repos/o/r/statuses/{HEAD}" and b["context"] == "security-approvals"]
        self.assertEqual(len(status), 1)
        self.assertEqual(status[0]["state"], "failure")
        self.assertTrue(status[0]["description"].startswith("check could not run: IndexError"))

    def _pending_run(self, reviewer_code, status_code):
        """cmd_security on a head that needs approvals (a new package); returns (exit code or None, status posts)."""
        calls = []
        diff = 'diff --git a/Cargo.lock b/Cargo.lock\n--- a/Cargo.lock\n+++ b/Cargo.lock\n+name = "x"\n'

        class FakeApi:
            def __init__(self, base, token):
                pass

            def get(self, path, raw=False):
                if path.endswith(".diff"):
                    return diff
                return {"head": {"sha": HEAD}, "base": {"sha": OLD, "ref": "main"}, "user": {"login": "c"},
                        "requested_reviewers": []}

            def file(self, repo, path, ref):
                return '{"reviewers": ["a", "b"], "need": 2}' if path.endswith("pipeline.json") else None

            def pages(self, path):
                if path.endswith("/files"):
                    return [{"filename": "Cargo.lock", "status": "modified"}]
                return []

            def call(self, method, path, body=None, raw=False):
                calls.append((path, body))
                return (reviewer_code, {}) if path.endswith("/requested_reviewers") else (status_code, {})

        real, pl.Api = pl.Api, FakeApi
        code = None
        try:
            try:
                pl.cmd_security({"API": "", "TOKEN": "", "REPO": "o/r", "PR": "1"})
            except SystemExit as e:
                code = e.code
        finally:
            pl.Api = real
        return code, [b for p, b in calls if p == f"/repos/o/r/statuses/{HEAD}" and b["context"] == "security-approvals"]

    def test_refused_reviewer_request_does_not_fail_the_job(self):
        code, status = self._pending_run(422, 201)
        self.assertIsNone(code)
        self.assertEqual(len(status), 1)
        self.assertEqual(status[0]["state"], "pending")

    def test_refused_status_post_fails_the_job(self):
        code, status = self._pending_run(201, 500)
        self.assertEqual(code, 1)
        self.assertEqual(status[0]["state"], "pending")


if __name__ == "__main__":
    unittest.main()

