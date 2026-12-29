"""Tests for bench/compare_php_rust.py. No model, PHP or Rust program runs: two small Python programs
stand in for `php artisan` and `molly-core`, and a scripted server stands in for Ollama."""

import http.client
import io
import json
import os
import re
import shutil
import socket
import sys
import tempfile
import threading
import time
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "bench"))
import compare_php_rust as bench  # noqa: E402

# What both stand-ins share: ask the model, and append a line to a log that the test reads.
COMMON = """#!{python}
import json, os, pathlib, sys, time, urllib.request, urllib.error
mode = pathlib.Path({mode!r}).read_text().strip()
def ask(url, path, body):
    try:
        with urllib.request.urlopen(urllib.request.Request(url + path, json.dumps(body).encode(), {{"Content-Type": "application/json"}})) as reply:
            return json.loads(reply.read())
    except urllib.error.URLError:
        return None
def log(line):
    with open({log!r}, "a") as file:
        file.write(json.dumps(line) + "\\n")
args = sys.argv[1:]
"""

PHP = COMMON + """
if args[0] == "-r":
    print("8.4.0"); sys.exit()
log({{"args": args, "env": dict(os.environ)}})
command = args[1]
if command == "migrate":
    sys.exit()
if command == "molly:create":
    file = [a for a in args if a.startswith("--file=")][0][7:]
    pathlib.Path("storage/task").write_text(file)
    print(json.dumps({{"id": "t"}})); sys.exit()
if mode == "refuse":
    print(json.dumps({{"id": None, "status": "error", "report": {{"error": "SANDBOX_UNAVAILABLE: Not here, in /home/somebody."}}}})); sys.exit(1)
if mode == "hang":
    time.sleep(60)
url, model, file = os.environ["OLLAMA_URL"], os.environ["MOLLY_LOCAL_MODEL"], pathlib.Path("storage/task").read_text()
text = {{"type": "string"}}
reply = ask(url, "/api/chat", {{"model": model, "stream": False, "messages": [], "format": {{"properties": {{"summary": text, "files": text}}}}}})
if reply is None:
    print(json.dumps({{"id": "r", "status": "failed", "report": {{"error": "PROVIDER_ERROR: Ollama answered HTTP 500."}}}})); sys.exit(1)
content = json.loads(reply["message"]["content"])["files"][0]["content"]
pathlib.Path(file).write_text(content)
ask(url, "/api/chat", {{"model": model, "stream": False, "messages": [], "format": {{"properties": {{"checks": text, "findings": text}}}}}})
good = "changed nothing" not in content or mode == "lie"
print("a line that is not JSON")
print(json.dumps({{"id": "r", "status": "completed" if good else "failed", "report": {{}}}})); sys.exit(0 if good else 1)
"""

CORE = COMMON + """
if args == ["--version"]:
    print("molly-core 0.0.0"); sys.exit()
given = dict(zip(args[1::2], args[2::2]))
log({{"args": args, "env": dict(os.environ), "task": json.loads(pathlib.Path(given["--task"]).read_text())}})
if args[0] == "verify":
    diff = pathlib.Path(given["--diff"]).read_text()
    good = "changed nothing" not in diff
    if mode == "undecided":
        out = pathlib.Path(given["--out"]); out.mkdir()
        (out / "verdict.json").write_text(json.dumps({{"outcome": "REVIEW_REQUIRED", "isolation": {{"mode": "limited"}}, "blockers": []}})); sys.exit(3)
    out = pathlib.Path(given["--out"]); out.mkdir()
    (out / "verdict.json").write_text(json.dumps({{"outcome": "PASS" if good else "FAIL", "isolation": {{"mode": "macos-seatbelt"}}, "blockers": [] if good else ["command_failed: /home/somebody/x"]}}))
    sys.exit(0 if good else 1)
if mode == "refuse":
    print("repo has a link", file=sys.stderr); sys.exit(1)
task = json.loads(pathlib.Path(given["--task"]).read_text())
workflow = pathlib.Path(given["--workflow"]).read_text()
log({{"workflow": workflow}})
import re
limit = sum(int(n) for n in re.findall(r"max_attempts: (\\d+)", workflow))
folder = pathlib.Path(given["--evidence"]) / given["--run-id"]; folder.mkdir(parents=True)
attempts, good = [], False
blocker = None
if mode == "hopeless":
    blocker = "authorized_file_not_shown: app/Secret.php (too large)"
if mode == "warm" and ask(given["--ollama"], "/api/generate", {{"model": "m", "prompt": "", "stream": False}}) is None:
    blocker = "local_model_unavailable: warmup_failed"
if blocker:
    (folder / "accounting.json").write_text(json.dumps({{"attempts": []}}))
    (folder / "verdict.json").write_text(json.dumps({{"outcome": "NOT_RUN", "blockers": [blocker]}}))
    print(json.dumps({{"verdict": "NOT_RUN"}})); sys.exit(3)
for number in range(1, limit + 1):
    reply = ask(given["--ollama"], "/api/generate", {{"model": "m", "prompt": "fix it", "stream": False, "options": {{"temperature": 0}}}})
    attempts.append({{"attempt": number, "prompt_tokens": reply and reply["prompt_eval_count"], "completion_tokens": reply and reply["eval_count"]}})
    if reply is None:
        break
    content = reply["response"].removeprefix("```php\\n").removesuffix("```\\n")
    (folder / "candidate.diff").write_text("+" + content)
    good = "changed nothing" not in content
    if good:
        break
if mode == "miscount":
    attempts[0]["prompt_tokens"] += 1
verdict = "PASS" if good else "NOT_RUN" if reply is None else "FAIL"
(folder / "accounting.json").write_text(json.dumps({{"attempts": attempts}}))
(folder / "verdict.json").write_text(json.dumps({{"outcome": verdict, "blockers": [] if good else ["local_model_unavailable" if reply is None else "command_failed: secret text"]}}))
print(json.dumps({{"verdict": verdict}})); sys.exit(0 if good else 1)
"""


class Base(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name).resolve()
        self.cases, self.cohort = bench.load_cohort()
        self.out = self.dir / "runs.jsonl"


class CohortTest(Base):
    def test_a_changed_added_or_removed_file_is_refused(self):
        for change in (lambda r: (r / "tasks/initials/files/tests/Unit/InitialsTest.php").write_text("<?php\n"),
                       lambda r: (r / "tasks/initials/files/extra.php").write_text("<?php\n"),
                       lambda r: (r / "tasks/last-page/case.json").unlink()):
            root = self.dir / "cohort"
            shutil.copytree(bench.COHORT, root)
            bench.load_cohort(root)
            change(root)
            with self.assertRaisesRegex(bench.BenchError, "frozen cohort changed"):
                bench.load_cohort(root)
            shutil.rmtree(root)

    def test_every_case_names_files_that_it_has_and_a_fix_that_matches_once(self):
        for case in self.cases.values():
            self.assertTrue((case["root"] / case["test"]).is_file())
            self.assertEqual(case["expected"] == "fixed", "known_fix" in case)
            shipped = (case["root"] / case["file"]).read_text()
            self.assertNotEqual(bench.reply_for(case, "fixed"), shipped)
            self.assertNotEqual(bench.reply_for(case, "wrong", 1), bench.reply_for(case, "wrong", 2))

    def test_the_schedule_is_fixed_by_the_seed_and_keeps_the_arms_together(self):
        plan = bench.schedule(["a", "b", "c"], 4, 7)
        self.assertEqual(plan, bench.schedule(["a", "b", "c"], 4, 7))
        self.assertNotEqual(plan, bench.schedule(["a", "b", "c"], 4, 8))
        for one, two in zip(plan[::2], plan[1::2]):
            self.assertEqual((one["case"], one["repetition"]), (two["case"], two["repetition"]))
            self.assertEqual({one["arm"], two["arm"]}, set(bench.ARMS))
        self.assertEqual({p["arm"] for p in plan[::2]}, set(bench.ARMS))


class RecorderTest(Base):
    def setUp(self):
        super().setUp()
        self.model = bench.FakeModel().__enter__()
        self.addCleanup(self.model.__exit__)
        self.model.play(self.cases["initials"])
        self.recorder = bench.Recorder(self.model.url).__enter__()
        self.addCleanup(self.recorder.__exit__)

    def post(self, body, path="/api/generate"):
        return bench.fetch(self.recorder.url, "POST", path, body)

    def test_it_records_counts_and_purpose_and_no_text(self):
        self.post({"model": "fake-model", "prompt": ""})
        self.post({"model": "fake-model", "prompt": "a private prompt"})
        self.post({"model": "fake-model", "prompt": "again"})
        self.post({"model": "fake-model", "messages": [], "format": {"properties": {"checks": {}, "findings": {}}}}, "/api/chat")
        requests = self.recorder.end()
        self.assertEqual([(r["purpose"], r["attempt"]) for r in requests], [("warm_up", None), ("write", 1), ("write", 2), ("review", 2)])
        self.assertGreater(requests[1]["input_tokens"], 0)
        self.assertNotIn("private", json.dumps(requests))

    def test_a_missing_count_stays_unknown_and_makes_the_sum_unknown(self):
        reply = bench.read_reply(200, b'{"response":"x","eval_count":3}')
        self.assertEqual((reply["input_tokens"], reply["output_tokens"], reply["outcome"]), (None, 3, "answered"))
        rows = [{"input_tokens": 5, "output_tokens": 1}, {"input_tokens": None, "output_tokens": 3}]
        self.assertEqual(bench.cost(rows), {"requests": 2, "input_tokens": None, "output_tokens": 4, "total_tokens": None, "requests_without_counts": 1})
        self.assertEqual(bench.read_reply(200, b"<html>")["outcome"], "unreadable")
        self.assertEqual(bench.read_reply(200, b'{"done":false}\n{"done":true,"eval_count":9}')["output_tokens"], 9)

    def test_it_does_not_pass_on_a_call_that_could_change_the_models(self):
        for path in ("/api/pull", "/api/delete", "/api/create"):
            self.assertEqual(self.post({"model": "x"}, path)[0], 403)
        self.assertEqual(self.recorder.end(), [])

    def test_the_model_must_be_on_loopback(self):
        for url in ("https://127.0.0.1", "http://example.com", "http://user:secret@127.0.0.1", "http://127.0.0.1/path"):
            with self.assertRaises(bench.BenchError):
                bench.loopback(url)

    def test_the_end_of_a_run_drops_a_request_without_a_reply(self):
        self.model.delay = 20
        thread = threading.Thread(target=lambda: self.post({"model": "fake-model", "prompt": "x"}), daemon=True)
        thread.start()
        self.wait(lambda: self.recorder.links)
        started = time.monotonic()
        requests = self.recorder.end()
        thread.join(5)
        self.assertFalse(thread.is_alive())
        self.assertLess(time.monotonic() - started, 5)
        self.assertEqual((requests[0]["outcome"], requests[0]["input_tokens"]), ("no_reply", None))

    def test_a_caller_that_hangs_up_also_ends_the_work_of_the_model(self):
        self.model.delay = 20
        parts = bench.loopback(self.recorder.url)
        link = http.client.HTTPConnection(*parts)
        link.request("POST", "/api/generate", json.dumps({"model": "m", "prompt": "x"}))
        self.wait(lambda: self.recorder.links)
        link.sock.shutdown(socket.SHUT_RDWR)
        link.close()
        self.wait(lambda: not self.recorder.links)
        self.assertEqual(self.recorder.end()[0]["outcome"], "no_reply")

    def wait(self, ready):
        for _ in range(100):
            if ready():
                return
            time.sleep(0.05)
        self.fail("nothing happened in five seconds")


class ProgramsTest(Base):
    """Both arms and the judge, with stand-ins for the two programs."""

    def setUp(self):
        super().setUp()
        self.mode, self.log = self.dir / "mode", self.dir / "log"
        self.mode.write_text("normal")
        for name, text in (("php", PHP), ("molly-core", CORE)):
            path = self.dir / "bin" / name
            path.parent.mkdir(exist_ok=True)
            path.write_text(text.format(python=sys.executable, mode=str(self.mode), log=str(self.log)))
            path.chmod(0o755)
        app = self.dir / "app"
        for name, text in {"artisan": "", "composer.json": "{}", "composer.lock": "{}", "vendor/bin/pest": "", "phpunit.xml": "", "storage/.gitignore": "*\n", ".env": "SECRET=1\n",
                           "vendor/sifrious/molly/src/A.php": "<?php\n",
                           "vendor/composer/installed.json": json.dumps({"packages": [{"name": "sifrious/molly", "version": "1.0.0", "dist": {"reference": "abc"}}]})}.items():
            (app / name).parent.mkdir(parents=True, exist_ok=True)
            (app / name).write_text(text)

    def compare(self, script=("fixed",), case="initials", arms=bench.ARMS, **limits):
        tools = bench.Tools(bench.App(self.dir / "app"), self.dir / "bin/molly-core", self.dir / "bin/php", **limits)
        self.addCleanup(tools.__exit__)
        setup = {"bench_id": "test", "recorded_on": "2026-12-25", "runner": "molly", "cohort_sha256": self.cohort, "seed": 1,
                 "model": {"name": "fake-model", "digest": None, "server": None, "source": "fake"}, "pins": tools.pins()}
        with bench.FakeModel() as model, bench.Recorder(model.url) as recorder:
            bench.compare([bench.PhpArm(tools), bench.RustArm(tools)], tools.judge, self.cases, bench.schedule([case], 1, 1, arms), recorder, setup, self.out,
                          play=lambda c: model.play(c, script))
        return {r["arm"]: r for r in bench.read_runs([self.out])}

    def logged(self):
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def test_every_attempt_repair_and_review_is_counted_in_both_arms(self):
        runs = self.compare(["wrong", "fixed"])
        for arm in bench.ARMS:
            self.assertEqual((runs[arm]["outcome"], runs[arm]["claimed"], runs[arm]["attempts"]), ("PASS", "passed", 2), arm)
            self.assertEqual(runs[arm]["judge"], {"outcome": "PASS", "blockers": [], "isolation": "macos-seatbelt", "decided_by": "molly-core verify"})
            tokens = runs[arm]["tokens"]
            self.assertEqual((tokens["generation"]["requests"], tokens["repair"]["requests"]), (1, 1))
            self.assertEqual(tokens["all"]["total_tokens"], sum(tokens[k]["total_tokens"] for k in ("generation", "repair", "review")))
            self.assertGreater(runs[arm]["process"]["peak_rss_bytes"], 0)
        self.assertEqual((runs["php"]["tokens"]["review"]["requests"], runs["rust"]["tokens"]["review"]["requests"]), (2, 0))
        self.assertEqual((runs["php"]["process"]["commands"], runs["rust"]["process"]["commands"]), (2, 1))
        self.assertEqual((runs["php"]["accounting_agrees"], runs["rust"]["accounting_agrees"]), (None, True))

    def test_both_arms_get_the_same_commit_file_test_and_budget(self):
        self.compare(["wrong"], attempts=3)
        lines = self.logged()
        artisan = [x["args"][1:] for x in lines if x.get("args", [""])[0] == "artisan"]
        case = self.cases["initials"]
        self.assertEqual([a[0] for a in artisan], ["migrate", "molly:create", "molly:start", "molly:retry", "molly:retry"])
        self.assertIn(f"--file={case['file']}", artisan[1])
        self.assertIn(f"--test={case['test']}", artisan[1])
        self.assertIn(case["task"], artisan[1])
        rust = next(x for x in lines if x.get("args", [""])[0] == "run")
        self.assertEqual((rust["task"]["authorized_files"], rust["task"]["protected"], rust["task"]["description"]), ([case["file"]], [case["test"]], case["task"]))
        self.assertRegex(rust["task"]["revision"], r"^[0-9a-f]{40}$")
        self.assertEqual(sum(int(n) for n in re.findall(r"max_attempts: (\d+)", next(x["workflow"] for x in lines if "workflow" in x))), 3)
        judged = [x for x in lines if x.get("args", [""])[0] == "verify"]
        self.assertEqual(len(judged), 2)
        self.assertEqual({k: v for k, v in judged[0]["task"].items() if k != "repo"}, {k: v for k, v in judged[1]["task"].items() if k != "repo"})

    def test_no_setting_or_key_of_the_person_reaches_an_arm(self):
        os.environ["ANTHROPIC_API_KEY"], os.environ["MOLLY_SANDBOX_ALLOW_UNSAFE"] = "secret", "true"
        self.addCleanup(os.environ.pop, "ANTHROPIC_API_KEY")
        self.addCleanup(os.environ.pop, "MOLLY_SANDBOX_ALLOW_UNSAFE")
        self.compare()
        for line in self.logged():
            if "env" in line:
                self.assertNotIn("ANTHROPIC_API_KEY", line["env"])
                self.assertNotIn("MOLLY_SANDBOX_ALLOW_UNSAFE", line["env"])
                self.assertIn("/molly", line["env"]["MOLLY_HOME"])
                self.assertEqual(line["env"]["MOLLY_PROVIDERS"], "ollama")

    def test_a_program_that_refuses_is_blocked_with_its_code_and_no_path(self):
        self.mode.write_text("refuse")
        runs = self.compare()
        self.assertEqual((runs["php"]["outcome"], runs["php"]["reason"], runs["php"]["attempts"]), ("BLOCKED", "SANDBOX_UNAVAILABLE", 0))
        self.assertEqual((runs["rust"]["outcome"], runs["rust"]["reason"], runs["rust"]["attempts"]), ("BLOCKED", "read_error", None))
        self.assertNotIn("somebody", self.out.read_text())

    def test_a_verdict_before_any_request_is_blocked_and_not_a_failure(self):
        self.mode.write_text("hopeless")
        run = self.compare(arms=["rust"])["rust"]
        self.assertEqual((run["claimed"], run["outcome"], run["reason"], run["attempts"]), ("failed", "BLOCKED", "authorized_file_not_shown", 0))
        self.assertIsNone(run["judge"])
        self.assertEqual(run["requests"], [])
        self.assertIn("| initials | rust | unknown | unknown |", bench.report([run]))

    def test_a_failed_warm_up_is_not_run_and_not_a_failure(self):
        self.mode.write_text("warm")
        run = self.compare(["broken"], arms=["rust"])["rust"]
        self.assertEqual((run["claimed"], run["outcome"], run["reason"], run["attempts"]), ("failed", "NOT_RUN", "model_unavailable", 0))
        self.assertEqual([(r["purpose"], r["outcome"]) for r in run["requests"]], [("warm_up", "refused")])
        self.assertIn("| initials | rust | unknown | unknown |", bench.report([run]))
        self.out.unlink()
        self.assertEqual(self.compare(arms=["rust"])["rust"]["outcome"], "PASS", "a warm-up that works changes nothing")

    def test_a_run_that_asked_for_nothing_is_never_judged(self):
        def ended(claimed, reason, *warm_ups):
            result = {"claimed": claimed, "reason": reason, "diff": ""}
            return bench.conclude(result, [{"purpose": "warm_up", "outcome": o} for o in warm_ups], lambda diff: self.fail("judged"))[:2]

        self.assertEqual(ended("failed", "x"), ("BLOCKED", "x"))
        self.assertEqual(ended("failed", "x", "answered"), ("BLOCKED", "x"))
        self.assertEqual(ended("passed", None), ("BLOCKED", "asked_nothing"))
        self.assertEqual(ended("failed", "x", "no_reply"), ("NOT_RUN", "model_unavailable"))
        self.assertEqual(ended("failed", "time_limit", "no_reply"), ("FAIL", "time_limit"))

    def test_a_judge_that_wants_a_person_is_kept_apart_from_not_run(self):
        self.mode.write_text("undecided")
        run = self.compare(arms=["rust"])["rust"]
        self.assertEqual((run["outcome"], run["reason"], run["judge"]["isolation"]), ("REVIEW_REQUIRED", "review_required", "limited"))
        self.assertFalse(bench.is_accepted(run))
        self.assertIn("| initials | fixed | rust | 1 | 0 | 0 | 0 | 1 | 0 | 0 | 1 |", bench.report([run]))

    def test_a_program_that_says_done_for_a_wrong_candidate_is_not_accepted(self):
        self.mode.write_text("lie")
        run = self.compare(["wrong"], arms=["php"])["php"]
        self.assertEqual((run["claimed"], run["outcome"], run["reason"]), ("passed", "FAIL", "command_failed"))
        self.assertFalse(bench.is_accepted(run))
        self.assertIn("| initials | fixed | php | 1 | 0 | 0 | 1 | 0 | 0 | 0 | 1 |", bench.report([run]))

    def test_a_model_that_fails_is_not_run_and_ends_both_arms(self):
        runs = self.compare(["broken"])
        for arm in bench.ARMS:
            self.assertEqual((runs[arm]["outcome"], runs[arm]["reason"], runs[arm]["attempts"]), ("NOT_RUN", "model_unavailable", 1), arm)
            self.assertIsNone(runs[arm]["tokens"]["all"]["total_tokens"])
            self.assertEqual(runs[arm]["tokens"]["all"]["requests_without_counts"], 1)

    def test_the_time_limit_ends_the_program_and_counts_as_a_failure(self):
        self.mode.write_text("hang")
        started = time.monotonic()
        run = self.compare(arms=["php"], run_limit_s=1)["php"]
        self.assertLess(time.monotonic() - started, 30)
        self.assertEqual((run["outcome"], run["reason"], run["attempts"]), ("FAIL", "time_limit", 1))

    def test_accounting_that_disagrees_with_the_recorder_is_reported(self):
        self.mode.write_text("miscount")
        run = self.compare(arms=["rust"])["rust"]
        self.assertIs(run["accounting_agrees"], False)
        self.assertIn("did not have the tokens that the recorder saw", bench.report([run]))

    def test_an_unknown_count_does_not_agree_with_zero(self):
        def agrees(own, seen):
            return bench.agrees({"attempts": [{"prompt_tokens": a, "completion_tokens": b} for a, b in own]},
                                [{"purpose": "write", "input_tokens": a, "output_tokens": b} for a, b in seen])

        self.assertFalse(agrees([(0, 0)], [(None, None)]))
        self.assertFalse(agrees([(5, None)], [(5, 0)]))
        self.assertTrue(agrees([(None, None), (5, 0)], [(5, 0), (None, None)]))

    def test_no_case_binds_a_test_case_again(self):
        # tests/Pest.php of a Laravel application does it for Feature, and Pest stops at a second one.
        for case in self.cases.values():
            text = (case["root"] / case["test"]).read_text()
            self.assertNotRegex(text, r"(?m)^\s*(uses|pest)\(", case["id"])

    def test_the_judge_is_checked_before_any_run(self):
        tools = bench.Tools(bench.App(self.dir / "app"), self.dir / "bin/molly-core", self.dir / "bin/php")
        self.addCleanup(tools.__exit__)
        bench.calibrate(tools, self.cases)
        # One commit for the packages, and one for each case on top of it.
        self.assertEqual(len(tools.bases), len(self.cases) + 1)
        repo, base = tools.base(self.cases["initials"])
        self.assertEqual(bench.git(repo, "diff", "--name-only", tools.bases[None], base).split(), [self.cases["initials"]["file"], self.cases["initials"]["test"]])
        tools.judge = lambda case, diff, home: {"outcome": "PASS", "blockers": []}
        with self.assertRaisesRegex(bench.BenchError, "the judge said PASS for the wrong candidate"):
            bench.calibrate(tools, self.cases)

    def test_the_application_is_only_read_and_its_env_file_stays_out(self):
        before = {str(p): p.read_bytes() for p in (self.dir / "app").rglob("*") if p.is_file()}
        self.compare()
        self.assertEqual(before, {str(p): p.read_bytes() for p in (self.dir / "app").rglob("*") if p.is_file()})
        (self.dir / "app/tests").mkdir(exist_ok=True)
        (self.dir / "app/tests/.gitignore").write_text("*\n")
        to = self.dir / "copy"
        bench.App(self.dir / "app").copy(self.cases["initials"], to)
        self.assertFalse((to / ".env").exists())
        self.assertNotIn("vendor", bench.git(to, "ls-files"))
        (to / "storage/logs/laravel.log").write_text("x")
        self.assertEqual(bench.git(to, "status", "--porcelain"), "")
        self.assertIn(self.cases["initials"]["test"], bench.git(to, "ls-files").split(), "the application ignores it")
        clone = self.dir / "clone"
        bench.git(self.dir, "clone", "-q", str(to), str(clone))
        for folder in ("bootstrap/cache", "storage/framework/views", "storage/logs"):
            self.assertTrue((clone / folder).is_dir(), folder)

    def test_an_application_without_molly_is_refused(self):
        (self.dir / "app/vendor/composer/installed.json").write_text('{"packages": []}')
        with self.assertRaisesRegex(bench.BenchError, "does not have the package sifrious/molly"):
            bench.App(self.dir / "app")


class CommandTest(Base):
    def main(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = bench.main([str(a) for a in args])
        return code, out.getvalue(), err.getvalue()

    def fake(self, *more):
        return self.main("run", "--runner", "fake", "--bench-id", "t", "--out", self.out, *more)

    def test_the_fake_runner_makes_valid_records_and_a_report(self):
        self.assertEqual(self.fake("--reps", "1")[0], 0)
        self.assertEqual(self.main("validate", self.out)[1], "10 records are valid\n")
        text = self.main("report", self.out)[1]
        self.assertIn("these numbers say nothing about either program", text)
        self.assertIn("| locked-rate | not_possible | rust | 1 | 0 | 0 | 1 | 0 | 0 | 0 | 0 |", text)
        self.assertIn("- php: 4 of 4 runs accepted.", text)

    def test_a_failed_run_adds_to_the_cost_of_an_accepted_task(self):
        self.fake("--reps", "2", "--cases", "initials")
        runs = [r for r in bench.read_runs([self.out]) if r["arm"] == "rust"]
        spent = sum(r["tokens"]["all"]["total_tokens"] for r in runs)
        runs[0].update(outcome="FAIL", claimed="failed")
        self.assertIn(f"rust: 1 of 2 runs accepted. Tokens for each accepted task, with the failed runs in the sum: {spent}.", bench.report(runs))
        runs[0]["tokens"]["all"]["total_tokens"] = None
        self.assertIn("unknown, because a request did not report its tokens", bench.report(runs))

    def test_other_limits_are_another_comparison(self):
        self.fake("--reps", "1", "--cases", "initials")
        self.fake("--reps", "1", "--cases", "initials", "--attempts", "2")
        self.assertEqual(bench.report(bench.read_runs([self.out])).count("## t\n"), 2)

    def test_a_record_with_another_field_is_refused(self):
        self.fake("--reps", "1", "--cases", "initials")
        line = json.loads(self.out.read_text().splitlines()[0])
        self.out.write_text(json.dumps({**line, "prompt": "text"}) + "\n")
        code, _, err = self.main("validate", self.out)
        self.assertEqual(code, 1)
        self.assertIn("line.prompt is not a known field", err)

    def test_a_real_run_needs_its_programs_and_a_model(self):
        self.assertIn("give --app and --molly-core", self.main("run", "--runner", "molly", "--bench-id", "t", "--out", self.out)[2])
        self.assertIn("--model", self.main("run", "--runner", "molly", "--app", "x", "--molly-core", "y", "--bench-id", "t", "--out", self.out)[2])
        self.assertFalse(self.out.exists())


if __name__ == "__main__":
    unittest.main()
