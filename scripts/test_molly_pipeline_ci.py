import importlib.util
from pathlib import Path
from types import SimpleNamespace
import unittest

spec = importlib.util.spec_from_file_location(
    "pipeline_ci", Path(__file__).with_name("molly-pipeline-ci.py")
)
ci = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci)


class HandoffTests(unittest.TestCase):
    def setUp(self):
        self.args = SimpleNamespace(
            lane="implementation", ticket="MME-42", attempt=2,
            repo="owner/repo", sha="a" * 40, workflow_id=71,
            workflow_blob="b" * 40, operation="verify",
        )
        self.branch = ci.branch_for(self.args)
        self.remote_sha = self.args.sha
        self.workflow_blob = self.args.workflow_blob
        self.run = {
            "id": 21, "workflow_id": 71, "path": ci.WORKFLOW_PATH, "event": "push",
            "repository": {"full_name": "owner/repo"}, "head_repository": {"full_name": "owner/repo"},
            "head_sha": self.args.sha, "head_branch": self.branch,
            "run_attempt": 4, "status": "completed",
        }
        self.jobs = [self.job(check) for check in ci.CHECKS["implementation"]]
        self.events = []
        self.run_reads = 0
        self.run_count = 1
        self.rerun = False

    def job(self, check):
        return {"name": check, "head_sha": self.args.sha, "run_id": 21,
                "run_attempt": 4, "status": "completed", "conclusion": "success"}

    def api(self, path, paginate=False):
        if "/git/ref/heads/" in path:
            return {"ref": f"refs/heads/{self.branch}", "object": {"sha": self.remote_sha, "type": "commit"}}
        if "/actions/workflows/" in path:
            return {"total_count": self.run_count, "workflow_runs": [{"id": 21}]}
        if "/attempts/" in path and paginate:
            return [{"jobs": self.jobs}]
        if "/actions/runs/" in path:
            self.run_reads += 1
            return self.run | ({"run_attempt": 5} if self.rerun and self.run_reads == 2 else {})
        if "/contents/.github/workflows/" in path:
            return {"type": "file", "sha": self.workflow_blob}
        self.fail(path)

    def accept(self, args, event):
        self.events.append(event)
        return {"changed": True, "claim": None}

    def handoff(self):
        return ci.handoff(self.args, self.api, self.accept)

    def test_pushed_receipt_records_confirmed_exact_commit_without_waiting_for_ci(self):
        self.args.operation = "record-push"
        self.handoff()
        self.assertEqual(self.events, [{"event": "pushed", "ticket": "MME-42",
                                       "attempt": 2, "repo": "owner/repo", "sha": "a" * 40}])
        self.assertEqual(self.run_reads, 0)

    def test_collects_both_implementation_checks_before_accepting(self):
        self.handoff()
        self.assertEqual(self.events, [{
            "event": "ci_batch", "attempt": 2, "ticket": "MME-42", "repo": "owner/repo",
            "sha": "a" * 40, "checks": {"Molly PHP unit": True, "Molly Rust core": True},
            "run_id": 21, "run_attempt": 4,
        }])

    def test_unfinished_partial_or_ambiguous_integration_cannot_mutate_coordinator(self):
        self.jobs = self.jobs[:1]
        with self.assertRaises(ci.actions.ReceiptError):
            self.handoff()
        self.assertFalse(self.events)
        self.jobs = [self.job(check) for check in ci.CHECKS["implementation"]]
        self.run_count = 2
        with self.assertRaises(ci.actions.ReceiptError):
            self.handoff()
        self.assertFalse(self.events)

    def test_failed_attempt_stays_isolated_and_accepts_no_partial_success(self):
        self.jobs[-1]["conclusion"] = "failure"
        self.handoff()
        self.assertEqual(len(self.events), 1)
        self.assertEqual(self.events[0]["checks"], {"Molly PHP unit": True, "Molly Rust core": False})

    def test_docs_lane_cannot_claim_implementation_jobs(self):
        self.args.lane = "docs"
        self.branch = self.run["head_branch"] = ci.branch_for(self.args)
        with self.assertRaises(ci.actions.ReceiptError):
            self.handoff()
        self.jobs = [self.job("Molly docs only")]
        self.handoff()
        self.assertEqual(len(self.events), 1)
        self.assertEqual(self.events[0]["checks"], {"Molly docs only": True})

    def test_stale_retry_run_stale_branch_or_unapproved_workflow_do_not_emit(self):
        self.rerun = True
        with self.assertRaises(ci.actions.ReceiptError):
            self.handoff()
        self.rerun = False
        self.workflow_blob = "c" * 40
        with self.assertRaises(ci.actions.ReceiptError):
            self.handoff()
        self.workflow_blob = self.args.workflow_blob
        self.remote_sha = "d" * 40
        with self.assertRaises(ci.actions.ReceiptError):
            self.handoff()
        self.assertFalse(self.events)
