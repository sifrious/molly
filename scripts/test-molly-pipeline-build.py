"""Real coordinator + real Molly runner/verifier; only the loopback model is scripted."""
import http.server
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest

ROOT = Path(__file__).resolve().parent.parent
ADAPTER = Path(__file__).with_name("molly-pipeline-build.py")
FIXTURE = ROOT / "crates/molly-run/fixtures/m1"
BIN = Path(os.environ["MOLLY_PIPELINE_TEST_BINARY"]).resolve()

class Model(http.server.BaseHTTPRequestHandler):
    hits = 0

    def do_GET(self):
        self.send_error(404)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if not body["prompt"]:
            answer = ""
        else:
            Model.hits += 1
            old = (FIXTURE / "calc/src/lib.rs").read_text()
            fixed = old.replace("    a - b", "    a + b", 1)
            answer = "```rust\n" + fixed + "```\n"
        payload = json.dumps({"response": answer, "done": True}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *_):
        pass


def command(*args, data=None, cwd=None):
    result = subprocess.run(args, input=data, cwd=cwd, text=True, capture_output=True)
    if result.returncode:
        raise AssertionError((args, result.returncode, result.stderr, result.stdout))
    return result.stdout


class TestAdapter(unittest.TestCase):
    def test_real_runner_success_after_typed_failed_packet_without_push(self):
        with tempfile.TemporaryDirectory() as name:
            directory = Path(name)
            repo = directory / "calc"
            shutil.copytree(FIXTURE / "calc", repo)
            command("git", "init", "-q", cwd=repo)
            command("git", "add", "-A", cwd=repo)
            command("git", "-c", "user.name=Test", "-c", "user.email=test@localhost",
                    "commit", "-qm", "fixture", cwd=repo)
            revision = command("git", "rev-parse", "HEAD", cwd=repo).strip()
            task_path = directory / "task.json"
            task = json.loads((FIXTURE / "task.json").read_text())
            task["revision"] = revision
            task_path.write_text(json.dumps(task))
            workflow = directory / "workflow.yaml"
            workflow.write_text((FIXTURE / "workflow.yaml").read_text().replace(", keep_alive: -1, warmup: true", ""))
            manifest = directory / "manifest.json"
            manifest.write_text(command(sys.executable, ADAPTER, "pin", "--ticket", "B", "--repo", "owner/project",
                                        "--task", task_path, "--workflow", workflow))
            db = directory / "pipeline.sqlite"
            for ticket, path in (("A", "other.rs"), ("B", "src/lib.rs")):
                event = {"event": "enqueue", "spec": {"ticket": ticket, "repo": "owner/project",
                         "writes": [path], "dependencies": [], "required_checks": ["tests"]}}
                command(BIN, "pipeline", db, data=json.dumps({"event": event}))
            Model.hits = 0
            with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model) as server:
                thread = threading.Thread(target=server.serve_forever, daemon=True)
                thread.start()
                try:
                    output = command(sys.executable, ADAPTER, "drive", "--database", db, "--manifest", manifest,
                        "--attempt-dir", directory / "attempts", "--worker", "one", "--coordinator", BIN,
                        "--runner", BIN, "--ollama", f"http://127.0.0.1:{server.server_port}", "--max-jobs", "2")
                finally:
                    server.shutdown()
                    thread.join()
            first, second = map(json.loads, output.splitlines())
            self.assertEqual((first["ticket"], first["event"], first["reason"]), ("A", "build_failed", "packet_invalid"))
            self.assertNotIn("sha", first)
            self.assertEqual((second["ticket"], second["event"]), ("B", "built"))
            self.assertEqual(Model.hits, 1)
            commit = directory / "attempts/B-attempt-1/commit-repo"
            self.assertEqual(command("git", "show", "-s", "--format=%P", second["sha"], cwd=commit).strip(), revision)
            self.assertEqual(command("git", "diff-tree", "--no-commit-id", "--name-only", "-r", second["sha"], cwd=commit).strip(), "src/lib.rs")
            self.assertFalse(command("git", "remote", cwd=commit).strip())
            self.assertFalse(command("git", "status", "--short", cwd=repo).strip())

if __name__ == "__main__":
    unittest.main()
