"""Recorder that lets the Claude lanes record ticket attempts as durable workflows (MME-10180).

Off unless MOLLY_DURABLE_WORKFLOWS is 1, true, yes or on. Every call is best effort:
a recorder failure never raises into the runner, and the lanes' queue.sqlite stays
the source of truth until the cutover.

    import durable_recorder as dw
    dw.start(ticket, attempt)                 # at the start of a ticket attempt
    dw.steps_from_loop_result(ticket, attempt, loop_result_path)  # after loop-result.json exists
    dw.step(ticket, attempt, "fix", "failed", "tests failed")
    dw.complete(ticket, attempt, "completed") # or "failed"
"""
import json
import os
import shutil
import subprocess
from pathlib import Path

STEPS = [
    "hypothesis", "evidence", "statement", "inventory", "fix", "system_check",
    "plan_comparison", "drafts", "publish", "monitor", "compare", "follow_up",
]
RUNNER = "claude-lanes"


def enabled() -> bool:
    return os.environ.get("MOLLY_DURABLE_WORKFLOWS", "").strip().lower() in ("1", "true", "yes", "on")


def binary() -> str | None:
    explicit = os.environ.get("MOLLY_WORKFLOWS_BIN")
    if explicit:
        return explicit
    found = shutil.which("molly-workflows")
    if found:
        return found
    local = Path.home() / ".local" / "bin" / "molly-workflows"
    return str(local) if local.exists() else None


def _call(*args: str) -> bool:
    if not enabled():
        return False
    exe = binary()
    if not exe:
        return False
    try:
        res = subprocess.run([exe, *args], capture_output=True, text=True, timeout=60)
        return res.returncode == 0
    except Exception:
        return False


def migrate() -> bool:
    return _call("migrate", "--no-interaction")


def start(ticket: str, attempt: int = 1, runner: str = RUNNER) -> bool:
    return _call("workflow:start", "--ticket", ticket, "--attempt", str(attempt), "--runner", runner)


def step(ticket: str, attempt: int, name: str, status: str = "completed", detail: str | None = None, runner: str = RUNNER) -> bool:
    args = ["workflow:step", "--ticket", ticket, "--attempt", str(attempt), "--runner", runner, "--step", name, "--status", status]
    if detail:
        args += ["--detail", detail[:500]]
    return _call(*args)


def complete(ticket: str, attempt: int = 1, status: str = "completed", detail: str | None = None, runner: str = RUNNER) -> bool:
    args = ["workflow:complete", "--ticket", ticket, "--attempt", str(attempt), "--runner", runner, "--status", status]
    if detail:
        args += ["--detail", detail[:500]]
    return _call(*args)


def steps_from_loop_result(ticket: str, attempt: int, loop_result_path, runner: str = RUNNER) -> int:
    """Record each of the 12 steps found in a loop-result.json. Returns how many were recorded."""
    if not enabled():
        return 0
    try:
        doc = json.loads(Path(loop_result_path).read_text(encoding="utf-8"))
        entries = doc.get("run", {}).get("entries", [])
    except Exception:
        return 0
    recorded = 0
    seen = []
    for e in entries:
        if isinstance(e, dict) and e.get("entry") == "handoff" and isinstance(e.get("record"), dict):
            name = e["record"].get("step")
            if name in STEPS and name not in seen:
                seen.append(name)
    for name in [s for s in STEPS if s in seen]:
        if step(ticket, attempt, name, runner=runner):
            recorded += 1
    return recorded
