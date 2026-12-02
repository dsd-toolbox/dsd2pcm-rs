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


if __name__ == "__main__":
    unittest.main()
