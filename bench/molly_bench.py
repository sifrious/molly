#!/usr/bin/env python3
"""Compare tokens and behavior across the handoffs of Molly's twelve step loop.

  run       run every arm on every case with a runner: claude (Claude Code, signed in) or fake
  prepare, prompts, collect, finish
            the same runs, with each model call made by hand through an agent tool
  import-run   turn a Molly run's accounting.json into bench records
  report    compare arms from recorded runs
  validate  check record files against bench/schema

It uses only the Python standard library. Records are JSON lines and are only ever appended.
A token count that a provider did not report is null, never 0 and never a guess.
"""

import argparse
import datetime
import hashlib
import html
import json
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


def import_run(accounting, case, arm, repetition, bench_id, date):
    """Bench records from the accounting.json of a Molly run, which already holds each attempt's
    usage. What Molly does not record there, such as claims, stays null or empty."""
    doc = json.loads(Path(accounting).read_text())
    for number, attempt in enumerate(doc["attempts"], 1):
        usage = attempt.get("usage") or {}
        counts = {"input_tokens": usage.get("input_tokens", attempt.get("prompt_tokens")),
                  "output_tokens": usage.get("output_tokens", attempt.get("completion_tokens")),
                  "cache_read_tokens": usage.get("cache_read_tokens"), "cache_write_tokens": usage.get("cache_write_tokens")}
        known = [v for v in counts.values() if v is not None]
        whole = counts["input_tokens"] is not None and counts["output_tokens"] is not None
        yield {
            "schema_version": "bench-record.v1", "bench_id": bench_id, "recorded_on": date, "base_commit": None, "seed": None,
            "run_id": f"molly-{sha(Path(accounting).read_bytes())[:12]}", "order": None, "case": case, "arm": arm, "repetition": repetition, "call": number,
            "step": "fix", "step_number": 5, "handoff": "molly_run",
            "agent": {"provider": attempt.get("provider") or "ollama", "model": attempt.get("model"), "level": attempt.get("tier") or "local", "level_kind": "tier"},
            "usage": {"source": "provider" if known else "not_reported", "estimated": False, **counts, "total_tokens": sum(known) if whole else None},
            "attempt": max(1, attempt.get("attempt") or 1), "context_round": 0, "duration_ms": attempt.get("request_ms"), "tool_uses": None,
            "prompt_bytes": None, "prompt_sha256": attempt.get("prompt_sha256"), "context": {"named": [], "used": [], "used_source": "not_recorded"},
            "message": None, "reply_valid": attempt.get("outcome") == "patch_proposed", "missing_items": 0, "claims": None,
            "files_changed": [], "files_beyond_plan": [], "run_stopped": None,
            "verdict": {"outcome": "PASS" if doc["outcome"] == "PASS" else "FAIL", "expected": "fixed", "check_green": doc["outcome"] == "PASS",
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
        if not any((k == "integer" and number) or (k in TYPES and isinstance(value, TYPES[k])) for k in kinds):
            return [f"{at} is not {' or '.join(kinds)}"]
    if "const" in schema and value != schema["const"]:
        return [f"{at} is not {schema['const']}"]
    if "enum" in schema and value not in schema["enum"]:
        return [f"{at} is {value!r}, which is not allowed"]
    if "minimum" in schema and isinstance(value, int) and value < schema["minimum"]:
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
    return problems_in(line, schemas[version])


def read_records(paths):
    schemas, lines = load_schemas(), []
    for path in paths:
        for number, text in enumerate(Path(path).read_text().splitlines(), 1):
            try:
                line = json.loads(text)
            except json.JSONDecodeError:
                raise BenchError(f"{path}:{number} is not JSON") from None
            problems = check_line(line, schemas)
            if problems:
                raise BenchError(f"{path}:{number}: {problems[0]}")
            lines.append(line)
    return lines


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
                     [[s["arm"], s["runs"], f"{s['passed']} of {s['runs']}", cell(s["calls_per_run"]), cell(s["total_tokens"]) + (" (estimate)" if s["estimated"] else ""),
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
    except (BenchError, OSError, KeyError) as error:
        print(f"molly_bench: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
