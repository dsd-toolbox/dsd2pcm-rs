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

    def test_lock_diff_with_an_empty_line(self):
        diff = 'diff --git a/Cargo.lock b/Cargo.lock\n--- a/Cargo.lock\n+++ b/Cargo.lock\n\n+name = "x"\n'
        self.assertEqual(pl.lock_additions(diff), ["x"])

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
            with self.assertRaises(SystemExit) as e:
                pl.cmd_security({"API": "", "TOKEN": "", "REPO": "o/r", "PR": "1"})
        finally:
            pl.Api = real
        self.assertEqual(e.exception.code, 1)
        status = [b for m, p, b in posts if p == f"/repos/o/r/statuses/{HEAD}"]
        self.assertEqual(len(status), 1)
        self.assertEqual(status[0]["state"], "failure")
        self.assertTrue(status[0]["description"].startswith("check could not run: IndexError"))


if __name__ == "__main__":
    unittest.main()
