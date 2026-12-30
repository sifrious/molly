import copy
import importlib.util
import unittest
from pathlib import Path
from types import SimpleNamespace

spec = importlib.util.spec_from_file_location(
    "receipt", Path(__file__).with_name("github-actions-receipt.py")
)
receipt = importlib.util.module_from_spec(spec)
spec.loader.exec_module(receipt)


class ReceiptTests(unittest.TestCase):
    def setUp(self):
        self.args = SimpleNamespace(
            repo="sifrious/molly", workflow_id=2, run_id=3, sha="a" * 40,
            workflow_path=".github/workflows/molly-pipeline.yml", workflow_blob="b" * 40,
            check="Pipeline verification", ticket="MME-42", attempt=5,
        )
        self.run = {
            "id": 3, "workflow_id": 2, "head_sha": "a" * 40, "run_attempt": 7,
            "repository": {"full_name": "sifrious/molly"}, "path": self.args.workflow_path,
            "head_repository": {"full_name": "sifrious/molly"},
            "event": "push", "head_branch": "molly-ci/wave-1", "status": "completed",
        }
        self.workflow = {"type": "file", "sha": self.args.workflow_blob}
        self.job = {
            "run_id": 3, "run_attempt": 7, "head_sha": "a" * 40,
            "name": "Pipeline verification", "status": "completed", "conclusion": "success",
        }

    def normalise(self):
        return receipt.normalise(self.args, self.run, [{"jobs": []}, {"jobs": [self.job]}], self.workflow)

    def test_valid_receipt_is_bound_to_ticket_attempt_and_commit(self):
        self.assertEqual(self.normalise(), {"event": {
            "event": "ci", "repo": "sifrious/molly", "sha": "a" * 40,
            "check": "Pipeline verification", "ticket": "MME-42", "attempt": 5,
            "success": True,
        }})

    def test_authoritative_failure_is_not_success(self):
        for status in ("failure", "cancelled", "timed_out"):
            self.job["conclusion"] = status
            self.assertFalse(self.normalise()["event"]["success"])

    def test_refuses_pending_neutral_skipped_or_missing_conclusions(self):
        for status in (None, "neutral", "skipped", "stale"):
            self.job["conclusion"] = status
            with self.assertRaises(receipt.ReceiptError):
                self.normalise()
        self.job["conclusion"] = "success"
        self.run["status"] = "in_progress"
        with self.assertRaises(receipt.ReceiptError):
            self.normalise()

    def test_exact_run_and_job_identity(self):
        mutated = [
            (self.run, "id", 4), (self.run, "workflow_id", 99),
            (self.run, "path", ".github/workflows/other.yml"),
            (self.workflow, "sha", "c" * 40), (self.workflow, "type", "dir"),
            (self.run, "repository", {"full_name": "other/molly"}),
            (self.run, "head_repository", {"full_name": "other/molly"}),
            (self.run, "event", "pull_request_target"),
            (self.run, "head_branch", "main"),
            (self.run, "head_sha", "b" * 40),
            (self.job, "run_id", 99), (self.job, "run_attempt", 6),
            (self.job, "name", "Pipeline verification / fake"),
            (self.job, "head_sha", "b" * 40), (self.job, "status", "queued"),
        ]
        for obj, key, wrong in mutated:
            with self.subTest(key=key):
                original = obj[key]
                obj[key] = wrong
                with self.assertRaises(receipt.ReceiptError):
                    self.normalise()
                obj[key] = original

    def test_duplicate_jobs_across_pages_are_ambiguous(self):
        with self.assertRaises(receipt.ReceiptError):
            receipt.normalise(self.args, self.run, [
                {"jobs": [self.job]}, {"jobs": [copy.deepcopy(self.job)]},
            ], self.workflow)


if __name__ == "__main__":
    unittest.main()
