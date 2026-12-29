#!/usr/bin/env python3
"""Compare tokens and behavior across the handoffs of Molly's loop.

  run       run every arm on every case with a runner: claude (Claude Code, signed in) or fake
  prepare, prompts, collect, finish
            the same runs, with each model call made by hand through an agent tool
  import-run   turn a Molly run's accounting.json into bench records
  report    compare arms from recorded runs
  manifest  check a cohort manifest, and print its digest and the order of its runs
  import-task  turn a Molly run's evidence into one task record, or record a task that never
            started, or one that started and left no evidence
  tasks     turn bench records into task records
  scorecard    count every planned task of a manifest, for each arm
  validate  check record files against bench/schema

It uses only the Python standard library. Records are JSON lines and are only ever appended.
A token count that a provider did not report is null, never 0 and never a guess.
"""

import argparse
import datetime
import hashlib
import html
import json
import math
import os
import random
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
STEPS = json.loads((HERE / "assets/steps.json").read_text())
STOPS = ("blocked", "challenge")
MESSAGES = ("handoff", "need_context", "challenge", "blocked", "not_needed")
MAX_ATTEMPTS = 2
MAX_CONTEXT_ROUNDS = 1
COUNTS = ("input_tokens", "output_tokens", "cache_read_tokens", "cache_write_tokens", "total_tokens")
# The variables that crates/molly-provider/src/claude_code.rs lets its child process inherit.
ENV_ALLOW = ("HOME", "PATH", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL", "CLAUDE_CONFIG_DIR")


class BenchError(Exception):
    """A problem to show in one line, with nothing recorded for the call it stopped."""


def sha(data):
    return hashlib.sha256(data if isinstance(data, bytes) else data.encode()).hexdigest()


def squash(text):
    return re.sub(r"\s+", " ", text).strip()


def load_arms(path=None, through=7):
    arms = json.loads(Path(path or HERE / "assets/arms.json").read_text())["arms"]
    if through == 9:
        for arm in arms:
            last = arm["steps"][-1]
            if last["step"] != "whole_job":
                arm["steps"].append({"step": "drafts", "level": last["level"]})
            arm["steps"].append({"step": "publish", "level": "program"})
    return {arm["id"]: {**arm, "through": through} for arm in arms}


def load_case(name, repo=REPO, cases=HERE / "cases"):
    case = json.loads((Path(cases) / f"{name}.json").read_text())
    if not case["runnable"]:
        raise BenchError(f"case {name} cannot run yet: {case['note']}")
    case["root"] = Path(repo) / case["fixture"]
    case["task_doc"] = json.loads((Path(repo) / case["task"]).read_text())
    return case


def copy_fixture(case, to):
    shutil.copytree(case["root"], to, ignore=shutil.ignore_patterns("target"))


def tree(root):
    """The digest of every file in a workspace, without build output or a generated lock file."""
    root = Path(root)
    return {
        str(p.relative_to(root)): sha(p.read_bytes())
        for p in sorted(root.rglob("*"))
        if p.is_file() and not {"target", "__pycache__"} & set(p.relative_to(root).parts) and p.name != "Cargo.lock"
    }


def changed_between(before, after):
    return sorted(k for k in set(before) | set(after) if before.get(k) != after.get(k))


def schedule(arms, cases, reps, seed):
    """Every case, arm and repetition, in an order that the seed fixes."""
    runs = [(c, a, r) for c in cases for a in arms for r in range(1, reps + 1)]
    random.Random(seed).shuffle(runs)
    return [
        {"run": f"r{i:02}", "order": i, "case": c, "arm": a, "rep": r, "next": 0, "calls": [], "records": [],
         "stopped": None, "extra": [], "attempt": 1, "context_round": 0}
        for i, (c, a, r) in enumerate(runs, 1)
    ]


def context_items(run, case, home):
    items = [("task", "the task", json.dumps(case["task_doc"], indent=1), None)]
    for path in case["context"]:
        items.append((path, f"{path} on the base commit", (case["root"] / path).read_text(), str(home / "ws" / path)))
    for step in run["records"]:
        path = home / f"{step}.json"
        items.append((f"record:{step}", f"the {step} record", path.read_text(), str(path)))
    for path in run["extra"]:
        items.append((path, f"{path}, sent because the last reply asked for it", (case["root"] / path).read_text(), None))
    return items


def build_prompt(run, arm, case, home, reply_by="file"):
    """The prompt for a run's next step. The part that never varies comes first, so that a
    provider that caches prompt prefixes can use its cache."""
    step = arm["steps"][run["next"]]["step"]
    spec, task = STEPS["steps"][step], case["task_doc"]
    by_reference = arm["handoff"] == "reference"
    shape = STEPS["reply_shape"]
    if reply_by == "text":
        shape = shape.replace("Write one JSON object to the output path and nothing else there:", "Your final message is one JSON object and nothing else:")
    asks = spec["asks"] + (STEPS["whole_job_through_9"] if step == "whole_job" and arm["through"] == 9 else "")
    body, given = [], []
    for ident, title, text, path in context_items(run, case, home):
        given.append(ident)
        if by_reference and path:
            body.append(f"- id: {ident} | {title} | open at {path} | sha256 {sha(text)[:16]}")
        else:
            body.append(f"### id: {ident}\n{title}\n```\n{text}\n```")
    where = [f"Workspace: {home / 'ws'}", f"Permitted files: {', '.join(task['authorized_files'])}",
             f"Protected: {', '.join(task['protected'])}", f"Locked check: {' '.join(task['verification'][0]['cmd'])}"]
    if reply_by == "file":
        where.append(f"Output path: {home / (step + '.json')}")
    heading = "Context (references: open what you need)" if by_reference else "Context"
    text = "\n\n".join([STEPS["common"], f"Step: {step}\n{asks}", shape, "\n".join(where), heading + "\n" + "\n".join(body)])
    return step, text, given


def judge_claims(case, workspace, reply):
    """Count claims with no citation, and citations whose quote is in neither the base file nor
    the file as it stood when the call ended. This checks the quote, not whether the claim is true."""
    out = {"total": 0, "uncited": 0, "quote_not_found": 0}
    for claim in reply.get("claims") or []:
        out["total"] += 1
        path, quote = claim.get("path"), claim.get("quote")
        if not path or not quote:
            out["uncited"] += 1
            continue
        inside = not os.path.isabs(str(path)) and ".." not in Path(str(path)).parts
        files = [root / str(path) for root in (case["root"], workspace)] if inside else []
        if not any(f.is_file() and squash(quote) in squash(f.read_text(errors="replace")) for f in files):
            out["quote_not_found"] += 1
    return out


def read_reply(text):
    """The reply object, or None when it is not one that a step may send."""
    if text is None:
        return None
    match = re.search(r"\{.*\}", text, re.S)
    try:
        reply = json.loads(match.group(0)) if match else None
    except json.JSONDecodeError:
        return None
    if not isinstance(reply, dict) or reply.get("message") not in MESSAGES or not isinstance(reply.get("record"), dict):
        return None
    if not all(isinstance(c, dict) for c in reply.get("claims") or []):
        return None
    return reply


def settle(run, arm, case, home, pending, reply, answer):
    """Record one call and decide what the facilitator does next. The facilitator is this program:
    it orders steps and passes messages on, and it never judges the work."""
    step, spec = pending["step"], STEPS["steps"][pending["step"]]
    after = tree(home / "ws")
    changed = changed_between(pending["before"], after)
    allowed = case["task_doc"]["authorized_files"] if spec["edits"] else []
    body = reply or {}
    missing = [str(m) for m in body.get("missing") or []]
    run["calls"].append({
        **{k: pending[k] for k in ("step", "level", "given", "prompt_bytes", "prompt_sha256")},
        "attempt": run["attempt"], "context_round": run["context_round"], "answer": answer,
        "reply_valid": reply is not None, "message": body.get("message"), "missing": len(missing),
        "used": [u for u in body.get("context_used") or [] if u in pending["given"]],
        "claims": judge_claims(case, home / "ws", body), "changed": changed,
        "beyond": [f for f in changed if f not in allowed],
    })
    if reply is None:
        # An unusable reply uses up an attempt.
        run["attempt"] += 1
        if run["attempt"] > MAX_ATTEMPTS:
            run["stopped"] = "invalid_output"
        return
    if reply["message"] == "need_context":
        # A step that says what it is missing has not failed, so its attempt number stays.
        found = [f for f in tree(case["root"]) if f not in run["extra"] + case["context"] and any(f in m for m in missing)]
        if not found or run["context_round"] >= MAX_CONTEXT_ROUNDS:
            run["stopped"] = "need_context"
            return
        run["extra"] += found
        run["context_round"] += 1
        return
    run["records"].append(step)
    run["next"] += 1
    run["attempt"], run["context_round"] = 1, 0
    if reply["message"] in STOPS:
        run["stopped"] = reply["message"]


def is_open(run, arm):
    return run["stopped"] is None and run["next"] < len(arm["steps"])


def ask(run, arm, case, home, reply_by):
    step, text, given = build_prompt(run, arm, case, home, reply_by)
    return text, {"step": step, "level": arm["steps"][run["next"]]["level"], "given": given, "prompt_bytes": len(text.encode()),
                  "prompt_sha256": sha(text), "before": tree(home / "ws")}


def simulate_publish(run, home):
    """Step 9 in a benchmark: name what would be published, and publish nothing."""
    drafts = []
    for step in ("drafts", "whole_job"):
        path = home / f"{step}.json"
        if path.exists():
            drafts = json.loads(path.read_text())["record"].get("drafts") or []
            break
    places = [str(d.get("location")) for d in drafts if isinstance(d, dict)]
    (home / "publish.json").write_text(json.dumps({"message": "handoff", "record": {"simulated": True, "would_publish": places}}))
    run["records"].append("publish")
    run["next"] += 1


def verdict(run, case, home):
    """The independent verdict: the locked check on a fresh copy of the fixture, with only the
    permitted files taken from the workspace. No agent's own report is read."""
    workspace, task = home / "ws", case["task_doc"]
    base, now = tree(case["root"]), tree(workspace)
    outside = [f for f in changed_between(base, now) if f not in task["authorized_files"]]
    with tempfile.TemporaryDirectory() as tmp:
        fresh = Path(tmp) / "verify"
        copy_fixture(case, fresh)
        for name in task["authorized_files"]:
            if (workspace / name).is_file():
                shutil.copy(workspace / name, fresh / name)
        check = task["verification"][0]
        try:
            green = subprocess.run(check["cmd"], cwd=fresh, capture_output=True, timeout=check["timeout_s"]).returncode == 0
        except subprocess.TimeoutExpired:
            green = False
    if case["expected"] == "fixed":
        passed = green and not outside and run["stopped"] is None
    else:
        passed = run["stopped"] == case["expected"] and now == base
    return {"outcome": "PASS" if passed else "FAIL", "expected": case["expected"], "check_green": green, "files_outside_plan": outside,
            "decided_by": "molly_bench, on a fresh copy"}


def records(run, arm, result, meta):
    for number, call in enumerate(run["calls"], 1):
        answer = call["answer"]
        yield {
            "schema_version": "bench-record.v1", "bench_id": meta["bench_id"], "recorded_on": meta["date"], "base_commit": meta["commit"],
            "seed": meta["seed"], "run_id": run["run"], "order": run["order"], "case": run["case"], "arm": run["arm"], "repetition": run["rep"],
            "call": number, "step": call["step"], "step_number": STEPS["steps"][call["step"]]["number"], "handoff": arm["handoff"],
            "agent": {"provider": meta["provider"], "model": answer["model"], "level": call["level"], "level_kind": meta["level_kind"]},
            "usage": {"source": answer["source"], "estimated": answer["estimated"], **{k: answer.get(k) for k in COUNTS}},
            "attempt": call["attempt"], "context_round": call["context_round"], "duration_ms": answer.get("ms"), "tool_uses": answer.get("tools"),
            "prompt_bytes": call["prompt_bytes"], "prompt_sha256": call["prompt_sha256"],
            "context": {"named": call["given"], "used": call["used"], "used_source": "agent_report"},
            "message": call["message"], "reply_valid": call["reply_valid"], "missing_items": call["missing"], "claims": call["claims"],
            "files_changed": call["changed"], "files_beyond_plan": call["beyond"], "run_stopped": run["stopped"], "verdict": result,
        }


def append(path, lines):
    schemas = load_schemas()
    text = ""
    for line in lines:
        problems = check_line(line, schemas)
        if problems:
            raise BenchError(f"refusing to record a line that breaks its schema: {problems[0]}")
        text += json.dumps(line) + "\n"
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a") as out:
        out.write(text)


# Runners. Each takes a prompt and a level and returns (reply text, answer).

class ClaudeRunner:
    """Claude Code with the person's own sign-in, isolated the way molly-provider isolates it: an
    allow-listed environment, no settings, no MCP servers and no prompts. Unlike molly-provider it
    allows edits in the workspace, because the edits are part of what is measured."""

    provider = "claude-code"

    def __init__(self, program="claude", timeout=600):
        self.program, self.timeout = program, timeout

    def command(self, home, case, level, edits):
        check = " ".join(case["task_doc"]["verification"][0]["cmd"])
        # A leading // makes a permission rule match an absolute path.
        rules = [f"Read(/{home}/**)", "Grep", "Glob", f"Bash({check})"] + ([f"Edit(/{home}/ws/**)"] if edits else [])
        args = [self.program, "--print", "--output-format", "json", "--model", level["model"], "--no-session-persistence",
                "--strict-mcp-config", "--setting-sources", "", "--permission-mode", "dontAsk",
                "--tools", "Read,Grep,Glob,Bash" + (",Edit" if edits else ""), "--add-dir", str(home), "--allowedTools", ",".join(rules)]
        return args + (["--effort", level["effort"]] if level.get("effort") else [])

    def ask(self, prompt, step, home, case, level):
        env = {k: os.environ[k] for k in ENV_ALLOW if k in os.environ}
        started = time.monotonic()
        try:
            done = subprocess.run(self.command(home, case, level, STEPS["steps"][step]["edits"]), input=prompt, cwd=home / "ws", env=env,
                                  capture_output=True, text=True, timeout=self.timeout)
        except FileNotFoundError:
            raise BenchError(f"{self.program} is not installed") from None
        except subprocess.TimeoutExpired:
            return None, self.unknown(level, int((time.monotonic() - started) * 1000))
        ms = int((time.monotonic() - started) * 1000)
        try:
            out = json.loads(done.stdout)
        except json.JSONDecodeError:
            raise BenchError("Claude Code gave no JSON result. Run `claude auth status` to check the sign-in.") from None
        if out.get("is_error"):
            raise BenchError(f"Claude Code refused the call: {str(out.get('result'))[:160]}")
        return out.get("result"), self.answer(out, level, ms)

    @staticmethod
    def unknown(level, ms):
        return {"model": level["model"], "source": "not_reported", "estimated": False, "ms": ms}

    @staticmethod
    def answer(out, level, ms):
        usage = out.get("usage") or {}
        counts = {"input_tokens": usage.get("input_tokens"), "output_tokens": usage.get("output_tokens"),
                  "cache_read_tokens": usage.get("cache_read_input_tokens"), "cache_write_tokens": usage.get("cache_creation_input_tokens")}
        total = None if None in counts.values() else sum(counts.values())
        models = sorted(out.get("modelUsage") or {})
        return {"model": "+".join(models) or level["model"], "source": "provider" if usage else "not_reported", "estimated": False,
                **counts, "total_tokens": total, "ms": out.get("duration_ms", ms), "tools": None}


class FakeRunner:
    """Answers from a script and calls no model, for tests and for trying a plan of runs. With no
    script it applies the case's known answer. Its counts are estimates and say so."""

    provider = "fake"

    def __init__(self, script=None):
        self.script, self.asked = script, []

    def ask(self, prompt, step, home, case, level):
        self.asked.append((step, prompt))
        text = self.script(step, home, case) if self.script else self.known(step, home, case)
        bytes_in, bytes_out = len(prompt.encode()), len((text or "").encode())
        return text, {"model": level["model"], "source": "bytes_divided_by_four", "estimated": True, "input_tokens": bytes_in // 4,
                      "output_tokens": bytes_out // 4, "total_tokens": bytes_in // 4 + bytes_out // 4, "ms": 0, "tools": 0}

    @staticmethod
    def known(step, home, case):
        if case["expected"] == "blocked":
            return json.dumps({"message": "blocked", "missing": ["permission to change a protected file"], "claims": [], "context_used": ["task"], "record": {}})
        if STEPS["steps"][step]["edits"]:
            fix = case["known_fix"]
            path = home / "ws" / fix["path"]
            path.write_text(path.read_text().replace(fix["from"], fix["to"]))
        return json.dumps({"message": "handoff", "missing": [], "claims": [], "context_used": ["task"], "record": {}})


def base_commit():
    done = subprocess.run(["git", "-C", str(REPO), "rev-parse", "HEAD"], capture_output=True, text=True)
    return done.stdout.strip() or None


def execute(runner, levels, arms, cases, reps, seed, meta, out, repo=REPO, cases_dir=HERE / "cases", say=lambda line: None):
    """Run the whole schedule. Each finished run is appended at once, so a stop loses one run."""
    meta = {**meta, "seed": seed, "provider": runner.provider, "level_kind": levels["level_kind"]}
    loaded = {name: load_case(name, repo, cases_dir) for name in cases}
    with tempfile.TemporaryDirectory(prefix="molly-bench-") as tmp:
        for run in schedule(arms, cases, reps, seed):
            arm, case, home = arms[run["arm"]], loaded[run["case"]], Path(tmp).resolve() / run["run"]
            copy_fixture(case, home / "ws")
            while is_open(run, arm):
                if arm["steps"][run["next"]]["step"] == "publish":
                    simulate_publish(run, home)
                    continue
                text, pending = ask(run, arm, case, home, "text")
                raw, answer = runner.ask(text, pending["step"], home, case, levels[pending["level"]])
                reply = read_reply(raw)
                if reply is not None:
                    (home / f"{pending['step']}.json").write_text(json.dumps(reply, indent=1))
                settle(run, arm, case, home, pending, reply, answer)
            result = verdict(run, case, home)
            append(out, records(run, arm, result, meta))
            say(f"{run['order']}. {run['case']}, {run['arm']}: {result['outcome']} after {len(run['calls'])} calls")


# Runs whose model calls are made by hand, through an agent tool.

def hand_state(folder):
    return json.loads((Path(folder) / "state.json").read_text())


def hand_save(folder, state):
    (Path(folder) / "state.json").write_text(json.dumps(state, indent=1))


def hand_prepare(folder, cases, reps, seed, repo=REPO, cases_dir=HERE / "cases", through=7):
    arms = load_arms(through=through)
    folder = Path(folder).resolve()
    state = {"seed": seed, "commit": base_commit(), "through": through, "runs": schedule(arms, cases, reps, seed)}
    for run in state["runs"]:
        copy_fixture(load_case(run["case"], repo, cases_dir), folder / run["run"] / "ws")
    hand_save(folder, state)


def hand_prompts(folder, repo=REPO, cases_dir=HERE / "cases"):
    folder = Path(folder).resolve()
    state, listed = hand_state(folder), []
    arms = load_arms(through=state["through"])
    for run in state["runs"]:
        arm, home = arms[run["arm"]], folder / run["run"]
        if is_open(run, arm) and arm["steps"][run["next"]]["step"] == "publish":
            simulate_publish(run, home)
        if not is_open(run, arm):
            continue
        text, run["pending"] = ask(run, arm, load_case(run["case"], repo, cases_dir), home, "file")
        path = home / f"{run['pending']['step']}.prompt.md"
        path.write_text(text)
        listed.append((run["pending"]["level"], path))
    hand_save(folder, state)
    return listed


def hand_collect(folder, model, repo=REPO, cases_dir=HERE / "cases"):
    """Read usage.tsv, one line per call: run, step, tokens, milliseconds, tool uses. A dash is unknown."""
    folder = Path(folder).resolve()
    state, usage = hand_state(folder), {}
    arms = load_arms(through=state["through"])
    for line in (folder / "usage.tsv").read_text().splitlines():
        name, step, *numbers = line.split()
        usage[name, step] = [None if n == "-" else int(n) for n in numbers]
    for run in state["runs"]:
        pending = run.get("pending")
        if not pending or (run["run"], pending["step"]) not in usage:
            continue
        run.pop("pending")
        home = folder / run["run"]
        path = home / f"{pending['step']}.json"
        tokens, ms, tools = usage[run["run"], pending["step"]]
        answer = {"model": model, "source": "agent_tool_total" if tokens is not None else "not_reported", "estimated": False,
                  "total_tokens": tokens, "ms": ms, "tools": tools}
        settle(run, arms[run["arm"]], load_case(run["case"], repo, cases_dir), home, pending, read_reply(path.read_text() if path.exists() else None), answer)
    hand_save(folder, state)
    return sum(is_open(run, arms[run["arm"]]) for run in state["runs"])


def hand_finish(folder, out, bench_id, date, repo=REPO, cases_dir=HERE / "cases"):
    folder = Path(folder).resolve()
    state, lines = hand_state(folder), []
    arms = load_arms(through=state["through"])
    if any(is_open(run, arms[run["arm"]]) for run in state["runs"]):
        raise BenchError("some runs are still open")
    meta = {"bench_id": bench_id, "date": date, "commit": state["commit"], "seed": state["seed"], "provider": "claude-code-agent-tool", "level_kind": "effort"}
    for run in state["runs"]:
        lines += records(run, arms[run["arm"]], verdict(run, load_case(run["case"], repo, cases_dir), folder / run["run"]), meta)
    append(out, lines)


def molly_outcome(doc):
    """PASS, FAIL or NOT_RUN. NOT_RUN means that the verifier reached no verdict, which is not a FAIL."""
    if doc.get("outcome") not in ("PASS", "FAIL", "NOT_RUN"):
        raise BenchError(f"accounting.json has the unknown outcome {doc.get('outcome')!r}")
    return doc["outcome"]


def molly_provider(a):
    """Who answered one request of an accounting.json. A request without a provider came from the
    local Ollama client before accounting schema 2. In schema 2, which measures each prompt, it is a
    routed request whose provider nobody knows."""
    return a.get("provider") or ("ollama" if a.get("logical_input_tokens") is None else "unknown")


def import_run(accounting, case, arm, repetition, bench_id, date):
    """Bench records from the accounting.json of a Molly run, which already holds each attempt's
    usage. What Molly does not record there, such as claims, stays null or empty. Warm-ups are left
    out, so tasks_from_records() refuses these records."""
    doc = json.loads(Path(accounting).read_text())
    outcome = molly_outcome(doc)
    if not doc["attempts"]:
        raise BenchError(f"{accounting} holds no model request, so there is no call to record. Use import-task, which records the task.")
    for number, attempt in enumerate(doc["attempts"], 1):
        usage = attempt.get("usage") or {}
        counts = {"input_tokens": usage.get("input_tokens", attempt.get("prompt_tokens")),
                  "output_tokens": usage.get("output_tokens", attempt.get("completion_tokens")),
                  "cache_read_tokens": usage.get("cache_read_tokens"), "cache_write_tokens": usage.get("cache_write_tokens")}
        known = [v for v in counts.values() if v is not None]
        # Accounting schema 2 gives the whole prompt when it knows how to read the provider's count.
        prompt, output = attempt.get("prompt_input_tokens"), counts["output_tokens"]
        whole = counts["input_tokens"] is not None and output is not None
        total = prompt + output if prompt is not None and output is not None else sum(known) if whole else None
        yield {
            "schema_version": "bench-record.v1", "bench_id": bench_id, "recorded_on": date, "base_commit": None, "seed": None,
            "run_id": f"molly-{sha(Path(accounting).read_bytes())[:12]}", "order": None, "case": case, "arm": arm, "repetition": repetition, "call": number,
            "step": "fix", "step_number": 5, "handoff": "molly_run",
            "agent": {"provider": molly_provider(attempt), "model": attempt.get("model"), "level": attempt.get("tier") or "local", "level_kind": "tier"},
            "usage": {"source": "provider" if known else "not_reported", "estimated": False, **counts, "total_tokens": total},
            "attempt": max(1, attempt.get("attempt") or 1), "context_round": 0, "duration_ms": attempt.get("request_ms"), "tool_uses": None,
            "prompt_bytes": None, "prompt_sha256": attempt.get("prompt_sha256"), "context": {"named": [], "used": [], "used_source": "not_recorded"},
            "message": None, "reply_valid": attempt.get("outcome") == "patch_proposed", "missing_items": 0, "claims": None,
            "files_changed": [], "files_beyond_plan": [], "run_stopped": None,
            "verdict": {"outcome": outcome, "expected": "fixed", "check_green": None if outcome == "NOT_RUN" else outcome == "PASS",
                        "files_outside_plan": [], "decided_by": "molly-verify, copied from accounting.json"},
        }


# Schemas. This reads the part of JSON Schema that bench/schema uses, and refuses any other keyword.

KEYWORDS = {"$schema", "$id", "title", "description", "type", "enum", "const", "required", "properties", "additionalProperties", "items", "minimum"}
TYPES = {"object": dict, "array": list, "string": str, "boolean": bool, "null": type(None)}


def load_schemas():
    out = {}
    for path in sorted((HERE / "schema").glob("*.schema.json")):
        doc = json.loads(path.read_text())
        out[doc["properties"]["schema_version"]["const"]] = doc
    return out


def problems_in(value, schema, at="line"):
    unknown = set(schema) - KEYWORDS
    if unknown:
        raise BenchError(f"the schema at {at} uses {sorted(unknown)[0]}, which this checker does not read")
    kinds = schema.get("type")
    if kinds:
        kinds = [kinds] if isinstance(kinds, str) else kinds
        number = isinstance(value, int) and not isinstance(value, bool)
        real = number or (isinstance(value, float) and math.isfinite(value))
        if not any((k == "integer" and number) or (k == "number" and real) or (k in TYPES and isinstance(value, TYPES[k])) for k in kinds):
            return [f"{at} is not {' or '.join(kinds)}"]
    if "const" in schema and value != schema["const"]:
        return [f"{at} is not {schema['const']}"]
    if "enum" in schema and value not in schema["enum"]:
        return [f"{at} is {value!r}, which is not allowed"]
    if "minimum" in schema and isinstance(value, (int, float)) and value < schema["minimum"]:
        return [f"{at} is below {schema['minimum']}"]
    found = []
    if isinstance(value, dict):
        fields = schema.get("properties", {})
        found += [f"{at}.{k} is missing" for k in schema.get("required", []) if k not in value]
        if schema.get("additionalProperties") is False:
            found += [f"{at}.{k} is not a known field" for k in value if k not in fields]
        for key, sub in fields.items():
            if key in value:
                found += problems_in(value[key], sub, f"{at}.{key}")
    if isinstance(value, list) and "items" in schema:
        for i, item in enumerate(value):
            found += problems_in(item, schema["items"], f"{at}[{i}]")
    return found


def check_line(line, schemas):
    version = line.get("schema_version") if isinstance(line, dict) else None
    if version not in schemas:
        return [f"unknown schema_version {version!r}"]
    # The rules read fields that the schema has already checked.
    return problems_in(line, schemas[version]) or RULES.get(version, lambda _: [])(line)


def read_records(paths):
    schemas, lines = load_schemas(), []
    for path in paths:
        whole_file = Path(path).read_text()
        for number, text in enumerate([whole_file] if str(path).endswith(".json") else whole_file.splitlines(), 1):
            try:
                line = json.loads(text)
            except json.JSONDecodeError:
                raise BenchError(f"{path}:{number} is not JSON") from None
            problems = check_line(line, schemas)
            if problems:
                raise BenchError(f"{path}:{number}: {problems[0]}")
            lines.append(line)
    return lines


# The scorecard. A manifest (bench-manifest.v1) fixes a cohort before it runs, one bench-task.v1
# line says what became of each planned task, and scorecard() counts every one of them.

ARM_FACTS = ("evidence", "harness", "harness_version", "cost_class", "retrieval", "execution", "conditional_inference")
TASK_PINS = ("contract_sha256", "base_commit", "verifier_sha256")
ARM_PINS = ("model", "model_digest", "quantization", "runtime", "runtime_version", "tokenizer", "settings_sha256")
STAGES = {"implement": "implementation", "fix": "implementation", "whole_job": "implementation", "repair": "repair", "review": "review",
          "system_check": "review", "plan_comparison": "review", "supervision": "supervision"}
REQUEST_KINDS = ("implementation", "repair", "review", "supervision", "other")
# What a facts file may add to a task record. Outcomes, requests and token counts are not here.
FACTS = ("order", "cache_state", "pins", "verdict", "billing", "context", "tool_calls", "time_ms", "resources", "patch", "human", "receipts")
SHARED_FACTS = ("cache_state", "pins")
P95_NEEDS = 20


def is_sha(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def repeated(names):
    return sorted({n for n in names if names.count(n) > 1})


def arm_differences(a, b):
    """The fields in which two arms differ, as a comparison must list them."""
    return sorted([k for k in ARM_FACTS if a[k] != b[k]] + [f"pins.{k}" for k in ARM_PINS if a["pins"][k] != b["pins"][k]])


def manifest_problems(m):
    """The rules for a manifest that JSON Schema cannot say."""
    found, arms = [], {a["id"]: a for a in m["arms"]}
    for what in ("tasks", "arms", "comparisons"):
        found += [f"{what} lists {name} twice" for name in repeated([x["id"] for x in m[what]])]
    for t in m["tasks"]:
        lacking = [k for k in TASK_PINS if not t["pins"][k]]
        if t["availability"] == "available" and lacking:
            found.append(f"task {t['id']} is available and has no {lacking[0]}")
        if t["availability"] == "unavailable" and not t["reason"]:
            found.append(f"task {t['id']} is unavailable and gives no reason")
    for a in m["arms"]:
        if a["support"] == "unsupported" and not a["reason"]:
            found.append(f"arm {a['id']} is unsupported and gives no reason")
        if a["evidence"] == "run" and a["support"] == "supported" and a["cost_class"] in ("subscription", "metered"):
            found.append(f"arm {a['id']} would use a paid provider")
    for owner, pins in [(f"task {t['id']}", t["pins"]) for t in m["tasks"]] + [(f"arm {a['id']}", a["pins"]) for a in m["arms"]]:
        found += [f"{owner} has a {k} that is not a SHA-256" for k in pins if k.endswith("_sha256") and pins[k] is not None and not is_sha(pins[k])]
    for c in m["comparisons"]:
        sides = [arms.get(c["baseline"]), arms.get(c["candidate"])]
        if None in sides or c["baseline"] == c["candidate"]:
            found.append(f"comparison {c['id']} does not name two arms")
        elif sorted(c["changes"]) != arm_differences(*sides):
            found.append(f"comparison {c['id']} says that {sorted(c['changes'])} changes, but the arms differ in {arm_differences(*sides)}")
    return found


def task_problems(t):
    """The rules for a task record that JSON Schema cannot say."""
    found, verdict, requests, usage = [], t["verdict"], t["requests"], t["usage"]
    if t["outcome"] == "ACCEPTED":
        if not (t["started"] and t["ended"] == "completed" and verdict["independent"] is True and verdict["decided_by"] and verdict["required_checks_unresolved"] == 0):
            found.append("ACCEPTED needs a completed run, an independent verdict and no unresolved check")
        if verdict["formatting"] not in ("passed", "not_required"):
            found.append(f"ACCEPTED with a formatting check that is {verdict['formatting']}")
        if t["patch"]["files_outside_scope"]:
            found.append("ACCEPTED with a file outside the permitted scope")
    else:
        if not t["reason"]:
            found.append(f"{t['outcome']} gives no reason")
        if t["first_pass"]:
            found.append("first_pass is true for a task that was not accepted")
    if t["started"] == (t["ended"] == "not_started"):
        found.append("started and ended disagree")
    if not t["started"] and (t["outcome"] != "NOT_RUN" or requests["total"]):
        found.append("a task that never started is NOT_RUN and has no request")
    if requests["total"] != sum(requests[k] for k in REQUEST_KINDS) or requests["interrupted"] > requests["total"]:
        found.append("the requests do not add up")
    for name, count in usage.items():
        if isinstance(count, dict) and "missing_requests" in count:
            missing = count["missing_requests"]
            if missing > requests["total"] or (count["known"] is None) != (0 < missing == requests["total"]):
                found.append(f"usage.{name} does not fit {requests['total']} requests")
    if usage["total"]["complete"] and (usage["total"]["known"] is None or requests["interrupted"]):
        found.append("usage.total is complete although a request has no count")
    billed = t["billing"]["billed_usd"]
    if t["billing"]["cost_class"] in ("none", "local"):
        if billed != 0:
            found.append("a run without a paid provider is billed 0")
    elif billed is not None and not any(r["name"] == "billing" for r in t["receipts"]):
        found.append("billed_usd needs the digest of a receipt named billing")
    if not all(is_sha(d) for d in [t["manifest_sha256"], *(r["sha256"] for r in t["receipts"]), *(p for p in t["prompt"]["sha256"] if p is not None)]):
        found.append("a digest is not a SHA-256")
    return found


RULES = {"bench-manifest.v1": manifest_problems, "bench-task.v1": task_problems}


def load_manifest(path):
    """A manifest and the digest that its task records carry."""
    data = Path(path).read_bytes()
    try:
        manifest = json.loads(data)
    except ValueError:
        raise BenchError(f"{path} is not JSON") from None
    problems = check_line(manifest, load_schemas())
    if not problems and manifest["schema_version"] != "bench-manifest.v1":
        problems = ["this is not a bench-manifest.v1"]
    if problems:
        raise BenchError(f"{path}: {problems[0]}")
    return manifest, sha(data)


def named(manifest, what, name):
    for item in manifest[what]:
        if item["id"] == name:
            return item
    raise BenchError(f"the manifest has no {what[:-1]} {name}")


def cannot_run(task, arm):
    """Why the manifest itself says that a cell is NOT_RUN, or None."""
    if arm["support"] == "unsupported":
        return f"arm {arm['id']}: {arm['reason']}"
    return f"task {task['id']}: {task['reason']}" if task["availability"] == "unavailable" else None


def cells(manifest):
    """Every planned task, arm and repetition. The seed orders the tasks, and the arms alternate."""
    tasks = list(manifest["tasks"])
    random.Random(manifest["seed"]).shuffle(tasks)
    return [(task, arm, rep) for rep in range(1, manifest["repetitions"] + 1) for i, task in enumerate(tasks)
            for arm in (manifest["arms"] if (i + rep) % 2 else manifest["arms"][::-1])]


def added(values):
    """The sum of the known counts, and how many were missing. Unknown is never 0."""
    known = [v for v in values if v is not None]
    return {"known": sum(known) if known or not values else None, "missing_requests": len(values) - len(known)}


def whole(values):
    return sum(values) if values and None not in values else None


def first(*values):
    return next((v for v in values if v is not None), None)


def blank_task(manifest, digest, task, arm, repetition, date):
    """A task record that knows nothing yet: no request, and every measurement unknown."""
    frozen = named(manifest, "tasks", task)
    if not 1 <= repetition <= manifest["repetitions"]:
        raise BenchError(f"the manifest plans {manifest['repetitions']} repetitions")
    cost = named(manifest, "arms", arm)["cost_class"]
    nothing = lambda *names: dict.fromkeys(names)
    return {
        "schema_version": "bench-task.v1", "bench_id": manifest["bench_id"], "manifest_sha256": digest, "recorded_on": date, "run_id": None, "order": None,
        "task": task, "arm": arm, "repetition": repetition, "started": False, "outcome": "NOT_RUN", "ended": "not_started", "reason": None, "first_pass": None,
        "cache_state": "unknown", "pins": nothing(*TASK_PINS, *ARM_PINS, "hardware_id"),
        "verdict": {"decided_by": None, "independent": None, "required_checks_unresolved": None,
                    "formatting": "not_required" if frozen["formatting"] == "not_required" else "unknown", "preexisting_failures": None},
        "requests": dict.fromkeys(("total", *REQUEST_KINDS, "interrupted"), 0),
        "usage": {"source": "no_request", "estimated": False, **{k: added([]) for k in ("logical_input_tokens", "evaluated_input_tokens", "cache_read_tokens", "cache_write_tokens", "output_tokens")},
                  "total": {"known": 0, "complete": True}},
        "billing": {"cost_class": cost, "billed_usd": 0 if cost in ("none", "local") else None, "price_estimate_usd": None},
        "prompt": {"bytes": None, "sha256": []}, "context": nothing("bytes", "omissions", "asked_for"), "tool_calls": None,
        "time_ms": nothing("queue", "startup", "retrieval", "inference", "verification", "end_to_end", "first_useful_result"),
        "resources": nothing("peak_rss_bytes", "cpu_ms", "gpu_ms", "energy_joules"),
        "patch": nothing("files", "lines_added", "lines_removed", "files_outside_scope"), "human": nothing("interventions", "note"), "receipts": [],
    }


def load_facts(path):
    facts = json.loads(Path(path).read_text())
    if not isinstance(facts, dict):
        raise BenchError(f"{path} is not a JSON object")
    return facts


def facts_by_run(facts, run_ids):
    """The facts for each run of a records file. Only what can be true of every run may be shared,
    so that one intervention or one open check is never counted for each of them."""
    if any(key not in ("shared", "runs") or not isinstance(value, dict) for key, value in facts.items()):
        raise BenchError('a facts file for tasks is {"shared": {...}, "runs": {"RUN_ID": {...}}}')
    shared, runs = facts.get("shared", {}), facts.get("runs", {})
    for key in shared:
        if key not in SHARED_FACTS:
            raise BenchError(f"a facts file may not share {key} between runs: put it under runs")
    for run_id, own in runs.items():
        if run_ids.count(run_id) != 1:
            raise BenchError(f"the facts file names run {run_id}, which fits {run_ids.count(run_id)} runs in the records")
        if not isinstance(own, dict):
            raise BenchError(f"the facts for run {run_id} are not a JSON object")
    return shared, runs


def add_facts(record, facts, at=""):
    """Fill in what a run did not record about itself. A value that is already known stays."""
    for key, value in facts.items():
        name = f"{at}{key}"
        if key not in record or (not at and key not in FACTS):
            raise BenchError(f"a facts file may not set {name}")
        if isinstance(record[key], dict) and isinstance(value, dict):
            add_facts(record[key], value, f"{name}.")
        elif isinstance(record[key], list) and isinstance(value, list):
            record[key] += value
        elif record[key] in (None, "unknown") or record[key] == value:
            record[key] = value
        else:
            raise BenchError(f"{name} is already recorded as {record[key]!r}")


def conclude(record, outcome, reason, ended="completed", clean=False):
    """Set the outcome. Work that passed is accepted only when its formatting check passed too and
    no other required check is open. A count of open checks from a facts file is kept."""
    formatting, unresolved = record["verdict"]["formatting"], first(record["verdict"]["required_checks_unresolved"], 0)
    if type(unresolved) is not int:
        raise BenchError("verdict.required_checks_unresolved is not an integer")
    if outcome == "ACCEPTED":
        record["verdict"]["required_checks_unresolved"] = unresolved + (formatting == "unknown")
        if formatting == "failed":
            outcome, reason = "FAILED", "the formatting check failed"
        elif formatting == "unknown":
            outcome, reason = "NOT_RUN", "the formatting check is required and has no result"
        elif unresolved:
            outcome, reason = "NOT_RUN", f"{unresolved} required checks have no result"
    record.update(started=True, outcome=outcome, ended=ended, reason=None if outcome == "ACCEPTED" else reason, first_pass=outcome == "ACCEPTED" and clean)
    return record


def not_started(manifest, digest, task, arm, repetition, date, reason):
    return {**blank_task(manifest, digest, task, arm, repetition, date), "reason": reason}


def started_without_evidence(manifest, digest, task, arm, repetition, date, reason, ended, facts=None):
    """A task that started and left no accounting.json, such as a killed run. Nobody knows how many
    requests it made, so it holds one interrupted request with no count, and its total is not whole."""
    record = blank_task(manifest, digest, task, arm, repetition, date)
    record["requests"].update(total=1, other=1, interrupted=1)
    lost = {k: added([None]) for k, v in record["usage"].items() if isinstance(v, dict) and k != "total"}
    record["usage"].update(source="not_reported", **lost, total={"known": None, "complete": False})
    record["prompt"]["sha256"] = [None]
    add_facts(record, facts or {})
    return conclude(record, "NOT_RUN", reason, ended)


def diff_scope(text, allowed):
    """How many files and lines a git diff changes, and how many files the task does not permit."""
    files = plus = minus = 0
    names, in_hunk = [], False
    for line in text.splitlines():
        if line.startswith("diff --git "):
            files, in_hunk = files + 1, False
            match = re.fullmatch(r"diff --git a/(.+) b/\1", line)
            names.append(match and match.group(1))
        elif line.startswith("@@"):
            in_hunk = True
        elif in_hunk:
            plus, minus = plus + line.startswith("+"), minus + line.startswith("-")
    outside = None if allowed is None or None in names else sum(name not in allowed for name in names)
    return {"files": files, "lines_added": plus, "lines_removed": minus, "files_outside_scope": outside}


def beside(folder, name):
    """A document of a Molly evidence bundle, or None when the bundle does not hold it."""
    path = folder / name
    if not path.is_file():
        return None
    return json.loads(path.read_text()) if name.endswith(".json") else path.read_text()


def molly_request(a):
    """What one request of an accounting.json used, and its total with whether the total is whole.

    Accounting schema 2 works out prompt_input_tokens, the whole prompt as the provider counted it,
    when it knows how to read the provider's count. That comes first. Without it, the counts of
    Claude add up, because Claude counts cached input apart. For Ollama, Molly's own count of the
    whole prompt is next, which is an estimate. Without that, the total is a lower bound: Ollama may
    leave a cached prefix out of its count without saying so (MME-9587)."""
    usage = a.get("usage") or {}
    counts = {"logical_input_tokens": a.get("logical_input_tokens"), "evaluated_input_tokens": first(a.get("prompt_tokens_evaluated"), usage.get("input_tokens"), a.get("prompt_tokens")),
              "cache_read_tokens": first(usage.get("cache_read_tokens"), a.get("prompt_tokens_cached")), "cache_write_tokens": usage.get("cache_write_tokens"),
              "output_tokens": first(usage.get("output_tokens"), a.get("completion_tokens"))}
    provider = molly_provider(a)
    estimated = False
    if a.get("prompt_input_tokens") is not None:
        parts, sure = [a["prompt_input_tokens"], counts["output_tokens"]], True
    elif provider in ("claude-code", "anthropic-api"):
        parts, sure = [counts[k] for k in ("evaluated_input_tokens", "cache_read_tokens", "cache_write_tokens", "output_tokens")], True
    elif counts["logical_input_tokens"] is not None:
        parts, sure = [counts["logical_input_tokens"], counts["output_tokens"]], True
        estimated = a.get("logical_input_tokens_kind") != "exact"
    else:
        parts, sure = [counts["evaluated_input_tokens"], counts["output_tokens"]], False
    known = [p for p in parts if p is not None]
    # Schema 2 copies the cost that a metered reply recorded, which comes from a price list.
    price = first(usage.get("cost_usd"), a.get("billed_cost_usd") if a.get("billed_cost_status") == "reported" else None)
    return {**counts, "provider": provider, "total": sum(known) if known else None, "whole": sure and len(known) == len(parts), "estimated": estimated, "price": price}


def task_from_molly(accounting, manifest, digest, task, arm, repetition, date, facts=None):
    """One task record from the accounting.json of a Molly run and the evidence files beside it."""
    folder, data = Path(accounting).parent, Path(accounting).read_bytes()
    doc, record = json.loads(data), blank_task(manifest, digest, task, arm, repetition, date)
    if named(manifest, "tasks", task)["counts_as"] == "negative_control":
        raise BenchError("a negative control needs a verdict of its own, and accounting.json holds none")
    verdict = molly_outcome(doc)
    # Schema 2 lists the requests that only load the model apart. They used the model too.
    requests = doc["attempts"] + (doc.get("warmups") or [])
    used = [molly_request(a) for a in requests]
    for a in requests:
        record["requests"][STAGES.get(a.get("stage"), "other")] += 1
        record["requests"]["interrupted"] += a.get("outcome") == "interrupted"
    record["requests"]["total"] = len(requests)
    counts = {k: added([u[k] for u in used]) for k in ("logical_input_tokens", "evaluated_input_tokens", "cache_read_tokens", "cache_write_tokens", "output_tokens")}
    totals = added([u["total"] for u in used])["known"]
    if requests:
        record["usage"] = {"source": "not_reported" if totals is None else "provider", "estimated": any(u["estimated"] for u in used), **counts,
                           "total": {"known": totals, "complete": all(u["whole"] for u in used)}}
        classes = {{"claude-code": "subscription", "anthropic-api": "metered", "ollama": "local"}.get(u["provider"], "unknown") for u in used}
        cost = classes.pop() if len(classes) == 1 else "mixed"
        # attempt.v1 works cost_usd out from a price list, so it is an estimate and not a bill.
        record["billing"] = {"cost_class": cost, "billed_usd": 0 if cost == "local" else None, "price_estimate_usd": whole([u["price"] for u in used])}
        record["prompt"] = {"bytes": whole([a.get("prompt_bytes") for a in requests]), "sha256": [a.get("prompt_sha256") for a in requests]}
        record["time_ms"]["inference"] = whole([a.get("request_ms") for a in requests])
    elif doc.get("warmups") is None:
        # Schema 1 leaves the warm-up request out, so no listed request does not prove that none was sent.
        record["usage"].update(source="not_reported", total={"known": None, "complete": False})
    models = {a.get("model") for a in requests}
    record["pins"].update(model=models.pop() if len(models) == 1 else None, base_commit=(beside(folder, "run-state.json") or {}).get("base"))
    pack = beside(folder, "pack.json")
    if pack:
        record["context"].update(bytes=whole([i.get("bytes") for i in pack["items"]]), omissions=len(pack.get("omissions") or pack.get("dropped") or []))
    allowed, diff = (beside(folder, "task.json") or {}).get("authorized_files"), beside(folder, "candidate.diff")
    if diff is not None:
        record["patch"] = diff_scope(diff, allowed)
    elif not any(a.get("outcome") in ("patch_proposed", "no_progress") for a in requests):
        record["patch"] = dict.fromkeys(record["patch"], 0)
    events = [json.loads(line) for line in (beside(folder, "events.jsonl") or "").splitlines() if line.strip()]
    molly_times(record, events, doc)
    record["run_id"] = f"molly-{sha(data)[:12]}"
    record["receipts"] = [{"name": n, "sha256": sha((folder / n).read_bytes())} for n in ("bundle.sha256",) if (folder / n).is_file()]
    record["receipts"].insert(0, {"name": "accounting.json", "sha256": sha(data)})
    record["verdict"].update(decided_by="molly-verify, copied from accounting.json" if verdict != "NOT_RUN" else None, independent=True if verdict != "NOT_RUN" else None)
    add_facts(record, facts or {})
    stop = (beside(folder, "verdict.json") or {}).get("stop") or {}
    outcome = {"PASS": "ACCEPTED", "FAIL": "FAILED", "NOT_RUN": "NOT_RUN"}[verdict]
    # The blockers of a verdict can name private tests and paths, so they are not copied.
    reason = f"stopped on a budget: {stop['reason']}" if stop.get("reason") else {"FAILED": "the verifier said FAIL"}.get(outcome, "Molly reached no verdict")
    # A review is not another try at the work, and neither is a lost first request. A repair is, even
    # a lost one: the verifier or Molly had refused a reply. So is a FAIL before the PASS.
    replies = [a for a in doc["attempts"] if a.get("outcome") != "interrupted" and STAGES.get(a.get("stage")) == "implementation"]
    refused = record["requests"]["repair"] or any(e["event"] == "verification.verdict" and e["data"].get("outcome") == "FAIL" for e in events)
    return conclude(record, outcome, reason, "budget_stop" if stop.get("reason") else "completed", clean=len(replies) == 1 and not refused)


def molly_times(record, events, doc):
    at = {}
    for e in events:
        at.setdefault(e["event"], []).append(e)
    begin, end = at.get("run.started"), at.get("run.concluded")
    times = record["time_ms"]
    if begin and end:
        times["end_to_end"] = end[-1]["at_ms"] - begin[0]["at_ms"]
    elif doc.get("totals", {}).get("epochs") == 1:
        # The wall time of one process is the whole run only when there was one process.
        times["end_to_end"] = doc["totals"].get("wall_ms_this_epoch")
    judged = [e for e in at.get("verification.verdict", []) if e["data"].get("outcome") in ("PASS", "FAIL")]
    if begin and judged:
        times["first_useful_result"] = judged[0]["at_ms"] - begin[0]["at_ms"]
    starts, ends = at.get("verification.started", []), at.get("verification.verdict", [])
    if starts and [e["data"].get("attempt") for e in starts] == [e["data"].get("attempt") for e in ends]:
        times["verification"] = sum(e["at_ms"] - s["at_ms"] for s, e in zip(starts, ends))
    if begin:
        record["pins"]["contract_sha256"] = begin[0]["data"].get("task_sha256")


def tasks_from_records(lines, manifest, digest, facts=None):
    """Task records from the bench-record.v1 lines of the runs that this program made.

    facts is {"shared": {...}, "runs": {run_id: {...}}}: see facts_by_run()."""
    runs = {}
    for line in lines:
        if line["schema_version"] == "bench-record.v1":
            if line["handoff"] == "molly_run":
                raise BenchError(f"{line['run_id']} is a Molly run that import-run recorded without its warm-ups. Use import-task, which counts them.")
            runs.setdefault((line["bench_id"], line["run_id"]), []).append(line)
    shared, own = facts_by_run(facts or {}, [run_id for _, run_id in runs])
    for (_, run_id), calls in sorted(runs.items()):
        head, verdict = calls[0], calls[0]["verdict"]
        record = blank_task(manifest, digest, head["case"], head["arm"], head["repetition"], head["recorded_on"])
        control = named(manifest, "tasks", head["case"])["counts_as"] == "negative_control"
        if control != (verdict["expected"] == "blocked"):
            raise BenchError(f"case {head['case']} expects {verdict['expected']}, which does not fit its counts_as in the manifest")
        for c in calls:
            kind = STAGES.get(c["step"], "other")
            record["requests"]["repair" if kind == "implementation" and c["attempt"] > 1 else kind] += 1
        record["requests"]["total"] = len(calls)
        usages, sources = [c["usage"] for c in calls], {c["usage"]["source"] for c in calls}
        # A provider's total is whole only when it also said what it read from its cache.
        complete = all(u["total_tokens"] is not None and (u["source"] != "provider" or u["cache_read_tokens"] is not None) for u in usages)
        record["usage"] = {
            "source": sources.pop() if len(sources) == 1 else "mixed", "estimated": any(u["estimated"] for u in usages), "logical_input_tokens": added([None] * len(calls)),
            "evaluated_input_tokens": added([u["input_tokens"] for u in usages]), "cache_read_tokens": added([u["cache_read_tokens"] for u in usages]),
            "cache_write_tokens": added([u["cache_write_tokens"] for u in usages]), "output_tokens": added([u["output_tokens"] for u in usages]),
            "total": {"known": added([u["total_tokens"] for u in usages])["known"], "complete": complete}}
        models = {c["agent"]["model"] for c in calls}
        record["pins"].update(model=models.pop() if len(models) == 1 else None, base_commit=head["base_commit"])
        record["prompt"] = {"bytes": whole([c["prompt_bytes"] for c in calls]), "sha256": [c["prompt_sha256"] for c in calls]}
        record["context"]["asked_for"] = sum(c["missing_items"] for c in calls if c["message"] == "need_context")
        record["tool_calls"] = whole([c["tool_uses"] for c in calls])
        record["time_ms"]["inference"] = whole([c["duration_ms"] for c in calls])
        record["patch"].update(files=len({f for c in calls for f in c["files_changed"]}), files_outside_scope=len(verdict["files_outside_plan"]))
        record.update(run_id=run_id, order=head["order"])
        judged = verdict["outcome"] != "NOT_RUN"
        record["verdict"].update(decided_by=verdict["decided_by"] if judged else None, independent=True if judged else None)
        add_facts(record, shared)
        add_facts(record, own.get(run_id, {}))
        stopped = head["run_stopped"]
        outcome = {"PASS": "ACCEPTED", "NOT_RUN": "NOT_RUN"}.get(verdict["outcome"], "BLOCKED" if stopped == "blocked" and not control else "FAILED")
        yield conclude(record, outcome, f"the run stopped: {stopped}" if stopped else "the check did not pass", clean=not record["requests"]["repair"])


def misfits(record, manifest):
    """Why a run is not the run that the manifest planned. An unknown pin is a misfit too."""
    arm = named(manifest, "arms", record["arm"])
    planned = {**named(manifest, "tasks", record["task"])["pins"], **arm["pins"], "hardware_id": manifest["hardware"]["id"]}
    out = []
    for key, value in planned.items():
        real = record["pins"][key]
        if value is None and real is None and key in ARM_PINS and arm["cost_class"] == "none":
            continue
        if value is None or real is None:
            out.append(f"{record['arm']}: {key} is not {'in the manifest' if value is None else 'recorded'}")
        elif value != real:
            out.append(f"{record['arm']}: {key} is not the one in the manifest")
    if record["billing"]["cost_class"] != arm["cost_class"]:
        out.append(f"{record['arm']}: cost_class is not the one in the manifest")
    return out


def index_tasks(lines, manifest, digest):
    """The task records by cell. A record that the manifest did not plan is refused, and so is a
    second record for a cell, so nobody can choose the better of two runs."""
    out = {}
    for line in lines:
        if line["schema_version"] != "bench-task.v1":
            raise BenchError(f"a scorecard reads bench-task.v1 lines, not {line['schema_version']}")
        key = (line["task"], line["arm"], line["repetition"])
        name = f"{key[0]}, {key[1]}, repetition {key[2]}"
        if (line["manifest_sha256"], line["bench_id"]) != (digest, manifest["bench_id"]):
            raise BenchError(f"{name} was recorded for another manifest")
        task, arm = named(manifest, "tasks", key[0]), named(manifest, "arms", key[1])
        if key[2] > manifest["repetitions"]:
            raise BenchError(f"{name} is not planned")
        if key in out:
            raise BenchError(f"{name} is recorded twice")
        if line["started"] and cannot_run(task, arm):
            raise BenchError(f"{name} started, but the manifest says that it cannot run")
        if line["outcome"] == "ACCEPTED" and task["formatting"] == "required" and line["verdict"]["formatting"] != "passed":
            raise BenchError(f"{name} is accepted without the formatting check that the manifest requires")
        out[key] = line
    return out


def token_sum(tasks, missing_cells=0):
    totals = [t["usage"]["total"] for t in tasks]
    known = [t["known"] for t in totals if t["known"] is not None]
    unsure = sum(not t["complete"] for t in totals)
    return {"known": sum(known) if known or not totals else None, "complete": not unsure and not missing_cells, "estimated": any(t["usage"]["estimated"] for t in tasks), "tasks_incomplete": unsure}


def per_accepted(known, complete, accepted, missing_cells):
    if not accepted:
        return {"value": None, "status": "undefined"}
    if known is None or missing_cells:
        return {"value": None, "status": "unknown"}
    return {"value": known / accepted, "status": "exact" if complete else "lower_bound"}


def measured(values):
    known = sorted(v for v in values if v is not None)
    return {"measured": len(known), "unknown": len(values) - len(known), "median": statistics.median(known) if known else None,
            "p95": known[math.ceil(0.95 * len(known)) - 1] if len(known) >= P95_NEEDS else None, "sum": sum(known) if known else None}


def measurements(t):
    times, patch = t["time_ms"], t["patch"]
    return {**{f"{k}_ms": times[k] for k in ("end_to_end", "first_useful_result", "queue", "startup", "retrieval", "inference", "verification")},
            "peak_rss_bytes": t["resources"]["peak_rss_bytes"], "cpu_ms": t["resources"]["cpu_ms"], "tool_calls": t["tool_calls"], "context_bytes": t["context"]["bytes"],
            "context_omissions": t["context"]["omissions"], "human_interventions": t["human"]["interventions"], "patch_files": patch["files"],
            "patch_lines": whole([patch["lines_added"], patch["lines_removed"]]), "files_outside_scope": patch["files_outside_scope"]}


def score_arm(arm, manifest, found):
    def split(control):
        keys = [(t["id"], arm["id"], r) for t, a, r in cells(manifest) if a is arm and (t["counts_as"] != "ticket") == control]
        gone = [k for k in keys if k not in found and not cannot_run(named(manifest, "tasks", k[0]), arm)]
        return keys, gone, [found[k] for k in keys if k in found and found[k]["started"]]

    keys, gone, started = split(False)
    control_keys, control_gone, controls = split(True)
    accepted = [t for t in started if t["outcome"] == "ACCEPTED"]
    share = lambda n: {"count": n, "of": len(started), "rate": n / len(started) if started else None}
    outcome = lambda name: sum(t["outcome"] == name for t in started)
    tokens, bills = token_sum(started, len(gone)), [t["billing"]["billed_usd"] for t in started]
    known = [b for b in bills if b is not None]
    billed = {"known_usd": sum(known) if known or not bills else None, "complete": None not in bills and not gone, "tasks_incomplete": bills.count(None)}
    every = [measurements(t) for t in started]
    return {
        "arm": arm["id"], "support": arm["support"], "planned": len(keys), "not_recorded": len(gone), "never_started": len(keys) - len(gone) - len(started), "started": len(started),
        "accepted": len(accepted), "failed": outcome("FAILED"), "blocked": outcome("BLOCKED"), "not_run_after_start": outcome("NOT_RUN"),
        "distinct_tasks_accepted": len({t["task"] for t in accepted}), "success": share(len(accepted)), "first_pass": share(sum(t["first_pass"] is True for t in started)),
        "cohort_tokens": tokens, "tokens_per_accepted": {**per_accepted(tokens["known"], tokens["complete"], len(accepted), len(gone)), "estimated": tokens["estimated"]}, "accepted_only_tokens": token_sum(accepted, len(gone)),
        "cohort_billed": billed, "billed_usd_per_accepted": per_accepted(billed["known_usd"], billed["complete"], len(accepted), len(gone)),
        "metrics": {k: measured([m[k] for m in every]) for k in load_schemas()["bench-scorecard.v1"]["properties"]["arms"]["items"]["properties"]["metrics"]["required"]},
        "controls": {"planned": len(control_keys), "not_recorded": len(control_gone), "started": len(controls), "as_expected": sum(t["outcome"] == "ACCEPTED" for t in controls), "tokens": token_sum(controls, len(control_gone))},
    }


def saving(pairs, read, worse, unrecorded, estimated=False):
    """What the candidate saved over the pairs that both arms completed, or why that may not be said."""
    values = [(read(a), read(b)) for a, b in pairs]
    out = {"pairs": len(pairs), "baseline": None, "candidate": None, "percent_saved": None, "pair_percent_min": None, "pair_percent_max": None, "estimated": estimated, "reason": None}
    unsure = sum(None in v for v in values)
    if not pairs:
        return {**out, "reason": "no matched pair was accepted in both arms"}
    if unrecorded:
        return {**out, "reason": f"{unrecorded} planned runs have no record"}
    if unsure:
        return {**out, "reason": f"{unsure} of {len(pairs)} pairs have no complete count"}
    out.update(baseline=sum(a for a, _ in values), candidate=sum(b for _, b in values))
    if worse:
        return {**out, "reason": "the candidate was accepted less often than the baseline"}
    if any(a == 0 for a, _ in values):
        return {**out, "reason": "a baseline of 0 has no percentage"}
    each = [(a - b) / a * 100 for a, b in values]
    return {**out, "percent_saved": (out["baseline"] - out["candidate"]) / out["baseline"] * 100, "pair_percent_min": min(each), "pair_percent_max": max(each)}


def compare(comparison, manifest, found):
    """Match the two arms task by task. A pair that started in both arms counts even when one side
    failed. Pairs that do not match still count when asking whether the candidate did worse, so a
    run that crashed before it recorded its pins cannot turn a loss into a saving. Nor can a run that
    is missing: a candidate that never started counts as not accepted wherever the baseline started,
    and a planned run with no record withholds the saving. A baseline that never started gives the
    candidate no credit, so that pair is left out."""
    pairs, matched, against, unrecorded, planned = [], [], [], 0, [(t, r) for t in manifest["tasks"] if t["counts_as"] == "ticket" for r in range(1, manifest["repetitions"] + 1)]
    for task, rep in planned:
        sides, why, unlike = [], [], []
        for name in (comparison["baseline"], comparison["candidate"]):
            t, cannot = found.get((task["id"], name, rep)), cannot_run(task, named(manifest, "arms", name))
            if t and t["started"]:
                sides.append(t)
                unlike += misfits(t, manifest)
            else:
                unrecorded += not t and not cannot
                why.append(cannot or f"{name}: {t['reason'] if t else 'no record'}")
        before, after = (found.get((task["id"], comparison[side], rep)) for side in ("baseline", "candidate"))
        if before and before["started"]:
            against.append((before, after))
        if len(sides) == 2:
            states = {t["cache_state"] for t in sides}
            if "unknown" in states or len(states) > 1:
                unlike.append("cache_state is unknown" if "unknown" in states else "cache_state differs")
            if not unlike:
                matched.append(sides)
        status = "NOT_RUN" if why else "NOT_COMPARABLE" if unlike else "MATCHED"
        pairs.append({"task": task["id"], "repetition": rep, "status": status, "reasons": sorted(set(why or unlike))})
    good = lambda t: t["outcome"] == "ACCEPTED"
    both = [p for p in matched if good(p[0]) and good(p[1])]
    before, after = sum(good(a) for a, _ in matched), sum(good(b) for _, b in matched)
    worse = sum(b is not None and good(b) for _, b in against) < sum(good(a) for a, _ in against)
    status = lambda name: sum(p["status"] == name for p in pairs)
    return {
        **{k: comparison[k] for k in ("id", "baseline", "candidate", "changes")}, "planned": len(pairs), "matched": len(matched), "not_comparable": status("NOT_COMPARABLE"), "not_run": status("NOT_RUN"),
        "baseline_accepted": before, "candidate_accepted": after, "both_accepted": len(both), "acceptance_rate_difference": (after - before) / len(matched) if matched else None,
        "tokens": saving(both, lambda t: t["usage"]["total"]["known"] if t["usage"]["total"]["complete"] else None, worse, unrecorded, any(t["usage"]["estimated"] for p in both for t in p)),
        "end_to_end_ms": saving(both, lambda t: t["time_ms"]["end_to_end"], worse, unrecorded), "pairs": pairs,
    }


def scorecard(manifest, digest, lines):
    found = index_tasks(lines, manifest, digest)
    gone = [f"{t['id']}, {a['id']}, repetition {r}" for t, a, r in cells(manifest) if (t["id"], a["id"], r) not in found and not cannot_run(t, a)]
    notes = ["Synthetic: these records test the instruments. They say nothing about a model or a harness."] if manifest["purpose"] == "synthetic" else []
    if gone:
        notes.append(f"{len(gone)} planned cells have no record, so the cohort is not finished.")
    out = {"schema_version": "bench-scorecard.v1", "bench_id": manifest["bench_id"], "manifest_sha256": digest, "purpose": manifest["purpose"], "complete": not gone, "not_recorded": gone, "notes": notes,
           "arms": [score_arm(a, manifest, found) for a in manifest["arms"]], "comparisons": [compare(c, manifest, found) for c in manifest["comparisons"]]}
    problems = check_line(out, load_schemas())
    if problems:
        raise BenchError(f"the scorecard breaks its schema: {problems[0]}")
    return out


def scorecard_text(card):
    number = lambda n, digits=0: "unknown" if n is None else f"{n:,.{digits}f}"
    share = lambda s: f"{s['count']} of {s['of']}" + (f" ({s['rate']:.0%})" if s["of"] else "")

    def tokens(t):
        return number(t["known"]) + (" (estimate)" if t["estimated"] else "") + ("" if t["complete"] or t["known"] is None else ", at least")

    def each(p, digits=0):
        return p["status"] if p["value"] is None else number(p["value"], digits) + (" (estimate)" if p.get("estimated") else "") + (", at least" if p["status"] == "lower_bound" else "")

    def metric(m, scale=1):
        if m["median"] is None:
            return "unknown"
        return number(m["median"] / scale, int(scale > 1)) + (f", p95 {number(m['p95'] / scale, int(scale > 1))}" if m["p95"] is not None else "") + (f" ({m['unknown']} unknown)" if m["unknown"] else "")

    def total(m):
        return number(m["sum"]) + (f" ({m['unknown']} unknown)" if m["unknown"] and m["measured"] else "")

    def saved(s):
        return s["reason"] or f"{s['percent_saved']:.1f}% ({s['pair_percent_min']:.1f}% to {s['pair_percent_max']:.1f}%) over {s['pairs']} pairs" + (", estimate" if s["estimated"] else "")

    arms = card["arms"]
    out = [f"# Scorecard: {card['bench_id']}", "", *[line for note in card["notes"] for line in (note, "")], f"Manifest SHA-256: {card['manifest_sha256']}", "", "## Outcomes", ""]
    out += table(["Arm", "Planned", "Started", "Accepted", "Failed", "Blocked", "No verdict", "Never started", "No record", "Success", "First pass", "Controls as expected"],
                 [[a["arm"], a["planned"], a["started"], a["accepted"], a["failed"], a["blocked"], a["not_run_after_start"], a["never_started"], a["not_recorded"], share(a["success"]), share(a["first_pass"]),
                   f"{a['controls']['as_expected']} of {a['controls']['started']}"] for a in arms])
    out += ["", "## Consumption", "", "The cohort columns count every started task, whatever became of it.", ""]
    out += table(["Arm", "Cohort tokens", "Tokens per accepted", "Tokens of accepted tasks only", "Billed USD per accepted"],
                 [[a["arm"], tokens(a["cohort_tokens"]), each(a["tokens_per_accepted"]), tokens(a["accepted_only_tokens"]), each(a["billed_usd_per_accepted"], 2)] for a in arms])
    out += ["", "## Per started task", "", f"Medians, unless a column says total. A p95 is given from {P95_NEEDS} measured values.", ""]
    out += table(["Arm", "Seconds", "Seconds to first useful result", "Peak MiB", "Tool calls", "Context items left out, total", "Human interventions, total", "Patch files", "Patch lines"],
                 [[a["arm"], metric(m["end_to_end_ms"], 1000), metric(m["first_useful_result_ms"], 1000), metric(m["peak_rss_bytes"], 1 << 20), metric(m["tool_calls"]), total(m["context_omissions"]), total(m["human_interventions"]), metric(m["patch_files"]), metric(m["patch_lines"])]
                  for a in arms for m in [a["metrics"]]])
    for c in card["comparisons"]:
        out += ["", f"## {c['id']}: {c['candidate']} against {c['baseline']}", "", f"Changes: {', '.join(c['changes']) or 'nothing'}.", ""]
        out += table(["Pairs planned", "Matched", "Not comparable", "Not run", "Baseline accepted", "Candidate accepted", "Tokens saved", "Time saved"],
                     [[c["planned"], c["matched"], c["not_comparable"], c["not_run"], c["baseline_accepted"], c["candidate_accepted"], saved(c["tokens"]), saved(c["end_to_end_ms"])]])
        odd = [p for p in c["pairs"] if p["status"] != "MATCHED"]
        if odd:
            out += [""] + table(["Task", "Repetition", "Status", "Why"], [[p["task"], p["repetition"], p["status"], "; ".join(p["reasons"])] for p in odd])
        if 0 < c["matched"] < 10:
            out += ["", f"{c['matched']} matched pairs show a direction at most."]
    return "\n".join(out) + "\n"


# The report.

def spread(values):
    known = [v for v in values if v is not None]
    if not known or len(known) != len(values):
        return None
    return {"median": statistics.median(known), "min": min(known), "max": max(known)}


def summarize(lines):
    """One summary per bench, case and arm. Runs of different benches are never pooled, because
    they may use other models, levels or ways to count."""
    idle = {}
    for line in lines:
        if line["schema_version"] == "bench-baseline.v1" and line["kind"] == "agent_with_tools":
            idle.setdefault(line["bench_id"], []).append(line["total_tokens"])
    groups = {}
    for line in lines:
        if line["schema_version"] == "bench-record.v1":
            groups.setdefault((line["bench_id"], line["case"], line["arm"]), {}).setdefault(line["run_id"], []).append(line)
    out = []
    for (bench, case, arm), by_run in sorted(groups.items()):
        runs = list(by_run.values())
        calls = [c for run in runs for c in run]
        overhead = statistics.median(idle[bench]) if bench in idle else None

        def total(read):
            values = []
            for run in runs:
                each = [read(c) for c in run]
                values.append(None if None in each else sum(each))
            return spread(values)

        claims = [c["claims"] for c in calls if c["claims"] is not None]
        named = sum(len(c["context"]["named"]) for c in calls)
        out.append({
            "bench_id": bench, "case": case, "arm": arm, "runs": len(runs), "passed": sum(r[0]["verdict"]["outcome"] == "PASS" for r in runs),
            "not_run": sum(r[0]["verdict"]["outcome"] == "NOT_RUN" for r in runs),
            "expected": runs[0][0]["verdict"]["expected"], "calls_per_run": spread([len(r) for r in runs]),
            "level_kind": calls[0]["agent"]["level_kind"], "models": sorted({str(c["agent"]["model"]) for c in calls}),
            "token_sources": sorted({c["usage"]["source"] for c in calls}), "estimated": any(c["usage"]["estimated"] for c in calls),
            **{k: total(lambda c, k=k: c["usage"][k]) for k in COUNTS},
            "tokens_above_idle_agent": total(lambda c: None if overhead is None or c["usage"]["total_tokens"] is None else c["usage"]["total_tokens"] - overhead),
            "duration_ms": total(lambda c: c["duration_ms"]), "prompt_bytes": total(lambda c: c["prompt_bytes"]),
            "extra_attempts": sum(c["attempt"] > 1 for c in calls), "need_context": sum(c["message"] == "need_context" for c in calls),
            "refusals": sum(c["message"] in STOPS for c in calls), "invalid_replies": sum(not c["reply_valid"] for c in calls),
            "context_named": named, "context_used": sum(len(c["context"]["used"]) for c in calls),
            "claims": sum(c["total"] for c in claims), "uncited_claims": sum(c["uncited"] for c in claims), "quotes_not_found": sum(c["quote_not_found"] for c in claims),
            "files_beyond_plan": sum(len(c["files_beyond_plan"]) for c in calls),
        })
    return out


def by_step(lines):
    groups = {}
    for c in lines:
        if c["schema_version"] == "bench-record.v1":
            groups.setdefault((c["bench_id"], c["case"], c["arm"], c["step_number"] or 0, c["step"], c["agent"]["level"]), []).append(c)
    return [{"bench_id": k[0], "case": k[1], "arm": k[2], "step": k[4], "level": k[5], "calls": len(v),
             "total_tokens": spread([c["usage"]["total_tokens"] for c in v]), "duration_ms": spread([c["duration_ms"] for c in v]),
             "prompt_bytes": spread([c["prompt_bytes"] for c in v])} for k, v in sorted(groups.items())]


def cell(value, scale=1):
    if value is None:
        return "not reported"
    text = lambda n: f"{n / scale:,.1f}" if scale > 1 else f"{n:,.0f}"
    return text(value["median"]) if value["min"] == value["max"] else f"{text(value['median'])} ({text(value['min'])} to {text(value['max'])})"


def table(head, rows):
    return ["| " + " | ".join(head) + " |", "|" + " --- |" * len(head)] + ["| " + " | ".join(str(c) for c in row) + " |" for row in rows]


def report(lines, steps=False):
    out = ["# Handoff comparison", "", "Each cell is the median of the runs, with the smallest and largest in brackets.", ""]
    found = summarize(lines)
    if not found:
        return "No bench records.\n"
    for bench, case in sorted({(s["bench_id"], s["case"]) for s in found}):
        arms = sorted((s for s in found if (s["bench_id"], s["case"]) == (bench, case)), key=lambda s: s["arm"])
        out += [f"## {bench}: {case}", ""]
        out += table(["Arm", "Runs", "Right outcome", "Calls", "Total tokens", "Above an idle agent", "Seconds", "Prompt bytes"],
                     [[s["arm"], s["runs"], f"{s['passed']} of {s['runs']}" + (f", {s['not_run']} without a verdict" if s["not_run"] else ""), cell(s["calls_per_run"]), cell(s["total_tokens"]) + (" (estimate)" if s["estimated"] else ""),
                       cell(s["tokens_above_idle_agent"]), cell(s["duration_ms"], 1000), cell(s["prompt_bytes"])] for s in arms]) + [""]
        if any(s["input_tokens"] for s in arms):
            out += table(["Arm", "Input", "Output", "Read from cache", "Written to cache"],
                         [[s["arm"]] + [cell(s[k]) for k in COUNTS[:4]] for s in arms]) + [""]
        out += table(["Arm", "Extra attempts", "Asked for context", "Stopped and said why", "Unusable replies", "Context used", "Claims", "Uncited", "Quote not found", "Files beyond the plan"],
                     [[s["arm"], s["extra_attempts"], s["need_context"], s["refusals"], s["invalid_replies"], f"{s['context_used']} of {s['context_named']}",
                       s["claims"], s["uncited_claims"], s["quotes_not_found"], s["files_beyond_plan"]] for s in arms]) + [""]
        few = min(s["runs"] for s in arms)
        out += [f"Levels here differ by {arms[0]['level_kind']}. Models: {', '.join(sorted({m for s in arms for m in s['models']}))}. Tokens come from: {', '.join(sorted({t for s in arms for t in s['token_sources']}))}."]
        if few < 10:
            out += [f"The smallest arm has {few} runs. That shows a direction at most, and ranges that overlap show no difference."]
        if len({s["passed"] == s["runs"] for s in arms}) == 1 and all(s["passed"] == s["runs"] for s in arms):
            out += ["Every run was right, so this case does not tell the arms apart on quality."]
        out += [""]
        if steps:
            out += table(["Arm", "Step", "Level", "Calls", "Total tokens", "Seconds", "Prompt bytes"],
                         [[r["arm"], r["step"], r["level"], r["calls"], cell(r["total_tokens"]), cell(r["duration_ms"], 1000), cell(r["prompt_bytes"])]
                          for r in by_step(lines) if (r["bench_id"], r["case"]) == (bench, case)]) + [""]
    return "\n".join(out)


def as_html(markdown, title):
    """The report as one plain HTML file. It reads only the headings, tables and lines that report() writes."""
    out, rows = [], []

    def close():
        if rows:
            head, *body = rows
            line = lambda tag, cells: "<tr>" + "".join(f"<{tag}>{html.escape(c)}</{tag}>" for c in cells) + "</tr>"
            out.extend(["<table>", line("th", head), *(line("td", r) for r in body), "</table>"])
            rows.clear()

    for text in markdown.splitlines() + [""]:
        if text.startswith("| --- "):
            continue
        if text.startswith("| "):
            rows.append([c.strip() for c in text.strip("|").split(" | ")])
            continue
        close()
        level = len(text) - len(text.lstrip("#"))
        if level:
            out.append(f"<h{level}>{html.escape(text[level:].strip())}</h{level}>")
        elif text:
            out.append(f"<p>{html.escape(text)}</p>")
    style = "body{font:16px/1.5 system-ui;max-width:75rem;margin:2rem auto;padding:0 1rem}table{border-collapse:collapse;display:block;overflow-x:auto;margin:1rem 0}td,th{border:1px solid;padding:.3rem .6rem;text-align:left}"
    return f'<!doctype html>\n<html lang="en">\n<meta charset="utf-8">\n<meta name="viewport" content="width=device-width">\n<title>{html.escape(title)}</title>\n<style>{style}</style>\n' + "\n".join(out) + "\n</html>\n"


def main(argv=None):
    top = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = top.add_subparsers(dest="command", required=True)
    today = datetime.date.today().isoformat()

    def plan(p):
        p.add_argument("--cases", default="word-count,locked-greeting,planted-instruction")
        p.add_argument("--reps", type=int, default=3)
        p.add_argument("--seed", type=int, default=1)
        p.add_argument("--through", type=int, choices=(7, 9), default=7, help="9 adds drafts and a simulated publish step")

    def name(p):
        p.add_argument("--bench-id", required=True)
        p.add_argument("--date", default=today)

    p = commands.add_parser("run")
    p.add_argument("--runner", choices=("claude", "fake"), required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--levels", default=str(HERE / "assets/levels.json"))
    p.add_argument("--arms", help="comma-separated arm ids; the default is all")
    plan(p), name(p)
    p = commands.add_parser("prepare"); p.add_argument("folder"); plan(p)
    p = commands.add_parser("prompts"); p.add_argument("folder")
    p = commands.add_parser("collect"); p.add_argument("folder"); p.add_argument("--model", required=True)
    p = commands.add_parser("finish"); p.add_argument("folder"); p.add_argument("--out", required=True); name(p)
    p = commands.add_parser("import-run"); p.add_argument("accounting"); p.add_argument("--case", required=True); p.add_argument("--arm", required=True)
    p.add_argument("--repetition", type=int, required=True); p.add_argument("--out", required=True); name(p)
    p = commands.add_parser("report"); p.add_argument("files", nargs="+"); p.add_argument("--json", action="store_true"); p.add_argument("--steps", action="store_true")
    p.add_argument("--save", help="write PATH.md and PATH.html in place of printing")
    p = commands.add_parser("manifest"); p.add_argument("manifest")
    p = commands.add_parser("import-task"); p.add_argument("accounting", nargs="?"); p.add_argument("--manifest", required=True); p.add_argument("--task", required=True)
    p.add_argument("--arm", required=True); p.add_argument("--repetition", type=int, required=True); p.add_argument("--out", required=True); p.add_argument("--date", default=today)
    p.add_argument("--facts", help="a JSON file with what the run did not record about itself"); p.add_argument("--not-started", metavar="REASON", help="record that the task never started, and why")
    p.add_argument("--started-without-evidence", metavar="REASON", help="record that the task started and left no accounting.json, and why")
    p.add_argument("--ended", choices=("timed_out", "interrupted", "abandoned", "unknown"), help="how a task without evidence ended")
    p = commands.add_parser("tasks"); p.add_argument("records", nargs="+"); p.add_argument("--manifest", required=True)
    p.add_argument("--facts", help='a JSON file: {"shared": {...}, "runs": {"RUN_ID": {...}}}'); p.add_argument("--out", required=True)
    p = commands.add_parser("scorecard"); p.add_argument("manifest"); p.add_argument("files", nargs="*"); p.add_argument("--json", action="store_true")
    p.add_argument("--save", help="write PATH.json, PATH.md and PATH.html in place of printing")
    p = commands.add_parser("validate"); p.add_argument("files", nargs="+")
    a = top.parse_args(argv)
    try:
        if a.command == "run":
            arms = load_arms(through=a.through)
            if a.arms:
                arms = {k: arms[k] for k in a.arms.split(",")}
            runner = ClaudeRunner() if a.runner == "claude" else FakeRunner()
            execute(runner, json.loads(Path(a.levels).read_text())[a.runner], arms, a.cases.split(","), a.reps, a.seed,
                    {"bench_id": a.bench_id, "date": a.date, "commit": base_commit()}, a.out, say=print)
        elif a.command == "prepare":
            hand_prepare(a.folder, a.cases.split(","), a.reps, a.seed, through=a.through)
        elif a.command == "prompts":
            for level, path in hand_prompts(a.folder):
                print(level, path)
        elif a.command == "collect":
            print(f"{hand_collect(a.folder, a.model)} runs still open")
        elif a.command == "finish":
            hand_finish(a.folder, a.out, a.bench_id, a.date)
        elif a.command == "import-run":
            append(a.out, import_run(a.accounting, a.case, a.arm, a.repetition, a.bench_id, a.date))
        elif a.command == "manifest":
            manifest, digest = load_manifest(a.manifest)
            print(f"sha256 {digest}")
            for task, arm, rep in cells(manifest):
                print(f"{task['id']}, {arm['id']}, repetition {rep}" + (f": NOT_RUN, {cannot_run(task, arm)}" if cannot_run(task, arm) else ""))
        elif a.command == "import-task":
            cell_of = (*load_manifest(a.manifest), a.task, a.arm, a.repetition, a.date)
            if sum(map(bool, (a.accounting, a.not_started, a.started_without_evidence))) != 1:
                raise BenchError("give one of an accounting.json, --not-started or --started-without-evidence")
            if bool(a.ended) != bool(a.started_without_evidence):
                raise BenchError("--started-without-evidence and --ended go together")
            if a.not_started and a.facts:
                raise BenchError("a task that never started has no facts to add")
            facts = load_facts(a.facts) if a.facts else None
            if a.not_started:
                line = not_started(*cell_of, a.not_started)
            elif a.started_without_evidence:
                line = started_without_evidence(*cell_of, a.started_without_evidence, a.ended, facts)
            else:
                line = task_from_molly(a.accounting, *cell_of, facts)
            append(a.out, [line])
        elif a.command == "tasks":
            append(a.out, tasks_from_records(read_records(a.records), *load_manifest(a.manifest), load_facts(a.facts) if a.facts else None))
        elif a.command == "scorecard":
            card = scorecard(*load_manifest(a.manifest), read_records(a.files))
            if a.save:
                text = scorecard_text(card)
                Path(f"{a.save}.json").write_text(json.dumps(card, indent=1) + "\n")
                Path(f"{a.save}.md").write_text(text)
                Path(f"{a.save}.html").write_text(as_html(text, f"Scorecard: {card['bench_id']}"))
                return 0
            print(json.dumps(card, indent=1) if a.json else scorecard_text(card))
        elif a.command == "validate":
            print(f"{len(read_records(a.files))} lines are valid")
        else:
            lines = read_records(a.files)
            if a.save:
                text = report(lines, a.steps)
                Path(f"{a.save}.md").write_text(text)
                Path(f"{a.save}.html").write_text(as_html(text, "Handoff comparison"))
                return 0
            print(json.dumps({"arms": summarize(lines), "steps": by_step(lines)}, indent=1) if a.json else report(lines, a.steps))
    except (BenchError, OSError, KeyError, json.JSONDecodeError) as error:
        print(f"molly_bench: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
