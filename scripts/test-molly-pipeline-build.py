"""Real coordinator + real Molly runner/verifier; only the loopback model is scripted."""
import hashlib
import http.server
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest

ROOT = Path(__file__).resolve().parent.parent
ADAPTER = Path(__file__).with_name("molly-pipeline-build.py")
FIXTURE = ROOT / "crates/molly-run/fixtures/m1"
BIN = Path(os.environ["MOLLY_PIPELINE_TEST_BINARY"]).resolve()

class Model(http.server.BaseHTTPRequestHandler):
    hits = 0
    concurrent = 0
    peak = 0
    mutex = threading.Lock()
    awaited = None
    distinct_scopes = False
    prompts = []

    def do_GET(self):
        self.send_error(404)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with Model.mutex:
            Model.concurrent += 1
            Model.peak = max(Model.peak, Model.concurrent)
        if Model.awaited:
            deadline = time.monotonic() + 4
            while time.monotonic() < deadline and not Model.awaited.exists():
                time.sleep(0.02)
            Model.distinct_scopes = Model.awaited.exists()
            time.sleep(0.15)
        if not body["prompt"]:
            answer = ""
        else:
            Model.hits += 1
            Model.prompts.append(body["prompt"])
            old = (FIXTURE / "calc/src/lib.rs").read_text()
            fixed = old.replace("    a - b", "    a + b", 1)
            answer = "```rust\n" + fixed + "```\n"
        payload = json.dumps({"response": answer, "done": True}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)
        with Model.mutex:
            Model.concurrent -= 1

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
                    output = command(sys.executable, ADAPTER, "drive", "--packet-policy", "ordinary", "--database", db, "--manifest", manifest,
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


    def test_workers_verify_independent_repositories_and_retry_the_triaged_attempt(self):
        with tempfile.TemporaryDirectory() as name:
            directory = Path(name)
            db = directory / "pipeline.sqlite"
            attempts = directory / "attempts"
            triage = directory / "triage"
            triage.mkdir()
            entries = {}
            for ticket in ("A", "B"):
                source = directory / ticket
                source.mkdir()
                repo = source / "calc"
                shutil.copytree(FIXTURE / "calc", repo)
                command("git", "init", "-q", cwd=repo)
                command("git", "add", "-A", cwd=repo)
                command("git", "-c", "user.name=Test", "-c", "user.email=test@localhost",
                        "commit", "-qm", "fixture", cwd=repo)
                revision = command("git", "rev-parse", "HEAD", cwd=repo).strip()
                task_path = source / "task.json"
                task = json.loads((FIXTURE / "task.json").read_text())
                task["revision"] = revision
                task_path.write_text(json.dumps(task))
                workflow = source / "workflow.yaml"
                workflow.write_text((FIXTURE / "workflow.yaml").read_text().replace(", keep_alive: -1, warmup: true", ""))
                logical = f"owner/project-{ticket.lower()}"
                entries.update(json.loads(command(sys.executable, ADAPTER, "pin", "--ticket", ticket,
                                                  "--repo", logical, "--task", task_path, "--workflow", workflow)))
                event = {"event": "enqueue", "spec": {"ticket": ticket, "repo": logical,
                         "writes": ["src/lib.rs"], "dependencies": [], "required_checks": ["tests"]}}
                command(BIN, "pipeline", db, data=json.dumps({"event": event}))
            for event in ({"event": "claim", "worker": "old"},
                          {"event": "build_failed", "ticket": "A", "repo": "owner/project-a",
                           "attempt": 1, "worker": "old", "reason": "run_failed"}):
                command(BIN, "pipeline", db, data=json.dumps({"event": event}))
            record = {"schema": "molly.pipeline-triage.v1", "ticket": "A", "repo": "owner/project-a",
                      "attempt": 1, "classification": "retryable", "failure": {"reason": "run_failed"},
                      "remedy": "Resolve the retry marker by preserving the verified add contract."}
            blob = json.dumps(record).encode()
            staged = triage / "staged.tmp"
            staged.write_bytes(blob)
            published = triage / (hashlib.sha256(blob).hexdigest() + ".json")
            (triage / "invalid.json").write_text("{}")
            manifest = directory / "manifest.json"
            manifest.write_text(json.dumps(entries))
            Model.hits = Model.concurrent = Model.peak = 0
            Model.prompts = []
            Model.awaited = attempts / "A-attempt-2" / "home"
            Model.distinct_scopes = False
            with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model) as server:
                thread = threading.Thread(target=server.serve_forever, daemon=True)
                thread.start()
                driver = subprocess.Popen(
                    [sys.executable, ADAPTER, "drive", "--packet-policy", "ordinary", "--database", db, "--manifest", manifest,
                     "--attempt-dir", attempts, "--worker", "parallel", "--coordinator", BIN,
                     "--runner", BIN, "--ollama", f"http://127.0.0.1:{server.server_port}",
                     "--triage-dir", triage, "--watch", "--workers", "2", "--max-jobs", "2"],
                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                )
                try:
                    deadline = time.monotonic() + 12
                    first = attempts / "B-attempt-1" / "home"
                    while time.monotonic() < deadline and not first.exists() and driver.poll() is None:
                        time.sleep(0.02)
                    self.assertTrue(first.exists(), "independent work must start without waiting for triage")
                    self.assertFalse(Model.awaited.exists(), "retry cannot start before the trusted receipt")
                    staged.rename(published)
                    output, error = driver.communicate(timeout=60)
                    self.assertEqual(driver.returncode, 0, error)
                finally:
                    if driver.poll() is None:
                        driver.terminate()
                        driver.communicate(timeout=10)
                    server.shutdown()
                    thread.join()
                    Model.awaited = None
            items = {event["ticket"]: event for event in map(json.loads, output.splitlines())}
            self.assertEqual([(items[k]["event"], items[k]["attempt"]) for k in ("A", "B")],
                             [("built", 2), ("built", 1)])
            self.assertNotEqual(items["A"]["worker"], items["B"]["worker"])
            self.assertTrue(Model.distinct_scopes)
            self.assertEqual(Model.peak, 1)
            self.assertEqual(sum("Resolve the retry marker" in prompt for prompt in Model.prompts), 1)

if __name__ == "__main__":
    unittest.main()
