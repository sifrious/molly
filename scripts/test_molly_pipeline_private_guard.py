import types
"""Structural admission checks; never defines or simulates an operator policy."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "build_adapter", Path(__file__).with_name("molly-pipeline-build.py")
)
adapter = importlib.util.module_from_spec(spec)
spec.loader.exec_module(adapter)


class PrivateAdmissionTests(unittest.TestCase):
    def test_missing_private_loop_cannot_start_runner(self):
        lease = {"spec": {"ticket": "A", "repo": "owner/repo", "writes": ["src/a.rs"]}, "attempt": 1}
        manifest = {"A": {"repo": "owner/repo", "task": "unused", "workflow": "unused", "pins": {}}}
        with TemporaryDirectory() as directory, patch.object(adapter, "command") as runner:
            with self.assertRaises(adapter.Refusal):
                adapter.build(SimpleNamespace(packet_policy="private"), manifest, lease, Path(directory))
        runner.assert_not_called()

    def test_wrong_private_loop_digest_does_not_forward(self):
        lease = {"spec": {"ticket": "A", "repo": "owner/repo", "writes": ["src/a.rs"]}, "attempt": 1}
        with TemporaryDirectory() as directory:
            task = Path(directory) / "task.json"
            workflow = Path(directory) / "workflow.json"
            loop = Path(directory) / "loop.json"
            for path in (task, workflow, loop):
                path.write_text("{}")
            loop.chmod(0o600)
            manifest = {"A": {
                "repo": "owner/repo", "task": str(task), "workflow": str(workflow), "loop": str(loop),
                "pins": {"task": "test", "workflow": "test", "loop": "0" * 64},
            }}
            pinned = ({"authorized_files": ["src/a.rs"]}, Path(directory), "0" * 40,
                      {"task": "test", "workflow": "test"})
            with patch.object(adapter, "packet", return_value=pinned), patch.object(adapter, "command") as runner:
                with self.assertRaises(adapter.Refusal):
                    adapter.build(SimpleNamespace(packet_policy="private"), manifest, lease, Path(directory))
                with self.assertRaises(adapter.Refusal):
                    adapter.frozen_packet(manifest, lease, "ordinary")
            runner.assert_not_called()

    def test_pin_cli_refuses_envelopes_visible_to_others_and_hardlinks(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            project = root / "project"
            subprocess.run(["git", "init", "-q", str(project)], check=True)
            subprocess.run(["git", "-C", str(project), "-c", "user.name=Fixture", "-c",
                            "user.email=fixture@localhost", "commit", "-qm", "base", "--allow-empty"], check=True)
            rev = subprocess.check_output(["git", "-C", str(project), "rev-parse", "HEAD"], text=True).strip()
            task = root / "task.json"
            workflow = root / "workflow.yml"
            loop = root / "loop.json"
            task.write_text(json.dumps({"revision": rev, "repo": "project"}))
            workflow.write_text("{}")
            loop.write_text("{}")
            cmd = [sys.executable, str(Path(__file__).with_name("molly-pipeline-build.py")),
                   "pin", "--ticket", "A", "--repo", "owner/repo", "--task", str(task),
                   "--workflow", str(workflow), "--loop", str(loop)]
            loop.chmod(0o644)
            exposed = subprocess.run(cmd, capture_output=True)
            self.assertNotEqual(exposed.returncode, 0)
            self.assertEqual(exposed.stdout, b"")
            loop.chmod(0o600)
            alias = root / "alias.json"
            os.link(loop, alias)
            linked = subprocess.run(cmd, capture_output=True)
            self.assertNotEqual(linked.returncode, 0)
            self.assertEqual(linked.stdout, b"")
            alias.unlink()
            permitted = subprocess.run(cmd, capture_output=True, check=True)
            self.assertIn("loop", json.loads(permitted.stdout)["A"]["pins"])


class ReviewSendBackTests(unittest.TestCase):
    def test_send_back_notes_reach_a_fresh_task_with_the_same_locked_tests(self):
        with TemporaryDirectory() as directory:
            base = Path(directory)
            held, fresh, inbox, repo = (base / name for name in ("A-attempt-1", "A-attempt-2", "inbox", "repo"))
            for path in (held, fresh, inbox, repo):
                path.mkdir()
            task = {"title": "A", "description": "Original task.", "repo": "repo", "revision": "1" * 40,
                    "protected": ["tests/a.rs"], "required_tests": ["tests/a.rs::keeps"],
                    "verification": [["cargo", "test"]], "authorized_files": ["src/a.rs"]}
            original = held / "task.json"
            original.write_text(json.dumps(task))
            (held / "review-hold.json").write_text("{}")
            before = {path.name: path.read_bytes() for path in held.iterdir()}
            record = {"schema": "molly.pipeline-review-send-back.v1", "ticket": "A", "repo": "owner/repo",
                      "attempt": 1, "sha": "a" * 40, "verifier_sha256": "2" * 64, "diff_sha256": "3" * 64,
                      "review_sha256": "4" * 64, "notes": "Keep the public name.\nCover the empty list."}

            def publish(value):
                blob = json.dumps(value).encode()
                digest = hashlib.sha256(blob).hexdigest()
                (inbox / (digest + ".json")).write_bytes(blob)
                return digest

            digest = publish(record)
            lease = {"spec": {"ticket": "A", "repo": "owner/repo"}, "attempt": 2, "retry_evidence": digest}
            derived = adapter.retry_packet(inbox, lease, original, repo.resolve(), fresh)
            retry = json.loads(derived.read_bytes())
            self.assertEqual(derived.parent, fresh)
            for key in ("protected", "required_tests", "verification", "authorized_files", "revision", "title"):
                self.assertEqual(retry[key], task[key])
            self.assertTrue(retry["description"].startswith("Original task.\n\nReviewer notes for held attempt 1"))
            self.assertIn(digest, retry["description"])
            self.assertTrue(retry["description"].endswith(record["notes"]))
            self.assertEqual({path.name: path.read_bytes() for path in held.iterdir()}, before)
            self.assertEqual(adapter.retry_packet(inbox, lease, original, repo.resolve(), fresh), derived)

            requirement = dict(record, corrective_requirement=record["notes"])
            del requirement["notes"]
            other = base / "A-attempt-2b"
            other.mkdir()
            lease["retry_evidence"] = publish(requirement)
            self.assertIn("Cover the empty list.", json.loads(
                adapter.retry_packet(inbox, lease, original, repo.resolve(), other).read_bytes())["description"])

            for wrong in (dict(record, attempt=2), dict(record, ticket="B"), dict(record, extra=True),
                          dict(record, notes=" "), dict(record, diff_sha256="short")):
                lease["retry_evidence"] = publish(wrong)
                with self.assertRaises(adapter.Refusal):
                    adapter.retry_packet(inbox, lease, original, repo.resolve(), other)
            renamed = inbox / ("0" * 64 + ".json")
            renamed.write_text(json.dumps(record))
            lease["retry_evidence"] = "0" * 64
            with self.assertRaises(adapter.Refusal):
                adapter.retry_packet(inbox, lease, original, repo.resolve(), other)
            self.assertEqual({path.name: path.read_bytes() for path in held.iterdir()}, before)

    def test_send_back_notes_are_never_submitted_as_triage(self):
        with TemporaryDirectory() as directory:
            inbox = Path(directory)
            blob = json.dumps({"schema": "molly.pipeline-review-send-back.v1", "ticket": "A",
                               "repo": "owner/repo", "attempt": 1, "sha": "a" * 40, "verifier_sha256": "2" * 64,
                               "diff_sha256": "3" * 64, "review_sha256": "4" * 64, "notes": "Fix it."}).encode()
            name = hashlib.sha256(blob).hexdigest() + ".json"
            (inbox / name).write_bytes(blob)
            accepted = set()
            with patch.object(adapter, "create_entry") as coordinator:
                adapter.submit_triage(SimpleNamespace(triage_dir=inbox), accepted)
            coordinator.assert_not_called()
            self.assertEqual(accepted, {name})
