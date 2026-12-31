"""MME-10180: MOLLY_DURABLE_WORKFLOWS on and off, against the molly-workflows binary."""
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import durable_recorder as dw


class RecorderTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.db = self.root / "workflows.sqlite"
        self.binary = os.environ.get("MOLLY_WORKFLOWS_BIN")
        self.assertTrue(self.binary, "set MOLLY_WORKFLOWS_BIN to the molly-workflows binary")
        patcher = mock.patch.dict(os.environ, {
            "MOLLY_WORKFLOWS_BIN": self.binary,
            "MOLLY_WORKFLOW_DB": str(self.db),
            "HOME": str(self.root),
        })
        patcher.start()
        self.addCleanup(patcher.stop)
        self.flag(None)
        self.loop_result = self.root / "loop-result.json"
        self.loop_result.write_text(json.dumps({
            "run": {"entries": [
                {"entry": "handoff", "record": {"step": name}}
                for name in ("hypothesis", "evidence")
            ]}
        }), encoding="utf-8")

    def flag(self, value):
        if value is None:
            os.environ.pop("MOLLY_DURABLE_WORKFLOWS", None)
        else:
            os.environ["MOLLY_DURABLE_WORKFLOWS"] = value

    def migrate(self):
        subprocess.run(
            [self.binary, "migrate", "--no-interaction"],
            check=True, capture_output=True, text=True,
        )

    def query(self, sql, params=()):
        with closing(sqlite3.connect(str(self.db))) as db:
            db.row_factory = sqlite3.Row
            return [dict(row) for row in db.execute(sql, params).fetchall()]

    def snapshot(self):
        tables = self.query("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        result = {}
        for table in tables:
            name = table["name"]
            quoted = '"' + name.replace('"', '""') + '"'
            result[name] = sorted(
                json.dumps(row, sort_keys=True, default=str)
                for row in self.query("SELECT * FROM " + quoted)
            )
        return result

    def run_row(self, run_id):
        return self.query("SELECT * FROM workflow_runs WHERE id = ?", (run_id,))[0]


class DisabledRecorderTest(RecorderTest):
    def exercise(self):
        self.assertFalse(dw.migrate())
        self.assertFalse(dw.start("MME-10180", 1))
        self.assertFalse(dw.start("MME-10180", 2))
        self.assertFalse(dw.step("MME-10180", 1, "fix", "completed", "detail"))
        self.assertFalse(dw.step("MME-10180", 2, "fix", "failed", "detail"))
        self.assertEqual(dw.steps_from_loop_result("MME-10180", 1, self.loop_result), 0)
        self.assertFalse(dw.complete("MME-10180", 1, "completed", "done"))
        self.assertFalse(dw.complete("MME-10180", 2, "failed", "failed"))

    def test_off_records_nothing(self):
        values = (None, "", "0", "false", "no", "off", "disabled")
        for value in values:
            with self.subTest(value=value, database="absent"):
                self.flag(value)
                self.exercise()
                self.assertFalse(self.db.exists())

        self.migrate()
        before = self.snapshot()
        for value in values:
            with self.subTest(value=value, database="migrated"):
                self.flag(value)
                self.exercise()
                self.assertEqual(self.snapshot(), before)
        for table in ("workflow_runs", "molly_workflow_attempts", "workflow_steps", "jobs"):
            self.assertEqual(self.query("SELECT * FROM " + table), [], table)


class EnabledRecorderTest(RecorderTest):
    def test_on_records_runs_and_attempts(self):
        self.flag("1")
        self.assertTrue(dw.migrate())
        values = ("1", "true", "yes", "on")
        step_detail = json.dumps({"findings": ["a finding with unicode: \u2713"] * 100})
        end_detail = json.dumps({"result": ["completed check"] * 100})
        failure_detail = json.dumps({"errors": ["failed check"] * 100})

        for index, value in enumerate(values):
            with self.subTest(value=value):
                self.flag(value)
                ticket = "MME-" + str(20000 + index)
                self.assertTrue(dw.start(ticket, 1))
                self.assertTrue(dw.start(ticket, 1))
                self.assertTrue(dw.start(ticket, 2))

                attempts = self.query(
                    "SELECT * FROM molly_workflow_attempts WHERE ticket = ? ORDER BY attempt",
                    (ticket,),
                )
                self.assertEqual(
                    [(a["runner"], a["ticket"], a["attempt"]) for a in attempts],
                    [("claude-lanes", ticket, 1), ("claude-lanes", ticket, 2)],
                )
                first, second = (a["run_id"] for a in attempts)
                self.assertNotEqual(first, second)

                for run_id, attempt in ((first, 1), (second, 2)):
                    run = self.run_row(run_id)
                    self.assertEqual(run["workflow"], "molly.ticket")
                    self.assertEqual(run["status"], "waiting")
                    self.assertEqual(
                        json.loads(run["input"]),
                        {"ticket": ticket, "attempt": attempt, "runner": "claude-lanes"},
                    )

                self.assertEqual(dw.steps_from_loop_result(ticket, 1, self.loop_result), 2)
                self.assertTrue(dw.step(ticket, 1, "statement", "completed", step_detail))
                self.assertTrue(dw.complete(ticket, 1, "completed", end_detail))
                self.assertTrue(dw.complete(ticket, 2, "failed", failure_detail))

                done = self.run_row(first)
                self.assertEqual(done["status"], "completed")
                output = json.loads(done["output"])
                self.assertEqual(output["detail"], end_detail)
                self.assertEqual(output["steps_recorded"], ["hypothesis", "evidence", "statement"])

                steps = {
                    s["name"]: s
                    for s in self.query(
                        "SELECT * FROM workflow_steps WHERE run_id = ? AND kind = 'step'",
                        (first,),
                    )
                }
                self.assertEqual(set(steps), {"hypothesis", "evidence", "statement"})
                self.assertEqual(json.loads(steps["statement"]["output"])["detail"], step_detail)

                failed = self.run_row(second)
                self.assertEqual(failed["status"], "failed")
                self.assertIn(failure_detail, failed["error"])

        self.assertEqual(len(self.query("SELECT * FROM workflow_runs")), 2 * len(values))
        self.assertEqual(len(self.query("SELECT * FROM molly_workflow_attempts")), 2 * len(values))


if __name__ == "__main__":
    unittest.main()
