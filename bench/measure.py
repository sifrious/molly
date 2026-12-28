#!/usr/bin/env python3
"""Measure what a command costs: time, CPU, memory and size.

  command    run one command several times, then at bounded concurrency
  journals   time `molly-core show` on valid journals that grow, then at bounded concurrency
  stages     time per command kind, from the timestamps of a run's journal.jsonl
  footprint  bytes and files under build or install paths

It uses only the Python standard library and needs os.wait4 (macOS or Linux). The report is one
JSON document. A figure that was not measured is null, never 0. An arm that this probe cannot
run is listed as NOT_RUN with the reason. Failed and timed-out runs stay in the counts.
"""

import argparse
import concurrent.futures
import hashlib
import json
import math
import os
import platform
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

SCHEMA = "molly-bench-probe.v1"
MAX_CONCURRENCY = 16
# Fewer samples than this cannot place a 95th percentile below the maximum.
P95_MIN_SAMPLES = 20
NOT_RUN = (
    {"arm": "persistent_worker", "reason": "molly-core has no persistent run worker; `serve` is a read-only dashboard"},
    {"arm": "in_process_library", "reason": "needs a Rust harness that links the library; this probe only starts processes"},
    {"arm": "cold_page_cache", "reason": "the probe does not drop the operating system's file cache, which needs privileges"},
)


class ProbeError(Exception):
    """A problem to show in one line."""


def run_once(argv, cwd=None, env=None, timeout=60.0, expect=None):
    """Start argv once and measure it. `expect` reads stdout and returns None, or why the output is wrong.

    CPU and peak memory come from wait4, so they cover the process and the children it waited for.
    Peak memory is the largest single process, not the sum of processes that ran together.
    On Linux a child's figure may also include this probe's own resident size, carried across
    fork and exec. That is not verified, so check it before using Linux memory figures.
    """
    if not hasattr(os, "wait4"):
        raise ProbeError("this system has no os.wait4, so CPU and memory cannot be measured")
    with tempfile.TemporaryFile() as out:
        started = time.perf_counter()
        try:
            process = subprocess.Popen(argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out,
                                       stderr=subprocess.DEVNULL, start_new_session=True)
        except OSError as error:
            raise ProbeError(f"cannot start {Path(argv[0]).name}: {error.strerror}") from error
        expired = threading.Event()

        def stop():
            expired.set()
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                pass

        timer = threading.Timer(timeout, stop)
        timer.start()
        try:
            _, status, usage = os.wait4(process.pid, 0)
        except BaseException:
            stop()
            raise
        finally:
            timer.cancel()
        wall = time.perf_counter() - started
        process.returncode = os.waitstatus_to_exitcode(status)
        out.seek(0)
        output = out.read()
    outcome, why = "ok", None
    if expired.is_set():
        outcome, why = "timeout", f"killed after {timeout} s"
    elif process.returncode != 0:
        outcome, why = "failed", f"exit {process.returncode}"
    elif expect is not None:
        why = expect(output)
        outcome = "failed" if why else "ok"
    return {
        "outcome": outcome, "why": why, "exit_code": process.returncode,
        "wall_ms": wall * 1000, "user_cpu_ms": usage.ru_utime * 1000, "system_cpu_ms": usage.ru_stime * 1000,
        # macOS reports bytes and Linux reports KiB.
        "peak_rss_bytes": usage.ru_maxrss if sys.platform == "darwin" else usage.ru_maxrss * 1024,
    }


def percentile(values, percent):
    """The nearest-rank percentile: always one of the measured values."""
    ordered = sorted(values)
    return ordered[max(1, math.ceil(percent / 100 * len(ordered))) - 1]


def spread(values):
    if not values:
        return {"n": 0, "min": None, "p50": None, "p95": None, "max": None}
    return {
        "n": len(values), "min": round(min(values), 3), "p50": round(percentile(values, 50), 3),
        "p95": round(percentile(values, 95), 3) if len(values) >= P95_MIN_SAMPLES else None,
        "max": round(max(values), 3),
    }


def summarize(samples):
    """Counts of every outcome, and the spread of each figure over the runs that succeeded."""
    good = [s for s in samples if s["outcome"] == "ok"]
    counts = {name: sum(s["outcome"] == name for s in samples) for name in ("ok", "failed", "timeout")}
    return {
        "started": len(samples), **counts,
        "failures": sorted({s["why"] for s in samples if s["why"]}),
        "wall_ms": spread([s["wall_ms"] for s in good]),
        "cpu_ms": spread([s["user_cpu_ms"] + s["system_cpu_ms"] for s in good]),
        "peak_rss_bytes": spread([s["peak_rss_bytes"] for s in good]),
    }


def sequential(argv, reps, **options):
    """The first run on its own, then `reps` more runs one after another."""
    first = run_once(argv, **options)
    rest = [run_once(argv, **options) for _ in range(reps)]
    return {"first_run": summarize([first]), "repeated": summarize(rest)}


def concurrent_runs(argv, level, runs, **options):
    """`runs` runs with at most `level` at the same time."""
    if not 1 <= level <= MAX_CONCURRENCY:
        raise ProbeError(f"concurrency must be from 1 to {MAX_CONCURRENCY}")
    started = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(max_workers=level) as pool:
        samples = [f.result() for f in [pool.submit(run_once, argv, **options) for _ in range(runs)]]
    elapsed = time.perf_counter() - started
    result = summarize(samples)
    result.update(concurrency=level, elapsed_ms=round(elapsed * 1000, 3),
                  ok_per_second=round(result["ok"] / elapsed, 3))
    return result


def profile(argv, reps, levels, runs, **options):
    return {**sequential(argv, reps, **options),
            "concurrent": [concurrent_runs(argv, level, max(runs, level), **options) for level in levels]}


def size_of(path):
    """Bytes and files at or under path. Raises OSError when any part of it cannot be read."""
    def stop(error):
        raise error

    info = os.lstat(path)
    if not stat.S_ISDIR(info.st_mode):
        return info.st_size, 1
    total = count = 0
    for folder, dirs, files in os.walk(path, onerror=stop):
        links = [d for d in dirs if stat.S_ISLNK(os.lstat(os.path.join(folder, d)).st_mode)]
        for name in files + links:
            total += os.lstat(os.path.join(folder, name)).st_size
            count += 1
    return total, count


def footprint(paths):
    """Bytes and files under each path. Symbolic links are counted as links and not followed.

    Both figures are null, with a reason, when the path is missing or any part of it cannot be read.
    """
    out = []
    for path in map(Path, paths):
        try:
            total, count = size_of(path)
        except OSError as error:
            unread = Path(error.filename or path).name
            missing = isinstance(error, FileNotFoundError) and not os.path.lexists(path)
            out.append({"name": path.name, "bytes": None, "files": None,
                        "reason": "not found" if missing else f"cannot read {unread}"})
            continue
        out.append({"name": path.name, "bytes": total, "files": count})
    return out


def read_journal(path):
    try:
        # JSON allows U+2028, U+2029 and U+0085 inside a string, so only a newline ends a line.
        text = Path(path).read_bytes().decode("utf-8")
        entries = [json.loads(line) for line in text.split("\n") if line]
    except (OSError, ValueError) as error:
        raise ProbeError(f"cannot read journal {Path(path).name}: {type(error).__name__}") from error
    if not all(isinstance(entry, dict) for entry in entries):
        raise ProbeError(f"cannot read journal {Path(path).name}: a line is not a JSON object")
    return entries


def stage_times(entries):
    """Time between each command's intent and its result, by command kind.

    A command that was interrupted or never answered has no known duration and is only counted.
    So is one whose intent or result has no whole-number at_ms.
    A result from another process (epoch) than the latest intent does not close that intent.
    A result timed before its intent (the clock moved back) has no usable duration.
    """
    open_intents, stages = {}, {}

    def stage(command):
        return stages.setdefault(command, {"completed": 0, "total_ms": None, "unknown": 0})

    for entry in entries:
        phase, command = entry.get("phase"), entry.get("command")
        if phase not in ("intent", "result", "interrupted"):
            continue
        key = (command, json.dumps(entry.get("inputs"), sort_keys=True))
        if phase == "intent":
            if key in open_intents:
                stage(command)["unknown"] += 1
            open_intents[key] = entry
            continue
        start = open_intents.pop(key, None)
        times = (start.get("at_ms"), entry.get("at_ms")) if start else (None, None)
        if phase == "result" and start and start.get("epoch") == entry.get("epoch") and all(type(t) is int for t in times) and times[1] >= times[0]:
            found = stage(command)
            found["completed"] += 1
            found["total_ms"] = (found["total_ms"] or 0) + times[1] - times[0]
        else:
            stage(command)["unknown"] += 1
    for command, _ in open_intents:
        stage(command)["unknown"] += 1
    return stages


def grow_journal(source, copies):
    """The lines of a valid journal that holds the source's command entries `copies` times.

    The entries before the first command stay first and the conclusion stays last. Sequence numbers
    and the digest chain are written again. Command inputs and results are unchanged, so their own
    digests still hold. The result is a journal that Molly reads, not the history of a real run.
    """
    if copies < 1:
        raise ProbeError("a journal holds its commands at least once")
    entries = read_journal(source)
    commands = [i for i, e in enumerate(entries) if "command" in e]
    end = next((i for i, e in enumerate(entries) if e.get("command") == "conclude"), len(entries))
    if not commands or commands[0] >= end:
        raise ProbeError("the source journal has no command entries to repeat")
    head, block, tail = entries[:commands[0]], entries[commands[0]:end], entries[end:]
    lines, previous = [], ""
    for seq, entry in enumerate(head + block * copies + tail):
        line = json.dumps({**entry, "seq": seq, "prev_sha256": previous}, separators=(",", ":"), ensure_ascii=False)
        previous = hashlib.sha256(line.encode()).hexdigest()
        lines.append(line)
    return lines


def expect_run(run_id):
    """Why `show --json` output is not the readable run, or None."""
    def check(output):
        try:
            view = json.loads(output)
        except ValueError:
            return "output is not JSON"
        if not isinstance(view, dict):
            return "output is not a JSON object"
        if view.get("run_id") != run_id:
            return "output does not name the run"
        status = str(view.get("status"))
        return f"run status {status}" if status.startswith("journal_") else None
    return check


def journal_arms(binary, recorded, copies, reps, levels, runs, timeout):
    """Time `show` on one grown journal for each entry of `copies`."""
    recorded = Path(recorded)
    binary = str(Path(binary).resolve())
    if not (recorded / "evidence").is_dir():
        raise ProbeError(f"{recorded.name} has no evidence folder")
    arms = []
    for count in copies:
        lines = grow_journal(recorded / "journal.jsonl", count)
        with tempfile.TemporaryDirectory() as folder:
            root, run_id = Path(folder), "probe-run"
            state, evidence = root / "state" / run_id, root / "evidence" / run_id
            shutil.copytree(recorded / "evidence", evidence)
            state.mkdir(parents=True)
            for name in ("task.json", "workflow.yaml"):
                if (recorded / "evidence" / name).is_file():
                    shutil.copy(recorded / "evidence" / name, state / name)
            journal = state / "journal.jsonl"
            journal.write_text("".join(line + "\n" for line in lines), encoding="utf-8")
            argv = [binary, "show", run_id, "--state", str(state.parent), "--evidence", str(evidence.parent), "--json"]
            # An empty home keeps this user's settings and ledgers out of the measurement.
            env = {"HOME": str(root), "PATH": os.environ.get("PATH", "")}
            arms.append({
                "copies": count, "journal_entries": len(lines), "journal_bytes": journal.stat().st_size,
                **profile(argv, reps, levels, runs, env=env, cwd=str(root), timeout=timeout, expect=expect_run(run_id)),
            })
    return arms


def program_identity(name):
    """The file name and digest of a program, without the folder that holds it."""
    found = shutil.which(name) or name
    path = Path(found)
    digest = None
    if path.is_file() and stat.S_ISREG(path.stat().st_mode):
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
    return {"name": path.name, "sha256": digest}


def environment():
    return {"system": platform.system(), "release": platform.release(), "machine": platform.machine(),
            "cpus": os.cpu_count(), "python": platform.python_version()}


def load_average():
    return [round(x, 2) for x in os.getloadavg()] if hasattr(os, "getloadavg") else None


def numbers(text):
    try:
        found = [int(part) for part in text.split(",")]
    except ValueError:
        raise argparse.ArgumentTypeError(f"not a list of whole numbers: {text}") from None
    if any(n < 1 for n in found):
        raise argparse.ArgumentTypeError("each number must be at least 1")
    return found


def parser():
    top = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = top.add_subparsers(dest="mode", required=True)
    shared = argparse.ArgumentParser(add_help=False)
    shared.add_argument("--reps", type=int, default=20, help="runs after the first one (p95 needs %(default)s)")
    shared.add_argument("--concurrency", type=numbers, default=[1, 2, 4, 8])
    shared.add_argument("--runs", type=int, default=20, help="runs at each concurrency level")
    shared.add_argument("--timeout", type=float, default=60.0, help="seconds for one run")
    shared.add_argument("--out", help="write the report here as well as to stdout")
    command = commands.add_parser("command", parents=[shared])
    command.add_argument("argv", nargs="+", help="the command, after --")
    journals = commands.add_parser("journals", parents=[shared])
    journals.add_argument("--binary", required=True, help="a built molly-core")
    journals.add_argument("--recorded", default=str(Path(__file__).resolve().parents[1] / "crates/molly-run/fixtures/recorded/repaired"),
                          help="a folder with journal.jsonl and evidence/")
    journals.add_argument("--copies", type=numbers, default=[1, 10, 100, 250])
    stages = commands.add_parser("stages")
    stages.add_argument("journal")
    stages.add_argument("--out")
    size = commands.add_parser("footprint")
    size.add_argument("paths", nargs="+")
    size.add_argument("--out")
    return top


def report(args):
    out = {"schema_version": SCHEMA, "mode": args.mode, "environment": environment()}
    if args.mode == "stages":
        return {**out, "stages": stage_times(read_journal(args.journal))}
    if args.mode == "footprint":
        return {**out, "footprint": footprint(args.paths)}
    if args.reps < 1 or args.runs < 1 or args.timeout <= 0:
        raise ProbeError("--reps, --runs and --timeout must be above 0")
    before = load_average()
    # The program is read for its digest only after the timed runs, so the probe does not
    # put it in the file cache ahead of the first run.
    if args.mode == "command":
        out["result"] = profile(args.argv, args.reps, args.concurrency, args.runs, timeout=args.timeout)
        program = args.argv[0]
    else:
        out["arms"] = journal_arms(args.binary, args.recorded, args.copies, args.reps,
                                   args.concurrency, args.runs, args.timeout)
        program = args.binary
    out["load_average"] = {"before": before, "after": load_average()}
    out["program"] = program_identity(program)
    out["not_run"] = list(NOT_RUN)
    return out


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        found = report(args)
    except ProbeError as error:
        print(f"measure: {error}", file=sys.stderr)
        return 2
    text = json.dumps(found, indent=1)
    print(text)
    if args.out:
        try:
            Path(args.out).write_text(text + "\n")
        except OSError as error:
            print(f"measure: cannot write {Path(args.out).name}: {error.strerror}", file=sys.stderr)
            return 2
    # A report with a failed or timed-out run is complete, but it is not a clean measurement.
    results = found.get("arms") or ([found["result"]] if "result" in found else [])
    groups = [g for r in results for g in (r["first_run"], r["repeated"], *r["concurrent"])]
    return 1 if any(g["failed"] or g["timeout"] for g in groups) else 0


if __name__ == "__main__":
    sys.exit(main())
