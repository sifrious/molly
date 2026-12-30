"""Structural admission checks; never defines or simulates an operator policy."""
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
