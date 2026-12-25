"""Tests for bench/molly_bench.py. Nothing here calls a model or the network."""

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


if __name__ == "__main__":
    unittest.main()
