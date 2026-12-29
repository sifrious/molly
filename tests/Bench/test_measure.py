"""Tests for bench/measure.py. They start only Python, and molly-core when MOLLY_CORE_BIN names one."""

import contextlib
import hashlib
import importlib.util
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("measure", ROOT / "bench/measure.py")
measure = importlib.util.module_from_spec(spec)
spec.loader.exec_module(measure)

REPAIRED = ROOT / "crates/molly-run/fixtures/recorded/repaired"


def python(code):
    return [sys.executable, "-c", code]


class Folder(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)


class RunTest(Folder):
    def test_a_run_reports_time_cpu_and_memory(self):
        found = measure.run_once(python("sum(range(20_000_000))"))

        self.assertEqual("ok", found["outcome"])
        self.assertGreater(found["wall_ms"], 0)
        self.assertGreater(found["user_cpu_ms"], 0)
        self.assertGreater(found["peak_rss_bytes"], 1_000_000)

    def test_peak_memory_follows_what_the_process_holds(self):
        small = measure.run_once(python("x = 1"))
        large = measure.run_once(python("x = b'a' * (200 * 1024 * 1024)"))

        self.assertGreater(large["peak_rss_bytes"] - small["peak_rss_bytes"], 150 * 1024 * 1024)

    def test_a_failing_exit_and_a_wrong_output_are_failures(self):
        failed = measure.run_once(python("raise SystemExit(3)"))
        wrong = measure.run_once(python("print('no')"), expect=lambda out: None if out == b"yes\n" else "not yes")

        self.assertEqual(("failed", 3), (failed["outcome"], failed["exit_code"]))
        self.assertEqual(("failed", "not yes"), (wrong["outcome"], wrong["why"]))

    def test_a_run_past_its_time_is_killed_and_counted(self):
        found = measure.run_once(python("import time; time.sleep(30)"), timeout=0.2)

        self.assertEqual("timeout", found["outcome"])
        self.assertLess(found["wall_ms"], 10_000)

    def test_a_missing_program_is_one_line(self):
        with self.assertRaisesRegex(measure.ProbeError, "cannot start nothing"):
            measure.run_once([str(self.folder / "nothing")])


class StatisticsTest(unittest.TestCase):
    def test_percentiles_are_measured_values_and_p95_needs_twenty(self):
        self.assertEqual(10, measure.percentile(range(1, 21), 50))
        self.assertEqual(19, measure.percentile(range(1, 21), 95))
        self.assertEqual(19, measure.spread(list(range(1, 21)))["p95"])
        self.assertIsNone(measure.spread(list(range(1, 20)))["p95"])

    def test_no_successful_run_leaves_figures_null(self):
        found = measure.summarize([measure.run_once(python("raise SystemExit(1)"))])

        self.assertEqual((1, 0, 1), (found["started"], found["ok"], found["failed"]))
        self.assertIsNone(found["wall_ms"]["p50"])
        self.assertIsNone(found["peak_rss_bytes"]["max"])


class ConcurrencyTest(Folder):
    def test_runs_overlap_up_to_the_level_and_no_further(self):
        log = self.folder / "log"
        code = (f"import os, time\n"
                f"def note(c): os.write(os.open({str(log)!r}, os.O_WRONLY | os.O_APPEND | os.O_CREAT), c)\n"
                f"note(b'+'); time.sleep(0.5); note(b'-')\n")

        found = measure.concurrent_runs(python(code), 3, 6)

        running = peak = 0
        for mark in log.read_text():
            running += 1 if mark == "+" else -1
            peak = max(peak, running)
        self.assertEqual((6, 3), (found["ok"], found["concurrency"]))
        self.assertGreater(peak, 1)
        self.assertLessEqual(peak, 3)

    def test_the_level_is_bounded(self):
        for level in (0, measure.MAX_CONCURRENCY + 1):
            with self.assertRaises(measure.ProbeError):
                measure.concurrent_runs(python(""), level, 1)


class JournalTest(Folder):
    def grown(self, copies):
        return measure.grow_journal(REPAIRED / "journal.jsonl", copies)

    def test_a_grown_journal_keeps_its_chain_and_digests(self):
        source = measure.read_journal(REPAIRED / "journal.jsonl")
        lines = self.grown(5)
        entries = [json.loads(line) for line in lines]

        previous = ""
        for seq, (line, entry) in enumerate(zip(lines, entries)):
            self.assertEqual((seq, previous), (entry["seq"], entry["prev_sha256"]))
            previous = hashlib.sha256(line.encode()).hexdigest()
            if entry["phase"] == "result":
                body = json.dumps(entry["result"], separators=(",", ":"), ensure_ascii=False)
                self.assertEqual(entry["result_sha256"], hashlib.sha256(body.encode()).hexdigest())
        commands = sum("command" in e and e["command"] != "conclude" for e in source)
        self.assertEqual(len(source) + 4 * commands, len(entries))
        self.assertEqual("conclude", entries[-1]["command"])
        self.assertEqual(1, sum(e.get("command") == "conclude" and e["phase"] == "result" for e in entries))

    def test_one_copy_has_the_entries_of_the_source(self):
        self.assertEqual(len(measure.read_journal(REPAIRED / "journal.jsonl")), len(self.grown(1)))

    def test_a_journal_without_commands_cannot_grow(self):
        empty = self.folder / "journal.jsonl"
        empty.write_text('{"phase":"started"}\n')

        with self.assertRaises(measure.ProbeError):
            measure.grow_journal(empty, 2)

    def test_a_journal_status_that_means_unread_is_a_failure(self):
        check = measure.expect_run("r")

        self.assertIsNone(check(b'{"run_id":"r","status":"passed"}'))
        self.assertIn("journal_too_large", check(b'{"run_id":"r","status":"journal_too_large"}'))
        self.assertIsNotNone(check(b'{"run_id":"other","status":"passed"}'))
        self.assertIsNotNone(check(b"not json"))
        self.assertEqual("output is not a JSON object", check(b"[1]"))

    def test_a_line_separator_inside_a_string_does_not_split_a_line(self):
        journal = self.folder / "journal.jsonl"
        journal.write_bytes('{"note":"a\u2028b\u2029c\x85d"}\n'.encode("utf-8"))

        self.assertEqual([{"note": "a\u2028b\u2029c\x85d"}], measure.read_journal(journal))

    def test_a_recorded_folder_without_evidence_is_refused(self):
        (self.folder / "journal.jsonl").write_bytes((REPAIRED / "journal.jsonl").read_bytes())

        with self.assertRaisesRegex(measure.ProbeError, "no evidence folder"):
            measure.journal_arms(sys.executable, self.folder, [1], 1, [1], 1, 10.0)


class StageTest(unittest.TestCase):
    def entry(self, phase, at_ms, epoch=1, attempt=1):
        return {"phase": phase, "command": "verify", "inputs": {"attempt": attempt}, "at_ms": at_ms, "epoch": epoch}

    def test_completed_commands_are_timed_and_lost_ones_are_unknown(self):
        found = measure.stage_times([
            self.entry("intent", 10), self.entry("result", 40),
            self.entry("intent", 50, attempt=2), self.entry("interrupted", 90, epoch=2, attempt=2),
            self.entry("intent", 100, epoch=2, attempt=3),
        ])

        self.assertEqual({"verify": {"completed": 1, "total_ms": 30, "unknown": 2}}, found)

    def test_nothing_completed_has_no_total(self):
        self.assertIsNone(measure.stage_times([self.entry("intent", 10)])["verify"]["total_ms"])

    def test_a_command_without_a_whole_number_time_is_unknown(self):
        untimed = self.entry("result", 40)
        del untimed["at_ms"]

        found = measure.stage_times([
            self.entry("intent", 10), untimed,
            self.entry("intent", "50", attempt=2), self.entry("result", 90, attempt=2),
        ])

        self.assertEqual({"verify": {"completed": 0, "total_ms": None, "unknown": 2}}, found)

    def test_a_result_from_another_epoch_does_not_close_an_intent(self):
        found = measure.stage_times([self.entry("intent", 10), self.entry("result", 40, epoch=2)])

        self.assertEqual({"verify": {"completed": 0, "total_ms": None, "unknown": 1}}, found)

    def test_a_result_timed_before_its_intent_is_unknown(self):
        found = measure.stage_times([self.entry("intent", 50), self.entry("result", 10)])

        self.assertEqual({"verify": {"completed": 0, "total_ms": None, "unknown": 1}}, found)

    def test_a_recorded_run_has_a_time_for_each_stage(self):
        found = measure.stage_times(measure.read_journal(REPAIRED / "journal.jsonl"))

        self.assertEqual(2, found["model_request"]["completed"])
        self.assertTrue(all(stage["unknown"] == 0 for stage in found.values()))


class FootprintTest(Folder):
    def test_sizes_are_summed_links_are_not_followed_and_missing_is_null(self):
        build = self.folder / "build"
        (build / "sub").mkdir(parents=True)
        (build / "a").write_bytes(b"12345")
        (build / "sub/b").write_bytes(b"123")
        (build / "link").symlink_to(build / "sub")

        found, missing = measure.footprint([build, self.folder / "none"])

        self.assertEqual(3, found["files"])
        self.assertEqual(8 + (build / "link").lstat().st_size, found["bytes"])
        self.assertEqual((None, None, "not found"), (missing["bytes"], missing["files"], missing["reason"]))

    @unittest.skipIf(not hasattr(os, "geteuid") or os.geteuid() == 0, "needs a user that file modes apply to")
    def test_a_folder_that_cannot_be_read_leaves_the_size_null(self):
        build = self.folder / "build"
        (build / "no").mkdir(parents=True)
        (build / "no/f").write_bytes(b"123")
        self.addCleanup((build / "no").chmod, 0o700)

        # 0o000 cannot be listed; 0o400 can be listed, but its files cannot be sized.
        for mode, unread in ((0o000, "no"), (0o400, "f")):
            (build / "no").chmod(mode)

            found, = measure.footprint([build])

            self.assertEqual({"name": "build", "bytes": None, "files": None, "reason": f"cannot read {unread}"}, found)


class CommandLineTest(Folder):
    def run_main(self, *args):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            code = measure.main(list(args))
        return code, out.getvalue()

    def test_the_report_names_no_folder_and_lists_what_it_did_not_run(self):
        saved = self.folder / "report.json"

        code, text = self.run_main("command", "--reps", "2", "--runs", "2", "--concurrency", "1,2",
                                   "--out", str(saved), "--", sys.executable, "-c", "pass")

        found = json.loads(text)
        self.assertEqual(0, code)
        self.assertEqual(found, json.loads(saved.read_text()))
        self.assertEqual(2, found["result"]["repeated"]["ok"])
        self.assertEqual([1, 2], [g["concurrency"] for g in found["result"]["concurrent"]])
        self.assertIn("persistent_worker", [arm["arm"] for arm in found["not_run"]])
        self.assertNotIn(str(Path(sys.executable).parent), text)

    def test_the_program_is_read_only_after_the_timed_runs(self):
        calls = []

        def noted(name):
            real = getattr(measure, name)

            def call(*args, **options):
                calls.append(name)
                return real(*args, **options)
            return mock.patch.object(measure, name, call)

        with noted("run_once"), noted("program_identity"):
            code, text = self.run_main("command", "--reps", "1", "--runs", "1", "--concurrency", "1",
                                       "--", sys.executable, "-c", "pass")

        self.assertEqual(0, code)
        self.assertEqual(["run_once"] * 3 + ["program_identity"], calls)
        self.assertEqual(Path(sys.executable).name, json.loads(text)["program"]["name"])

    def test_a_journal_line_that_is_not_an_object_is_refused(self):
        journal = self.folder / "journal.jsonl"
        journal.write_text("[1]\n")

        code, text = self.run_main("stages", str(journal))

        self.assertEqual((2, ""), (code, text))

    def test_a_report_that_cannot_be_saved_is_exit_two_and_still_printed(self):
        code, text = self.run_main("footprint", str(self.folder), "--out", str(self.folder / "none/report.json"))

        self.assertEqual((2, "footprint"), (code, json.loads(text)["mode"]))

    def test_a_failed_run_gives_exit_one_and_a_bad_setting_exit_two(self):
        failed, _ = self.run_main("command", "--reps", "1", "--runs", "1", "--concurrency", "1",
                                  "--", sys.executable, "-c", "raise SystemExit(1)")
        refused, _ = self.run_main("command", "--reps", "0", "--", sys.executable)

        self.assertEqual((1, 2), (failed, refused))


@unittest.skipUnless(os.environ.get("MOLLY_CORE_BIN"), "set MOLLY_CORE_BIN to a built molly-core")
class MollyCoreTest(unittest.TestCase):
    def test_molly_core_reads_the_grown_journals_and_refuses_one_over_its_limit(self):
        small, large = measure.journal_arms(os.environ["MOLLY_CORE_BIN"], REPAIRED, [50, 1000], 1, [2], 2, 60.0)

        self.assertEqual((1, 0), (small["repeated"]["ok"], small["repeated"]["failed"]), small["repeated"]["failures"])
        self.assertEqual(2, small["concurrent"][0]["ok"])
        self.assertGreater(large["journal_bytes"], 4 * 1024 * 1024)
        self.assertEqual(["run status journal_too_large"], large["repeated"]["failures"])


if __name__ == "__main__":
    unittest.main()
