"""Structural admission checks; never defines or simulates an operator policy."""
import importlib.util
from pathlib import Path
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
