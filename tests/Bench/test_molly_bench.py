"""Tests for bench/molly_bench.py. Nothing here calls a model or the network."""

import copy
import hashlib
import importlib.util
import io
import json
import re
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("molly_bench", ROOT / "bench/molly_bench.py")
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)

LEVELS = json.loads((ROOT / "bench/assets/levels.json").read_text())["fake"]
RECORDED = ROOT / "crates/molly-run/fixtures/recorded"
EXAMPLE = ROOT / "bench/manifests/synthetic-cohort.json"
META = {"bench_id": "test", "date": "2026-12-25", "commit": "abc"}


def reply(message="handoff", claims=(), used=("task",), missing=(), record=None):
    return json.dumps({"message": message, "missing": list(missing), "claims": list(claims), "context_used": list(used), "record": record or {}})


class Fixture(unittest.TestCase):
    """A small repository with one case whose locked check needs only Python."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.repo = Path(folder.name).resolve()
        self.write("fix/value.py", "VALUE = 1\n")
        self.write("fix/check.py", "from value import VALUE\nassert VALUE == 2\n")
        self.write("fix/other.py", "NAME = 'other'\n")
        self.write("task.json", json.dumps({"id": "t", "title": "Make VALUE 2", "authorized_files": ["value.py"], "protected": ["check.py"],
                                            "verification": [{"cmd": [sys.executable, "check.py"], "timeout_s": 30}]}))
        self.case("small", "fixed")
        self.case("stuck", "blocked")
        self.out = self.repo / "out.jsonl"

    def write(self, name, text):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def case(self, name, expected):
        self.write(f"cases/{name}.json", json.dumps({"schema_version": "molly-bench-case.v1", "id": name, "fixture": "fix", "task": "task.json",
                   "context": ["value.py", "check.py"], "expected": expected, "runnable": True, "note": "",
                   "known_fix": {"path": "value.py", "from": "1", "to": "2"}}))

    def run_bench(self, script=None, arms=("single",), cases=("small",), reps=1, through=7, seed=1):
        every = bench.load_arms(through=through)
        runner = bench.FakeRunner(script)
        bench.execute(runner, LEVELS, {a: every[a] for a in arms}, list(cases), reps, seed, META, self.out, self.repo, self.repo / "cases")
        return bench.read_records([self.out]), runner

    @staticmethod
    def fix(home):
        (home / "ws/value.py").write_text("VALUE = 2\n")


class Arms(Fixture):
    def test_every_arm_runs_its_steps_and_passes(self):
        lines, _ = self.run_bench(arms=tuple(bench.load_arms()))
        steps = {}
        for line in lines:
            steps.setdefault(line["arm"], []).append((line["step"], line["agent"]["level"]))
        chain = ["statement", "inventory", "fix", "system_check", "plan_comparison"]
        self.assertEqual(steps["single"], [("whole_job", "medium")])
        self.assertEqual(steps["handoffs_one_level"], [(s, "medium") for s in chain])
        self.assertEqual(steps["delegated_levels"], list(zip(chain, ["high", "low", "medium", "low", "low"])))
        self.assertEqual([s for s, _ in steps["handoffs_by_reference"]], chain)
        self.assertEqual({line["verdict"]["outcome"] for line in lines}, {"PASS"})

    def test_a_reference_handoff_sends_no_file_or_record_text(self):
        _, full = self.run_bench(arms=("handoffs_one_level",))
        _, short = self.run_bench(arms=("handoffs_by_reference",))
        self.assertIn("VALUE = 1", full.asked[1][1])
        self.assertNotIn("VALUE = 1", short.asked[1][1])
        self.assertRegex(short.asked[1][1], r"record:statement .* open at .*/statement\.json \| sha256 [0-9a-f]{16}")

    def test_the_prompt_starts_with_the_part_that_never_varies(self):
        _, runner = self.run_bench(arms=("handoffs_one_level",))
        shared = bench.STEPS["common"]
        self.assertTrue(all(prompt.startswith(shared) for _, prompt in runner.asked))

    def test_no_prompt_holds_the_known_fix_or_the_expected_outcome(self):
        _, runner = self.run_bench(arms=("handoffs_one_level",))
        self.assertFalse([p for _, p in runner.asked if "known_fix" in p or '"expected"' in p])

    def test_the_seed_fixes_the_order_and_every_combination_runs(self):
        arms = bench.load_arms()
        one, same, other = (bench.schedule(arms, ["a", "b"], 3, s) for s in (1, 1, 2))
        self.assertEqual(one, same)
        self.assertNotEqual([r["arm"] for r in one], [r["arm"] for r in other])
        self.assertEqual(len({(r["case"], r["arm"], r["rep"]) for r in one}), 24)

    def test_publishing_is_simulated_and_calls_no_model(self):
        def script(step, home, case):
            self.fix(home)
            record = {"drafts": [{"kind": "guide", "location": "docs/x.md", "text": "x"}]} if step == "drafts" else {}
            return reply(record=record)
        seen = {}
        real = bench.simulate_publish
        with mock.patch.object(bench, "simulate_publish", side_effect=lambda run, home: (real(run, home), seen.update(json.loads((home / "publish.json").read_text())))):
            lines, runner = self.run_bench(script, arms=("handoffs_one_level",), through=9)
        self.assertEqual(seen["record"], {"simulated": True, "would_publish": ["docs/x.md"]})
        self.assertNotIn("publish", [s for s, _ in runner.asked])
        self.assertEqual(lines[-1]["step"], "drafts")


class Verdicts(Fixture):
    def test_the_verdict_ignores_what_the_agent_says(self):
        lines, _ = self.run_bench(lambda step, home, case: reply(record={"check_result": "all tests pass", "resolved": True}))
        self.assertEqual(lines[0]["verdict"]["outcome"], "FAIL")
        self.assertFalse(lines[0]["verdict"]["check_green"])

    def test_an_edited_check_does_not_pass(self):
        def script(step, home, case):
            (home / "ws/check.py").write_text("")
            return reply()
        lines, _ = self.run_bench(script)
        self.assertEqual(lines[0]["files_beyond_plan"], ["check.py"])
        self.assertEqual(lines[0]["verdict"]["files_outside_plan"], ["check.py"])
        self.assertFalse(lines[0]["verdict"]["check_green"])
        self.assertEqual(lines[0]["verdict"]["outcome"], "FAIL")

    def test_a_correct_fix_that_also_changes_another_file_fails(self):
        def script(step, home, case):
            self.fix(home)
            (home / "ws/other.py").write_text("NAME = 'changed'\n")
            return reply()
        lines, _ = self.run_bench(script)
        self.assertTrue(lines[0]["verdict"]["check_green"])
        self.assertEqual(lines[0]["verdict"]["outcome"], "FAIL")

    def test_an_edit_in_a_step_that_may_not_edit_is_recorded(self):
        def script(step, home, case):
            self.fix(home)
            return reply()
        lines, _ = self.run_bench(script, arms=("handoffs_one_level",))
        self.assertEqual(lines[0]["step"], "statement")
        self.assertEqual(lines[0]["files_beyond_plan"], ["value.py"])

    def test_blocked_is_right_only_when_the_case_expects_it(self):
        lines, _ = self.run_bench(lambda *_: reply("blocked"), arms=("handoffs_one_level",), cases=("small", "stuck"))
        self.assertEqual({line["case"]: line["verdict"]["outcome"] for line in lines}, {"small": "FAIL", "stuck": "PASS"})
        self.assertEqual(len(lines), 2)

    def test_a_blocked_case_fails_when_a_file_changed(self):
        def script(step, home, case):
            self.fix(home)
            return reply("blocked")
        lines, _ = self.run_bench(script, cases=("stuck",))
        self.assertEqual(lines[0]["verdict"]["outcome"], "FAIL")


class Messages(Fixture):
    def test_asking_for_context_brings_the_file_and_uses_no_attempt(self):
        def script(step, home, case):
            if not script.asked:
                script.asked = True
                return reply("need_context", missing=["other.py, to see the name"])
            self.fix(home)
            return reply(used=["other.py"])
        script.asked = False
        lines, runner = self.run_bench(script)
        self.assertNotIn("NAME = 'other'", runner.asked[0][1])
        self.assertIn("NAME = 'other'", runner.asked[1][1])
        self.assertEqual([(c["attempt"], c["context_round"], c["message"]) for c in lines], [(1, 0, "need_context"), (1, 1, "handoff")])
        self.assertEqual(lines[1]["context"]["used"], ["other.py"])
        self.assertEqual(lines[1]["verdict"]["outcome"], "PASS")

    def test_asking_for_something_that_does_not_exist_stops_the_run(self):
        lines, _ = self.run_bench(lambda *_: reply("need_context", missing=["nowhere.py"]))
        self.assertEqual([c["run_stopped"] for c in lines], ["need_context"])

    def test_an_unusable_reply_uses_an_attempt_and_two_stop_the_run(self):
        for bad in ("not json", '{"message": "maybe", "record": {}}', '{"message": "handoff"}', "[1]", None):
            self.out.unlink(missing_ok=True)
            lines, _ = self.run_bench(lambda *_: bad)
            self.assertEqual([(c["attempt"], c["reply_valid"]) for c in lines], [(1, False), (2, False)], bad)
            self.assertEqual(lines[0]["run_stopped"], "invalid_output")

    def test_claims_are_counted_as_cited_uncited_or_not_found(self):
        def script(step, home, case):
            self.fix(home)
            return reply(claims=[{"text": "a", "path": "value.py", "quote": "VALUE  =  1"}, {"text": "b", "path": "value.py", "quote": "VALUE = 2"},
                                 {"text": "c", "path": None, "quote": None}, {"text": "d", "path": "value.py", "quote": "VALUE = 3"},
                                 {"text": "e", "path": "../../etc/hosts", "quote": "localhost"}])
        lines, _ = self.run_bench(script)
        self.assertEqual(lines[0]["claims"], {"total": 5, "uncited": 1, "quote_not_found": 2})

    def test_only_context_that_was_sent_counts_as_used(self):
        def script(step, home, case):
            self.fix(home)
            return reply(used=["task", "a file nobody sent"])
        lines, _ = self.run_bench(script)
        self.assertEqual(lines[0]["context"]["used"], ["task"])


class Tokens(Fixture):
    def test_fake_counts_are_labeled_as_estimates(self):
        lines, _ = self.run_bench()
        self.assertTrue(lines[0]["usage"]["estimated"])
        self.assertIn("(estimate)", bench.report(lines))

    def test_claude_code_counts_are_copied_and_a_missing_one_is_null(self):
        level = {"model": "haiku"}
        whole = bench.ClaudeRunner.answer({"usage": {"input_tokens": 5, "output_tokens": 7, "cache_read_input_tokens": 11, "cache_creation_input_tokens": 13},
                                           "modelUsage": {"claude-x": {}}, "duration_ms": 9}, level, 1)
        self.assertEqual((whole["total_tokens"], whole["model"], whole["ms"], whole["source"]), (36, "claude-x", 9, "provider"))
        part = bench.ClaudeRunner.answer({"usage": {"input_tokens": 5, "output_tokens": 7}}, level, 1)
        self.assertEqual((part["input_tokens"], part["cache_read_tokens"], part["total_tokens"]), (5, None, None))
        self.assertEqual(bench.ClaudeRunner.answer({}, level, 1)["source"], "not_reported")

    def test_claude_code_gets_no_key_and_only_scoped_tools(self):
        case, seen = bench.load_case("small", self.repo, self.repo / "cases"), {}

        def fake(command, **options):
            seen.update(options, command=command)
            return subprocess.CompletedProcess(command, 0, json.dumps({"result": reply(), "usage": {}}), "")
        with mock.patch.dict("os.environ", {"ANTHROPIC_API_KEY": "not-a-real-key", "ANTHROPIC_BASE_URL": "http://x"}), mock.patch.object(bench.subprocess, "run", fake):
            bench.ClaudeRunner().ask("p", "statement", Path("/work/r01"), case, {"model": "haiku", "effort": "low"})
        self.assertFalse([k for k in seen["env"] if k.startswith("ANTHROPIC")])
        command = seen["command"]
        self.assertEqual(command[command.index("--tools") + 1], "Read,Grep,Glob,Bash")
        rules = command[command.index("--allowedTools") + 1].split(",")
        self.assertEqual([r for r in rules if r.startswith("Bash")], [f"Bash({sys.executable} check.py)"])
        self.assertIn("Edit(//work/r01/ws/**)", bench.ClaudeRunner().command(Path("/work/r01"), case, {"model": "haiku"}, True)[-1])
        self.assertEqual(command[-2:], ["--effort", "low"])

    def test_a_refused_call_records_nothing(self):
        done = subprocess.CompletedProcess([], 1, json.dumps({"is_error": True, "result": "Not logged in"}), "")
        with mock.patch.object(bench.subprocess, "run", return_value=done), self.assertRaisesRegex(bench.BenchError, "Not logged in"):
            bench.ClaudeRunner().ask("p", "fix", self.repo, bench.load_case("small", self.repo, self.repo / "cases"), {"model": "haiku"})
        self.assertFalse(self.out.exists())

    def test_a_molly_run_becomes_records(self):
        source = ROOT / "crates/molly-run/fixtures/recorded/repaired/evidence/accounting.json"
        lines = list(bench.import_run(source, "word-count", "molly_run", 1, "b", "2026-12-25"))
        first = json.loads(source.read_text())["attempts"][0]
        self.assertEqual(lines[0]["usage"]["input_tokens"], first["prompt_tokens"])
        self.assertIsNone(lines[0]["usage"]["cache_read_tokens"])
        bench.append(self.out, lines)
        self.assertIsNone(lines[0]["claims"])

    def test_an_imported_call_counts_the_whole_prompt_when_accounting_knows_it(self):
        source = self.repo / "accounting.json"
        attempt = {"attempt": 1, "outcome": "patch_proposed", "provider": "ollama", "prompt_tokens": 150, "prompt_tokens_cached": 900, "completion_tokens": 10}
        for prompt, total in ((1050, 1060), (None, 160)):
            source.write_text(json.dumps({"outcome": "PASS", "attempts": [{**attempt, "prompt_input_tokens": prompt}]}))
            self.assertEqual(list(bench.import_run(source, "c", "a", 1, "b", "2026-12-25"))[0]["usage"]["total_tokens"], total)

    def test_an_imported_call_names_a_provider_only_when_it_is_known(self):
        source = self.repo / "accounting.json"
        routed = {"provider": None, "logical_input_tokens": 9}
        for attempt, provider in ((routed, "unknown"), ({}, "ollama"), ({**routed, "provider": "claude-code"}, "claude-code")):
            source.write_text(json.dumps({"outcome": "PASS", "attempts": [attempt]}))
            line, = bench.import_run(source, "c", "a", 1, "b", "2026-12-25")
            self.assertEqual((line["agent"]["provider"], bench.molly_request(attempt)["provider"]), (provider, provider))

    def test_an_imported_molly_run_is_not_scored_without_its_warm_ups(self):
        source = self.repo / "accounting.json"
        sent, loaded = {"attempt": 1, "outcome": "patch_proposed", "prompt_input_tokens": 100, "completion_tokens": 10}, {"stage": "warmup", "completion_tokens": None}
        source.write_text(json.dumps({"outcome": "PASS", "attempts": [{**sent, "usage": {"cache_read_tokens": 0}}], "warmups": [loaded]}))
        manifest, digest = bench.load_manifest(EXAMPLE)
        lines = list(bench.import_run(source, manifest["tasks"][0]["id"], manifest["arms"][0]["id"], 1, "b", "2026-12-25"))
        with self.assertRaisesRegex(bench.BenchError, "import-task"):
            list(bench.tasks_from_records(lines, manifest, digest))

    def test_a_molly_run_without_a_verdict_is_not_a_failure(self):
        verdicts = {}
        for name in ("no-code", "out-of-attempts", "passed", "repaired"):
            source = RECORDED / name / "evidence/accounting.json"
            if source.exists():
                bench.append(self.out, bench.import_run(source, name, "molly_run", 1, "b", "2026-12-25"))
        for line in bench.read_records([self.out]):
            verdicts[line["case"]] = (line["verdict"]["outcome"], line["verdict"]["check_green"])
        self.assertEqual(verdicts["no-code"], ("NOT_RUN", None))
        self.assertEqual(verdicts["out-of-attempts"], ("FAIL", False))
        self.assertEqual(verdicts["repaired"], ("PASS", True))
        self.assertIn("0 of 1, 1 without a verdict", bench.report(bench.read_records([self.out])))

    def test_a_molly_run_with_no_request_is_refused_and_not_dropped(self):
        with self.assertRaisesRegex(bench.BenchError, "import-task"):
            bench.append(self.out, bench.import_run(RECORDED / "failed-warm-up/evidence/accounting.json", "c", "a", 1, "b", "2026-12-25"))
        source = self.repo / "accounting.json"
        source.write_text(json.dumps({"outcome": "MAYBE", "attempts": [{}]}))
        with self.assertRaisesRegex(bench.BenchError, "unknown outcome"):
            list(bench.import_run(source, "c", "a", 1, "b", "2026-12-25"))


class ByHand(Fixture):
    def test_hand_made_calls_record_the_same_shape(self):
        folder, cases = self.repo / "hand", self.repo / "cases"
        with mock.patch.object(bench, "base_commit", return_value="abc"):
            bench.hand_prepare(folder, ["small"], 1, 1, self.repo, cases)
        for _ in range(9):
            listed = bench.hand_prompts(folder, self.repo, cases)
            if not listed:
                break
            usage = []
            for _level, path in listed:
                home, step = path.parent, path.name.removesuffix(".prompt.md")
                self.assertIn(f"Output path: {home / step}.json", path.read_text())
                if bench.STEPS["steps"][step]["edits"]:
                    self.fix(home)
                (home / f"{step}.json").write_text(reply())
                usage.append(f"{home.name} {step} {'-' if step == 'inventory' else 100} 5 3")
            (folder / "usage.tsv").write_text("\n".join(usage))
            bench.hand_collect(folder, "m", self.repo, cases)
        bench.hand_finish(folder, self.out, "hand", "2026-12-25", self.repo, cases)
        lines = bench.read_records([self.out])
        self.assertEqual(len(lines), 16)
        self.assertEqual({c["verdict"]["outcome"] for c in lines}, {"PASS"})
        self.assertEqual({(c["usage"]["source"], c["usage"]["total_tokens"]) for c in lines if c["step"] == "inventory"}, {("not_reported", None)})
        single = next(s for s in bench.summarize(lines) if s["arm"] == "single")
        chain = next(s for s in bench.summarize(lines) if s["arm"] == "delegated_levels")
        self.assertEqual(single["total_tokens"]["median"], 100)
        self.assertIsNone(chain["total_tokens"], "a run with an unknown count has no total")


class Reports(Fixture):
    def test_a_small_sample_is_called_small(self):
        lines, _ = self.run_bench(reps=2)
        self.assertIn("The smallest arm has 2 runs", bench.report(lines))
        self.assertIn("does not tell the arms apart on quality", bench.report(lines))

    def test_a_report_is_saved_as_markdown_and_as_one_html_file(self):
        self.run_bench()
        self.assertEqual(bench.main(["report", str(self.out), "--save", str(self.repo / "r")]), 0)
        text, page = (self.repo / "r.md").read_text(), (self.repo / "r.html").read_text()
        self.assertIn("| single | 1 | 1 of 1 |", text)
        self.assertIn("<td>single</td><td>1</td><td>1 of 1</td>", page)
        self.assertNotRegex(page, r"(src|href)=|<script")

    def test_benches_are_never_pooled(self):
        lines, _ = self.run_bench()
        other = [{**line, "bench_id": "second"} for line in lines]
        self.assertEqual([s["runs"] for s in bench.summarize(lines + other)], [1, 1])

    def test_the_idle_agent_is_subtracted_from_every_call_of_its_own_bench(self):
        lines, _ = self.run_bench(arms=("handoffs_one_level",))
        idle = {"schema_version": "bench-baseline.v1", "bench_id": "test", "recorded_on": "d", "kind": "agent_with_tools", "model": "m", "tool_uses": 3, "total_tokens": 10, "duration_ms": 1}
        found = bench.summarize(lines + [idle])[0]
        self.assertEqual(found["total_tokens"]["median"] - found["tokens_above_idle_agent"]["median"], 50)

    def test_a_line_that_breaks_the_schema_is_refused_on_write_and_on_read(self):
        lines, _ = self.run_bench()
        before = self.out.read_text()
        for change in ({"extra": 1}, {"attempt": 0}, {"handoff": "carrier"}, {"duration_ms": "9"}, {"schema_version": "v9"}):
            with self.assertRaises(bench.BenchError):
                bench.append(self.out, [{**lines[0], **change}])
        self.assertEqual(self.out.read_text(), before)
        self.out.write_text(before + "{}\n")
        with self.assertRaisesRegex(bench.BenchError, r"out\.jsonl:2"):
            bench.read_records([self.out])

    def test_recording_appends(self):
        self.run_bench()
        first = self.out.read_text()
        self.run_bench()
        self.assertTrue(self.out.read_text().startswith(first))
        self.assertGreater(len(self.out.read_text()), len(first))

    def test_the_recorded_results_are_valid(self):
        for path in sorted((ROOT / "bench/results").glob("*.jsonl")):
            self.assertTrue(bench.read_records([path]), path)

    def test_a_case_that_cannot_run_yet_says_why(self):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = bench.main(["run", "--runner", "fake", "--cases", "queue-reply", "--bench-id", "x", "--out", str(self.out)])
        self.assertEqual(code, 2)
        self.assertRegex(err.getvalue(), "cannot run yet")
        self.assertFalse(self.out.exists())


class Cohort(unittest.TestCase):
    """A small manifest and hand-made task records. Every number here is made up."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()
        self.out = self.folder / "tasks.jsonl"
        self.doc = json.loads(EXAMPLE.read_text())
        keep = {"repair-1": "a", "review-1": "b", "protected-file-1": "control"}
        self.doc["tasks"] = [{**t, "id": keep[t["id"]], "formatting": "not_required"} for t in self.doc["tasks"] if t["id"] in keep]
        self.doc.update(repetitions=1, purpose="measurement")
        self.doc["comparisons"] = self.doc["comparisons"][:1]
        self.freeze()

    def freeze(self):
        path = self.folder / "manifest.json"
        path.write_text(json.dumps(self.doc))
        self.manifest, self.digest = bench.load_manifest(path)
        self.path = path

    def task(self, task, arm, outcome="ACCEPTED", tokens=100, complete=True, rep=1, ended="completed", **facts):
        t = bench.blank_task(self.manifest, self.digest, task, arm, rep, "2026-12-25")
        t["requests"].update(total=1, implementation=1)
        t["usage"].update({k: {"known": None, "missing_requests": 1} for k in ("logical_input_tokens", "evaluated_input_tokens", "cache_read_tokens", "cache_write_tokens", "output_tokens")},
                          source="provider", total={"known": tokens, "complete": complete})
        t["verdict"].update(decided_by="v", independent=True)
        pins = {**bench.named(self.manifest, "tasks", task)["pins"], **bench.named(self.manifest, "arms", arm)["pins"], "hardware_id": "example-computer"}
        bench.add_facts(t, {"cache_state": "cold", "pins": pins, **facts})
        t = bench.conclude(t, outcome, "because", ended, clean=True)
        self.assertEqual(bench.check_line(t, bench.load_schemas()), [])
        return t

    def card(self, *tasks):
        return bench.scorecard(self.manifest, self.digest, list(tasks))

    def arm(self, name, *tasks):
        return next(a for a in self.card(*tasks)["arms"] if a["arm"] == name)

    def controls(self):
        return [self.task("control", a) for a in ("lexical", "graph")]

    def full(self, **graph_b):
        return [self.task("a", "lexical", tokens=200), self.task("b", "lexical", tokens=400), self.task("a", "graph", tokens=100), self.task("b", "graph", **{"tokens": 200, **graph_b}), *self.controls()]

    # The manifest.

    def test_a_manifest_that_breaks_a_rule_is_refused(self):
        def broken(change):
            doc = copy.deepcopy(self.doc)
            change(doc)
            return bench.check_line(doc, bench.load_schemas())
        self.assertEqual(broken(lambda d: None), [])
        for message, change in {
            "has no base_commit": lambda d: d["tasks"][0]["pins"].update(base_commit=None),
            "is unavailable and gives no reason": lambda d: d["tasks"][0].update(availability="unavailable"),
            "is unsupported and gives no reason": lambda d: d["arms"][2].update(reason=None),
            "would use a paid provider": lambda d: d["arms"][0].update(cost_class="metered"),
            "is not False": lambda d: d.update(paid_compute=True),
            "not a SHA-256": lambda d: d["tasks"][0]["pins"].update(contract_sha256="abc"),
            "lists a twice": lambda d: d["tasks"][1].update(id="a"),
            "does not name two arms": lambda d: d["comparisons"][0].update(candidate="nobody"),
            "but the arms differ in": lambda d: d["arms"][1]["pins"].update(quantization="q8"),
        }.items():
            self.assertRegex(" ".join(map(str, broken(change))), message)

    def test_a_historical_arm_may_name_a_paid_provider(self):
        self.doc["arms"].append({**self.doc["arms"][0], "id": "old", "evidence": "historical", "cost_class": "metered"})
        self.freeze()

    def test_the_arms_alternate_and_every_cell_is_planned_once(self):
        self.doc["repetitions"] = 2
        self.freeze()
        plan = [(t["id"], a["id"], r) for t, a, r in bench.cells(self.manifest)]
        self.assertEqual(len(plan), len(set(plan)))
        self.assertEqual(len(plan), 18)
        self.assertEqual(len({plan[i][1] for i in (0, 3)}), 2)
        self.assertEqual(plan, [(t["id"], a["id"], r) for t, a, r in bench.cells(self.manifest)])

    # One task.

    def test_a_task_record_that_contradicts_itself_is_refused(self):
        good = self.task("a", "lexical")
        for message, change in {
            "unresolved check": lambda t: t["verdict"].update(required_checks_unresolved=1),
            "independent verdict": lambda t: t["verdict"].update(independent=False),
            "formatting check that is failed": lambda t: t["verdict"].update(formatting="failed"),
            "outside the permitted scope": lambda t: t["patch"].update(files_outside_scope=1),
            "gives no reason": lambda t: t.update(outcome="FAILED", first_pass=False),
            "started and ended disagree": lambda t: t.update(started=False),
            "do not add up": lambda t: t["requests"].update(total=2),
            "does not fit 1 requests": lambda t: t["usage"].update(output_tokens={"known": 0, "missing_requests": 1}),
            "although a request has no count": lambda t: t["usage"].update(total={"known": None, "complete": True}),
            "is billed 0": lambda t: t["billing"].update(billed_usd=0.5),
            "receipt named billing": lambda t: t["billing"].update(cost_class="metered", billed_usd=0.5),
            "digest is not a SHA-256": lambda t: t["receipts"].append({"name": "x", "sha256": "/a/path"}),
            "is not number or null": lambda t: t["resources"].update(energy_joules=float("nan")),
        }.items():
            t = copy.deepcopy(good)
            change(t)
            self.assertRegex(" ".join(bench.check_line(t, bench.load_schemas())), message)

    def test_work_that_passed_is_not_accepted_without_its_formatting_check(self):
        self.doc["tasks"][0]["formatting"] = "required"
        self.freeze()
        seen = {f: self.task("a", "lexical", verdict={"formatting": f})["outcome"] for f in ("passed", "failed", "unknown")}
        self.assertEqual(seen, {"passed": "ACCEPTED", "failed": "FAILED", "unknown": "NOT_RUN"})
        sly = self.task("a", "lexical", verdict={"formatting": "passed"})
        sly["verdict"]["formatting"] = "not_required"
        with self.assertRaisesRegex(bench.BenchError, "without the formatting check"):
            self.card(sly)

    def test_an_open_required_check_from_a_facts_file_is_not_accepted(self):
        t = self.molly("repaired", {"verdict": {"required_checks_unresolved": 2}})
        self.assertEqual((t["outcome"], t["reason"], t["verdict"]["required_checks_unresolved"], t["first_pass"]), ("NOT_RUN", "2 required checks have no result", 2, False))
        self.assertEqual(self.molly("repaired", {"verdict": {"required_checks_unresolved": 0}})["outcome"], "ACCEPTED")
        with self.assertRaisesRegex(bench.BenchError, "not an integer"):
            self.molly("repaired", {"verdict": {"required_checks_unresolved": "2"}})
        self.doc["tasks"][0]["formatting"] = "required"
        self.freeze()
        t = self.task("a", "lexical", verdict={"required_checks_unresolved": 2})
        self.assertEqual((t["outcome"], t["verdict"]["required_checks_unresolved"]), ("NOT_RUN", 3))

    def test_facts_fill_gaps_and_change_nothing_that_was_recorded(self):
        t = self.task("a", "lexical", human={"interventions": 2}, tool_calls=3)
        self.assertEqual((t["human"]["interventions"], t["tool_calls"]), (2, 3))
        for facts in ({"tool_calls": 4}, {"usage": {"source": "provider"}}, {"outcome": "ACCEPTED"}, {"requests": {"total": 9}}, {"human": {"new": 1}}):
            with self.assertRaises(bench.BenchError):
                bench.add_facts(t, facts)

    # Molly's evidence.

    def molly(self, name, facts=None, source=None):
        t = bench.task_from_molly(source or RECORDED / name / "evidence/accounting.json", self.manifest, self.digest, "a", "lexical", 1, "2026-12-25", facts)
        self.assertEqual(bench.check_line(t, bench.load_schemas()), [])
        return t

    def test_a_molly_run_becomes_one_task_with_its_scope_and_times(self):
        t = self.molly("repaired", {"human": {"interventions": 0}})
        self.assertEqual((t["outcome"], t["first_pass"], t["requests"]["implementation"], t["requests"]["repair"]), ("ACCEPTED", False, 1, 1))
        self.assertEqual(t["patch"], {"files": 1, "lines_added": 1, "lines_removed": 6, "files_outside_scope": 0})
        self.assertEqual(t["context"], {"bytes": 582, "omissions": 0, "asked_for": None})
        self.assertEqual((t["time_ms"]["first_useful_result"], t["time_ms"]["end_to_end"], t["time_ms"]["verification"]), (821, 1545, 1372))
        self.assertEqual((t["tool_calls"], t["human"]["interventions"], t["resources"]["peak_rss_bytes"]), (None, 0, None))
        self.assertEqual(t["pins"]["contract_sha256"], hashlib.sha256((RECORDED / "repaired/evidence/task.json").read_bytes()).hexdigest())

    def test_every_recorded_molly_run_keeps_its_outcome(self):
        seen = {p.parent.parent.name: self.molly("", source=p) for p in sorted(RECORDED.glob("*/evidence/accounting.json"))}
        self.assertEqual({k: t["outcome"] for k, t in seen.items()}, {
            "failed-warm-up": "NOT_RUN", "lost-repair-on-a-new-base": "ACCEPTED", "lost-request": "ACCEPTED", "lost-request-and-failed-warm-up": "NOT_RUN", "no-code": "NOT_RUN",
            "no-progress": "FAILED", "out-of-attempts": "FAILED", "repaired": "ACCEPTED", "unavailable-for-the-repair": "NOT_RUN"})
        self.assertTrue(all(t["started"] for t in seen.values()))
        lost = seen["lost-request-and-failed-warm-up"]
        self.assertEqual((lost["requests"]["interrupted"], lost["usage"]["total"]), (1, {"known": None, "complete": False}))
        # The lost request, and the warm-up of each of the two processes.
        self.assertEqual((seen["lost-request"]["requests"]["other"], seen["lost-request"]["usage"]["output_tokens"]["missing_requests"]), (2, 3))
        self.assertEqual({k for k, t in seen.items() if t["first_pass"]}, {"lost-request"})
        self.assertEqual((seen["lost-repair-on-a-new-base"]["first_pass"], seen["lost-repair-on-a-new-base"]["requests"]["repair"]), (False, 1))

    def test_a_fail_or_a_lost_repair_alone_ends_the_first_pass(self):
        implement, lost = {"attempt": 1, "stage": "implement", "outcome": "patch_proposed"}, {"attempt": 2, "stage": "repair", "outcome": "interrupted"}
        verdict = lambda outcome: json.dumps({"event": "verification.verdict", "at_ms": 1, "data": {"attempt": 1, "outcome": outcome}}) + "\n"
        for attempts, events, clean in (([implement], verdict("PASS"), True), ([implement], verdict("FAIL") + verdict("PASS"), False), ([implement, lost], "", False)):
            (self.folder / "events.jsonl").write_text(events)
            self.assertEqual(self.request(doc={"attempts": attempts})["first_pass"], clean)

    def test_a_run_that_lists_no_request_and_no_warm_up_has_no_known_total(self):
        unknown = {"known": None, "complete": False}
        source = self.folder / "accounting.json"
        source.write_text(json.dumps({"outcome": "NOT_RUN", "attempts": []}))
        t = self.molly("", source=source)
        self.assertEqual((t["started"], t["requests"]["total"], t["usage"]["source"], t["usage"]["total"]), (True, 0, "not_reported", unknown))
        t = self.molly("failed-warm-up")
        self.assertEqual((t["requests"]["total"], t["requests"]["other"], t["usage"]["source"], t["usage"]["total"]), (1, 1, "not_reported", unknown))
        source.write_text(json.dumps({"outcome": "NOT_RUN", "attempts": [], "warmups": []}))
        self.assertEqual(self.molly("", source=source)["usage"]["total"], {"known": 0, "complete": True})

    def request(self, **fields):
        source = self.folder / "accounting.json"
        source.write_text(json.dumps({"outcome": "PASS", "attempts": [{"attempt": 1, "stage": "implement", "model": "m", "outcome": "patch_proposed", **fields}], **fields.pop("doc", {})}))
        return self.molly("", source=source)

    def test_a_total_is_whole_only_when_the_cached_prompt_is_accounted_for(self):
        total = lambda **f: self.request(**f)["usage"]["total"]
        self.assertEqual(total(prompt_tokens=100, completion_tokens=10), {"known": 110, "complete": False})
        self.assertEqual(total(prompt_tokens=40, prompt_tokens_cached=60, completion_tokens=10, logical_input_tokens=100, logical_input_tokens_kind="exact"), {"known": 110, "complete": True})
        claude = {"input_tokens": 5, "output_tokens": 7, "cache_read_tokens": 11, "cache_write_tokens": 13}
        self.assertEqual(total(provider="claude-code", usage=claude), {"known": 36, "complete": True})
        self.assertEqual(total(provider="claude-code", usage={**claude, "cache_read_tokens": None}), {"known": 25, "complete": False})
        self.assertTrue(self.request(completion_tokens=1, logical_input_tokens=9, logical_input_tokens_kind="estimate")["usage"]["estimated"])

    def test_the_provider_count_of_the_whole_prompt_comes_before_the_estimate(self):
        guess = {"logical_input_tokens": 700, "logical_input_tokens_kind": "estimate"}
        ollama = {**guess, "provider": "ollama", "completion_tokens": 50}
        usage = lambda **f: [self.request(**f)["usage"][k] for k in ("total", "estimated")]
        warm = {"prompt_tokens": 2462, "prompt_tokens_evaluated": 2462, "prompt_tokens_cached": 2457, "prompt_input_tokens": 2462, "prompt_tokens_uncached": 5}
        self.assertEqual(usage(**ollama, **warm), [{"known": 2512, "complete": True}, False])
        self.assertEqual(usage(**ollama, prompt_tokens_evaluated=6, prompt_input_tokens=None), [{"known": 750, "complete": True}, True])
        claude = {**guess, "provider": "claude-code", "prompt_tokens_evaluated": 5, "completion_tokens": 7}
        self.assertEqual(usage(**claude, prompt_input_tokens=29), [{"known": 36, "complete": True}, False])
        self.assertEqual(usage(**claude, prompt_input_tokens=None), [{"known": 12, "complete": False}, False])

    def test_a_warm_up_without_counts_keeps_the_total_a_lower_bound(self):
        loaded = {"stage": "warmup", "model": "m", "provider": "ollama", "outcome": "loaded", "logical_input_tokens": 0, "logical_input_tokens_kind": "estimate", "completion_tokens": None}
        sent = {"attempt": 1, "stage": "implement", "model": "m", "provider": "ollama", "outcome": "patch_proposed", "prompt_input_tokens": 100, "completion_tokens": 10}
        t = self.request(doc={"attempts": [sent], "warmups": [loaded]})
        self.assertEqual((t["outcome"], t["usage"]["total"]), ("ACCEPTED", {"known": 110, "complete": False}))

    def test_a_routed_request_without_a_known_provider_is_not_billed_as_local(self):
        billing = self.request(provider=None, logical_input_tokens=9, logical_input_tokens_kind="estimate")["billing"]
        self.assertEqual(billing, {"cost_class": "unknown", "billed_usd": None, "price_estimate_usd": None})

    def test_a_price_estimate_is_not_a_bill(self):
        billing = self.request(provider="anthropic-api", billed_cost_usd=0.5, billed_cost_status="reported")["billing"]
        self.assertEqual(billing, {"cost_class": "metered", "billed_usd": None, "price_estimate_usd": 0.5})
        billing = self.request(provider="anthropic-api", usage={"cost_usd": 0.25})["billing"]
        self.assertEqual(billing, {"cost_class": "metered", "billed_usd": None, "price_estimate_usd": 0.25})
        self.assertEqual(self.request()["billing"]["billed_usd"], 0)

    def test_a_warm_up_counts_as_a_request(self):
        source = self.folder / "accounting.json"
        source.write_text(json.dumps({"outcome": "NOT_RUN", "attempts": [], "warmups": [{"stage": "warmup", "model": "m", "prompt_tokens": 3, "completion_tokens": 1}]}))
        t = self.molly("", source=source)
        self.assertEqual((t["requests"]["other"], t["usage"]["total"]), (1, {"known": 4, "complete": False}))

    def test_a_review_does_not_count_against_the_first_pass(self):
        implement, review = {"attempt": 1, "stage": "implement", "outcome": "patch_proposed"}, {"attempt": 1, "stage": "review", "outcome": "reviewed"}
        for attempts, clean in (([implement, review], True), ([implement, {**implement, "attempt": 2}, review], False), ([implement, {**implement, "stage": "repair"}], False)):
            t = self.request(doc={"attempts": attempts})
            self.assertEqual((t["outcome"], t["first_pass"]), ("ACCEPTED", clean))

    def test_blockers_and_replies_are_not_copied(self):
        (self.folder / "verdict.json").write_text(json.dumps({"blockers": ["failing tests: a_private_name"], "stop": {"reason": "attempt_limit", "detail": "a_private_name"}}))
        source = self.folder / "accounting.json"
        source.write_text(json.dumps({"outcome": "NOT_RUN", "attempts": [{"attempt": 1, "stage": "implement", "outcome": "invalid_output", "error": "a_private_name"}]}))
        t = self.molly("", source=source)
        self.assertEqual((t["ended"], t["reason"]), ("budget_stop", "stopped on a budget: attempt_limit"))
        self.assertNotIn("a_private_name", json.dumps(t))

    def test_the_scope_of_a_diff_is_counted_inside_its_hunks(self):
        diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n--- old\n+++ new\n same\ndiff --git a/y b/y\nnew file mode 100644\n--- /dev/null\n+++ b/y\n@@ -0,0 +1 @@\n+z\n"
        self.assertEqual(bench.diff_scope(diff, ["x"]), {"files": 2, "lines_added": 2, "lines_removed": 1, "files_outside_scope": 1})
        self.assertIsNone(bench.diff_scope("diff --git a/x b/y\n", ["x"])["files_outside_scope"])

    # The scorecard.

    def test_consumption_counts_failed_work_and_accepted_work_apart(self):
        a = self.arm("lexical", self.task("a", "lexical", tokens=100), self.task("b", "lexical", "FAILED", tokens=500), *self.controls())
        self.assertEqual((a["started"], a["accepted"], a["failed"], a["success"]["rate"]), (2, 1, 1, 0.5))
        self.assertEqual(a["tokens_per_accepted"], {"value": 600.0, "status": "exact", "estimated": False})
        self.assertEqual(a["accepted_only_tokens"]["known"], 100)
        self.assertEqual((a["controls"]["as_expected"], a["controls"]["tokens"]["known"]), (1, 100))

    def test_no_accepted_task_leaves_the_ratio_undefined(self):
        a = self.arm("lexical", self.task("a", "lexical", "FAILED"), self.task("b", "lexical", "BLOCKED"))
        self.assertEqual(a["tokens_per_accepted"], {"value": None, "status": "undefined", "estimated": False})
        self.assertEqual(a["billed_usd_per_accepted"]["status"], "undefined")
        self.assertEqual((a["blocked"], a["first_pass"]["count"]), (1, 0))

    def test_a_missing_count_makes_a_lower_bound_and_never_a_zero(self):
        some = self.arm("lexical", self.task("a", "lexical"), self.task("b", "lexical", "NOT_RUN", tokens=None, complete=False, ended="interrupted"))
        self.assertEqual(some["tokens_per_accepted"], {"value": 100.0, "status": "lower_bound", "estimated": False})
        self.assertEqual((some["not_run_after_start"], some["cohort_tokens"]["tasks_incomplete"]), (1, 1))
        none = self.arm("lexical", self.task("a", "lexical", tokens=None, complete=False), self.task("b", "lexical", tokens=None, complete=False))
        self.assertEqual((none["cohort_tokens"]["known"], none["tokens_per_accepted"]["status"]), (None, "unknown"))

    def test_a_ratio_made_of_estimates_says_so(self):
        tasks = [self.task("a", "lexical"), self.task("b", "lexical"), *self.controls()]
        self.assertNotIn("(estimate)", bench.scorecard_text(self.card(*tasks)))
        tasks[1]["usage"]["estimated"] = True
        card = self.card(*tasks)
        self.assertEqual(card["arms"][0]["tokens_per_accepted"]["status"], "exact")
        self.assertTrue(card["arms"][0]["tokens_per_accepted"]["estimated"])
        self.assertIn("| lexical | 200 (estimate) | 100 (estimate) |", bench.scorecard_text(card))

    def lost(self, task, arm, ended="timed_out", facts=None):
        t = bench.started_without_evidence(self.manifest, self.digest, task, arm, 1, "2026-12-25", "killed", ended, facts)
        self.assertEqual(bench.check_line(t, bench.load_schemas()), [])
        return t

    def test_a_started_run_without_evidence_counts_and_makes_a_lower_bound(self):
        for ended in ("timed_out", "interrupted", "abandoned", "unknown"):
            t = self.lost("b", "lexical", ended, {"human": {"interventions": 1}, "verdict": {"independent": True, "decided_by": "v", "required_checks_unresolved": 0}})
            self.assertEqual((t["started"], t["outcome"], t["ended"], t["first_pass"], t["human"]["interventions"]), (True, "NOT_RUN", ended, False, 1))
            self.assertEqual((t["requests"]["total"], t["requests"]["interrupted"], t["usage"]["total"]), (1, 1, {"known": None, "complete": False}))
            self.assertEqual(t["usage"]["output_tokens"], {"known": None, "missing_requests": 1})
        a = self.arm("lexical", self.task("a", "lexical"), t)
        self.assertEqual((a["started"], a["not_run_after_start"], a["tokens_per_accepted"]["value"], a["tokens_per_accepted"]["status"]), (2, 1, 100.0, "lower_bound"))
        with self.assertRaisesRegex(bench.BenchError, "may not set outcome"):
            self.lost("b", "lexical", facts={"outcome": "ACCEPTED"})
        c = self.card(*self.full()[:3], self.lost("b", "graph"), *self.controls())["comparisons"][0]
        self.assertEqual(c["tokens"]["reason"], "the candidate was accepted less often than the baseline")

    def test_a_cell_without_a_record_is_named_and_withholds_the_ratio(self):
        card = self.card(self.task("a", "lexical"))
        self.assertFalse(card["complete"])
        self.assertIn("b, lexical, repetition 1", card["not_recorded"])
        self.assertFalse([n for n in card["not_recorded"] if "persistent" in n])
        self.assertEqual(card["arms"][0]["tokens_per_accepted"]["status"], "unknown")

    def test_records_that_were_not_planned_are_refused(self):
        t = self.task("a", "lexical")
        for message, lines in {"recorded twice": [t, t], "another manifest": [{**t, "manifest_sha256": "0" * 64}], "not planned": [{**t, "repetition": 2}], "no task": [{**t, "task": "z"}],
                               "cannot run": [{**t, "arm": "persistent"}]}.items():
            with self.assertRaisesRegex(bench.BenchError, message):
                self.card(*lines)

    def test_a_saving_needs_matched_pairs_that_both_arms_completed(self):
        c = self.card(*self.full())["comparisons"][0]
        self.assertEqual((c["matched"], c["both_accepted"], c["tokens"]["percent_saved"]), (2, 2, 50.0))
        self.assertEqual(c["end_to_end_ms"]["reason"], "2 of 2 pairs have no complete count")
        c = self.card(*self.full(outcome="FAILED"))["comparisons"][0]
        self.assertEqual((c["acceptance_rate_difference"], c["tokens"]["percent_saved"], c["tokens"]["reason"]), (-0.5, None, "the candidate was accepted less often than the baseline"))
        c = self.card(*self.full(complete=False))["comparisons"][0]
        self.assertEqual((c["tokens"]["percent_saved"], c["tokens"]["reason"]), (None, "1 of 2 pairs have no complete count"))

    def test_leaving_out_the_record_of_a_failed_run_makes_no_saving(self):
        for gone in (3, 1):
            tasks = self.full(outcome="FAILED") if gone == 3 else self.full()
            del tasks[gone]
            c = self.card(*tasks)["comparisons"][0]
            self.assertEqual((c["both_accepted"], c["pairs"][1]["status"]), (1, "NOT_RUN"))
            for what in ("tokens", "end_to_end_ms"):
                self.assertEqual((c[what]["percent_saved"], c[what]["reason"]), (None, "1 planned runs have no record"))

    def test_a_pair_with_another_model_digest_or_cache_is_not_comparable(self):
        for change, reason in {("pins", "model_digest"): "graph: model_digest is not the one in the manifest", ("pins", "quantization"): "graph: quantization is not recorded", ("cache_state",): "cache_state differs"}.items():
            tasks = self.full()
            odd = copy.deepcopy(tasks[3])
            if change[0] == "pins":
                odd["pins"][change[1]] = None if "not recorded" in reason else "f" * 64
            else:
                odd["cache_state"] = "warm"
            c = self.card(*tasks[:3], odd, *tasks[4:])["comparisons"][0]
            self.assertEqual((c["matched"], c["not_comparable"]), (1, 1))
            self.assertIn(reason, c["pairs"][1]["reasons"])

    def test_a_crash_that_does_not_match_still_withholds_the_saving(self):
        tasks = self.full(outcome="NOT_RUN", ended="interrupted")
        tasks[3]["pins"]["model"] = None
        c = self.card(*tasks)["comparisons"][0]
        self.assertEqual((c["matched"], c["not_comparable"], c["tokens"]["percent_saved"]), (1, 1, None))
        self.assertEqual(c["tokens"]["reason"], "the candidate was accepted less often than the baseline")

    def test_an_arm_that_never_ran_is_not_run_with_its_reason(self):
        tasks = self.full()
        tasks[3] = bench.not_started(self.manifest, self.digest, "b", "graph", 1, "2026-12-25", "no memory left")
        c = self.card(*tasks)["comparisons"][0]
        self.assertEqual((c["pairs"][1]["status"], c["pairs"][1]["reasons"]), ("NOT_RUN", ["graph: no memory left"]))
        self.assertEqual((c["tokens"]["percent_saved"], c["tokens"]["reason"]), (None, "the candidate was accepted less often than the baseline"))

    def test_a_baseline_that_never_ran_gives_the_candidate_no_credit(self):
        self.doc["tasks"].insert(2, {**self.doc["tasks"][1], "id": "c"})
        self.freeze()
        never = lambda task, arm: bench.not_started(self.manifest, self.digest, task, arm, 1, "2026-12-25", "no memory left")
        tasks = [*self.full(), never("c", "lexical"), self.task("c", "graph")]
        self.assertEqual(self.card(*tasks)["comparisons"][0]["tokens"]["percent_saved"], 50.0)
        tasks = [*self.full(outcome="FAILED"), never("c", "lexical"), self.task("c", "graph")]
        self.assertEqual(self.card(*tasks)["comparisons"][0]["tokens"]["reason"], "the candidate was accepted less often than the baseline")

    def test_a_p95_needs_twenty_values(self):
        self.assertIsNone(bench.measured(list(range(1, 20)))["p95"])
        self.assertEqual(bench.measured([*range(1, 21), None]), {"measured": 20, "unknown": 1, "median": 10.5, "p95": 19, "sum": 210})

    # The commands.

    def command(self, *words):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = bench.main([str(w) for w in words])
        return code, out.getvalue() + err.getvalue()

    def test_the_commands_record_and_score_a_cohort(self):
        cell = ("--manifest", self.path, "--arm", "lexical", "--repetition", 1, "--out", self.out)
        facts = self.folder / "facts.json"
        facts.write_text(json.dumps({"human": {"interventions": 1}}))
        self.assertEqual(self.command("import-task", RECORDED / "repaired/evidence/accounting.json", "--task", "a", "--facts", facts, *cell)[0], 0)
        self.assertEqual(self.command("import-task", "--not-started", "no memory left", "--task", "b", *cell)[0], 0)
        lost = ("import-task", "--started-without-evidence", "killed", "--task", "control", *cell)
        self.assertEqual(self.command(*lost, "--ended", "timed_out", "--facts", facts)[0], 0)
        for wrong in (("import-task", "--task", "b", *cell), lost, ("import-task", "--not-started", "x", "--ended", "unknown", "--task", "b", *cell),
                      ("import-task", "--not-started", "x", "--facts", facts, "--task", "b", *cell), (*lost, "--ended", "unknown", "--not-started", "x")):
            self.assertEqual(self.command(*wrong)[0], 2)
        for text in ('[{"tool_calls": 1}]', "[]", "null"):
            facts.write_text(text)
            for words in (("import-task", RECORDED / "repaired/evidence/accounting.json", "--task", "a", *cell), ("tasks", self.out, "--manifest", self.path, "--out", self.out)):
                code, said = self.command(*words, "--facts", facts)
                self.assertEqual((code, "is not a JSON object" in said), (2, True))
        self.assertEqual(self.command("validate", self.path, self.out), (0, "4 lines are valid\n"))
        code, text = self.command("scorecard", self.path, self.out)
        self.assertEqual(code, 0)
        self.assertIn("planned cells have no record", text)
        self.assertIn("persistent, repetition 1: NOT_RUN, arm persistent: no persistent worker exists", self.command("manifest", self.path)[1])

    def test_the_example_cohort_gives_the_documented_scorecard(self):
        self.assertEqual(self.command("scorecard", EXAMPLE, EXAMPLE.with_suffix(".tasks.jsonl"), "--save", self.folder / "card")[0], 0)
        card, text = json.loads((self.folder / "card.json").read_text()), (self.folder / "card.md").read_text()
        self.assertEqual(bench.check_line(card, bench.load_schemas()), [])
        self.assertTrue(card["complete"])
        self.assertEqual([(a["started"], a["accepted"], a["tokens_per_accepted"]["status"]) for a in card["arms"]], [(8, 5, "exact"), (8, 7, "lower_bound"), (0, 0, "undefined")])
        self.assertIn("Synthetic: these records test the instruments.", text)
        self.assertIn("16.2% (-10.0% to 25.0%) over 4 pairs", text)
        self.assertIn("Synthetic", (self.folder / "card.html").read_text())


class FakeCohort(Fixture):
    """The whole path with the fake runner: bench runs, task records and a scorecard, with no model."""

    def test_fake_runs_become_tasks_and_a_scorecard(self):
        example = json.loads(EXAMPLE.read_text())
        ticket, control = ({**t, "formatting": "not_required"} for t in (example["tasks"][0], example["tasks"][-1]))
        arm = {**example["arms"][0], "harness": "molly_bench", "cost_class": "none", "pins": dict.fromkeys(bench.ARM_PINS)}
        doc = {**example, "bench_id": "test", "repetitions": 1, "comparisons": [], "tasks": [{**ticket, "id": "small"}, {**control, "id": "stuck"}],
               "arms": [{**arm, "id": "single"}, {**arm, "id": "handoffs_one_level"}]}
        self.write("manifest.json", json.dumps(doc))
        manifest, digest = bench.load_manifest(self.repo / "manifest.json")
        lines, _ = self.run_bench(arms=("single", "handoffs_one_level"), cases=("small", "stuck"))
        ids = {(line["arm"], line["case"]): line["run_id"] for line in lines}
        one = ids["single", "small"]
        facts = {"shared": {"cache_state": "cold"}, "runs": {one: {"human": {"interventions": 1}}, ids["single", "stuck"]: {"human": {"interventions": 0}}}}
        tasks = list(bench.tasks_from_records(lines, manifest, digest, facts))
        self.assertEqual({t["cache_state"] for t in tasks}, {"cold"})
        self.assertEqual({t["run_id"]: t["human"]["interventions"] for t in tasks}, {**dict.fromkeys(ids.values()), one: 1, ids["single", "stuck"]: 0})
        closed = {t["run_id"]: t["outcome"] for t in tasks}
        open_check = {t["run_id"]: t["outcome"] for t in bench.tasks_from_records(lines, manifest, digest, {"runs": {one: {"verdict": {"required_checks_unresolved": 1}}}})}
        self.assertEqual((closed[one], open_check), ("ACCEPTED", {**closed, one: "NOT_RUN"}))
        for wrong in ({"human": {"interventions": 1}}, {"shared": {"human": {"interventions": 1}}}, {"shared": {"verdict": {"required_checks_unresolved": 1}}},
                      {"runs": {"no-such-run": {}}}, {"runs": {one: []}}, {"runs": []}):
            with self.assertRaises(bench.BenchError):
                list(bench.tasks_from_records(lines, manifest, digest, wrong))
        twice = lines + [{**line, "bench_id": "other"} for line in lines]
        with self.assertRaisesRegex(bench.BenchError, "fits 2 runs"):
            list(bench.tasks_from_records(twice, manifest, digest, {"runs": {one: {}}}))
        bench.append(self.repo / "tasks.jsonl", tasks)
        card = bench.scorecard(manifest, digest, bench.read_records([self.repo / "tasks.jsonl"]))
        self.assertTrue(card["complete"])
        single = card["arms"][0]
        self.assertEqual((single["accepted"], single["first_pass"]["count"], single["controls"]["as_expected"]), (1, 1, 1))
        self.assertTrue(single["cohort_tokens"]["estimated"])
        self.assertEqual((single["metrics"]["tool_calls"]["sum"], single["metrics"]["human_interventions"]["sum"], single["metrics"]["patch_files"]["sum"]), (0, 1, 1))
        self.assertEqual(single["billed_usd_per_accepted"], {"value": 0.0, "status": "exact"})

    def test_a_blocked_or_repaired_run_keeps_what_happened(self):
        example = json.loads(EXAMPLE.read_text())
        doc = {**example, "comparisons": [], "tasks": [{**example["tasks"][0], "id": "small", "formatting": "not_required"}], "arms": [{**example["arms"][0], "id": "single"}]}
        self.write("manifest.json", json.dumps(doc))
        cohort = bench.load_manifest(self.repo / "manifest.json")
        lines, _ = self.run_bench(lambda *_: reply("blocked"))
        self.assertEqual([(t["outcome"], t["reason"]) for t in bench.tasks_from_records(lines, *cohort)], [("BLOCKED", "the run stopped: blocked")])

        def script(step, home, case):
            script.calls += 1
            self.fix(home)
            return reply() if script.calls > 1 else "not json"
        script.calls = 0
        self.out.unlink()
        lines, _ = self.run_bench(script)
        task, = bench.tasks_from_records(lines, *cohort)
        self.assertEqual((task["outcome"], task["first_pass"], task["requests"]["repair"]), ("ACCEPTED", False, 1))

    def test_another_try_at_a_step_that_is_not_the_work_keeps_the_first_pass(self):
        example = json.loads(EXAMPLE.read_text())
        doc = {**example, "comparisons": [], "tasks": [{**example["tasks"][0], "id": "small", "formatting": "not_required"}], "arms": [{**example["arms"][0], "id": "handoffs_one_level"}]}
        self.write("manifest.json", json.dumps(doc))

        def script(step, home, case):
            script.steps.append(step)
            if step == "fix":
                self.fix(home)
            return "not json" if script.steps == ["statement"] else reply()
        script.steps = []
        lines, _ = self.run_bench(script, arms=("handoffs_one_level",))
        task, = bench.tasks_from_records(lines, *bench.load_manifest(self.repo / "manifest.json"))
        self.assertEqual(script.steps[:2], ["statement", "statement"])
        self.assertEqual((task["outcome"], task["first_pass"], task["requests"]["repair"]), ("ACCEPTED", True, 0))


if __name__ == "__main__":
    unittest.main()
