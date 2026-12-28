#!/usr/bin/env python3
"""Run the same frozen Pest tasks through PHP Molly and Rust Molly, and record what each used.

  check     prove that every case fails as shipped and passes with its known fix. Asks no model
  run       run both arms on every case, against a local Ollama or a scripted model
  report    print the tables for recorded runs
  validate  check record files against bench/schema/php-rust.schema.json
  freeze    write the digests of the cases to cohort.json, after a person changed a case on purpose

Both arms talk to the model through one recorder on loopback, so their tokens are counted in the
same way, also for replies that an arm refused. One verifier, `molly-core verify`, judges both
candidates. Records hold digests, counts and codes: no prompt, no reply and no path of this computer.
A count that the model did not report is null, never 0.
"""

import argparse
import datetime
import http.client
import json
import os
import platform
import random
import re
import select
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parent))
from molly_bench import BenchError, problems_in, sha  # noqa: E402

HERE = Path(__file__).resolve().parent
COHORT = HERE / "cases/php-rust"
SCHEMA = HERE / "schema/php-rust.schema.json"
VERSION = "php-rust-run.v1"
ARMS = ("php", "rust")
OUTCOMES = ("PASS", "FAIL", "REVIEW_REQUIRED", "BLOCKED", "NOT_RUN")
MODEL_CALLS = ("/api/chat", "/api/generate")
READS = ("/api/tags", "/api/ps", "/api/version")
ENV_ALLOW = ("HOME", "USER", "LOGNAME", "TMPDIR", "LANG", "LC_ALL", "PHPRC", "PHP_INI_SCAN_DIR", "CARGO_HOME", "RUSTUP_HOME")
CODE = re.compile(r"\b([A-Z][A-Z0-9]+(?:_[A-Z0-9]+)+)\b")


# The cohort.

def case_files(root):
    return {str(p.relative_to(root)): sha(p.read_bytes()) for p in sorted((root / "tasks").rglob("*")) if p.is_file() and p.name != ".DS_Store"}


def freeze(root=COHORT):
    doc = {"schema_version": "php-rust-cohort.v1", "files": case_files(root)}
    (root / "cohort.json").write_text(json.dumps(doc, indent=2) + "\n")


def load_cohort(root=COHORT, only=None):
    """The cases and the digest of the cohort. A case that changed since it was frozen is refused."""
    text = (root / "cohort.json").read_bytes()
    frozen, now = json.loads(text)["files"], case_files(root)
    changed = sorted(k for k in set(frozen) | set(now) if frozen.get(k) != now.get(k))
    if changed:
        raise BenchError(f"the frozen cohort changed: {changed[0]}. Results would not compare with earlier ones")
    cases = {}
    for path in sorted((root / "tasks").glob("*/case.json")):
        case = json.loads(path.read_text())
        case["root"] = path.parent / "files"
        cases[case["id"]] = case
    for name in only or []:
        if name not in cases:
            raise BenchError(f"no case is named {name}")
    return {k: v for k, v in cases.items() if not only or k in only}, sha(text)


def reply_for(case, kind, number=1):
    """The file with its known fix, or with a comment that fixes nothing."""
    text = (case["root"] / case["file"]).read_text()
    fix = case.get("known_fix")
    if kind == "fixed" and fix:
        if text.count(fix["from"]) != 1:
            raise BenchError(f"the known fix of {case['id']} does not match its file once")
        return text.replace(fix["from"], fix["to"])
    return text.rstrip("\n") + f"\n\n// Attempt {number} changed nothing that matters.\n"


def schedule(cases, reps, seed, arms=ARMS):
    """Every case and repetition. Its arms run one after the other, in an order that the seed fixes,
    so a computer that gets slower does not count against one arm."""
    rng = random.Random(seed)
    blocks = [(c, r) for r in range(1, reps + 1) for c in cases]
    rng.shuffle(blocks)
    out = []
    for case, rep in blocks:
        for arm in rng.sample(list(arms), len(arms)):
            out.append({"order": len(out) + 1, "case": case, "arm": arm, "repetition": rep})
    return out


# The model side: a scripted model and the recorder that both arms talk to.

def loopback(url):
    parts = urlsplit(url)
    if parts.scheme != "http" or parts.hostname not in ("127.0.0.1", "localhost", "::1") or parts.username or parts.path not in ("", "/"):
        raise BenchError("the model must be a plain http address on loopback, such as http://127.0.0.1:11434")
    return parts.hostname, parts.port or 80


def fetch(url, method, path, body=None, timeout=30):
    link = http.client.HTTPConnection(*loopback(url), timeout=timeout)
    try:
        link.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json"})
        reply = link.getresponse()
        return reply.status, json.loads(reply.read() or b"null")
    except (OSError, http.client.HTTPException, ValueError) as error:
        raise BenchError(f"the model server did not answer {path}: {type(error).__name__}") from None
    finally:
        link.close()


class Server(ThreadingHTTPServer):
    daemon_threads = True
    block_on_close = False

    def handle_error(self, request, client_address):
        if not isinstance(sys.exc_info()[1], OSError):
            super().handle_error(request, client_address)


class Loopback:
    """A server on a free loopback port for as long as a `with` block runs."""

    def __enter__(self):
        owner = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                owner.answer(self, b"")

            def do_POST(self):
                owner.answer(self, self.rfile.read(int(self.headers.get("Content-Length") or 0)))

        self.server = Server(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, args=(0.05,), daemon=True).start()
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.server.server_close()

    @staticmethod
    def send(handler, status, body):
        handler.send_response(status)
        handler.send_header("Content-Type", "application/json")
        handler.send_header("Content-Length", str(len(body)))
        handler.end_headers()
        handler.wfile.write(body)


def purpose_of(path, body):
    """What a request asks for: PHP Molly names it in its reply format, Rust Molly sends only file
    requests and warm-ups."""
    fields = ((body.get("format") or {}).get("properties") or {}) if isinstance(body.get("format"), dict) else {}
    if "checks" in fields and "findings" in fields:
        return "review"
    if "files" in fields:
        return "write"
    if path == "/api/generate":
        return "write" if body.get("prompt") else "warm_up"
    return "unknown"


class FakeModel(Loopback):
    """Answers like Ollama from a script: `fixed`, `wrong` or `broken` for each file request, the
    last one again when the script ends. A script that starts with `broken` fails a warm-up too. Its counts are the bytes divided by four."""

    def __init__(self, model="fake-model"):
        self.model, self.script, self.case, self.asked, self.delay = model, ["fixed"], None, 0, 0

    def play(self, case, script=("fixed",)):
        self.case, self.script, self.asked = case, list(script), 0

    def answer(self, handler, raw):
        listed = {"name": self.model, "model": self.model, "size": 1, "digest": "fake"}
        if handler.path in READS:
            doc = {"/api/version": {"version": "fake"}}.get(handler.path, {"models": [listed]})
            return self.send(handler, 200, json.dumps(doc).encode())
        body = json.loads(raw)
        purpose = purpose_of(handler.path, body)
        if purpose == "warm_up":
            if self.script[0] == "broken":
                return self.send(handler, 500, b'{"error":"scripted failure"}')
            return self.send(handler, 200, json.dumps({"model": self.model, "response": "", "done": True}).encode())
        time.sleep(self.delay)
        if purpose == "review":
            checks = {c: {"status": "clean", "evidence": "Nothing in the supplied files."} for c in "ABCDEFG"}
            text = json.dumps({"checks": checks, "findings": []})
        else:
            step = self.script[min(self.asked, len(self.script) - 1)]
            self.asked += 1
            if step == "broken":
                return self.send(handler, 500, b'{"error":"scripted failure"}')
            content = reply_for(self.case, step, self.asked)
            text = (json.dumps({"summary": "Scripted reply.", "files": [{"path": self.case["file"], "content": content}]})
                    if handler.path == "/api/chat" else f"```php\n{content}```\n")
        doc = {"model": self.model, "created_at": "2026-01-01T00:00:00Z", "done": True, "done_reason": "stop", "total_duration": 1_000_000, "load_duration": 0,
               "prompt_eval_count": len(raw) // 4, "eval_count": len(text) // 4}
        doc.update({"message": {"role": "assistant", "content": text}} if handler.path == "/api/chat" else {"response": text})
        self.send(handler, 200, json.dumps(doc).encode())


class Recorder(Loopback):
    """Passes requests on to Ollama and writes down what each one cost. It lets through reads and
    the two calls that ask a model, so no arm can download or remove one."""

    def __init__(self, upstream):
        self.upstream, self.lock = upstream, threading.Lock()
        self.begin()

    def begin(self):
        with self.lock:
            self.requests, self.links, self.attempt, self.closed = [], {}, None, False

    def end(self):
        """The requests of the run. One without a reply is dropped, so it does not slow the next run."""
        with self.lock:
            self.closed = True
            links = list(self.links.values())
            done = [dict(r) for r in self.requests]
        for link in links:
            hang_up(link)
        return done

    def answer(self, handler, raw):
        if handler.path in READS and handler.command == "GET":
            return self.forward(handler, "GET", raw, None)
        if handler.path not in MODEL_CALLS or handler.command != "POST":
            return self.send(handler, 403, b'{"error":"the benchmark recorder does not pass this call on"}')
        try:
            body = json.loads(raw)
        except ValueError:
            return self.send(handler, 400, b'{"error":"not JSON"}')
        entry = {"number": 0, "attempt": None, "purpose": purpose_of(handler.path, body), "endpoint": handler.path, "model": body.get("model"),
                 "options": json.dumps(body.get("options") or {}, sort_keys=True), "request_sha256": sha(raw), "request_bytes": len(raw), "reply_bytes": None,
                 "outcome": "no_reply", "http_status": None, "input_tokens": None, "output_tokens": None, "model_ms": None, "load_ms": None, "duration_ms": None}
        with self.lock:
            if self.closed:
                return self.send(handler, 503, b'{"error":"the run is over"}')
            entry["number"] = len(self.requests) + 1
            if entry["purpose"] != "warm_up":
                # PHP names its attempt. Rust sends one file request for each attempt.
                writes = sum(r["purpose"] == "write" for r in self.requests)
                entry["attempt"] = self.attempt or max(1, writes + (entry["purpose"] == "write"))
            self.requests.append(entry)
        self.forward(handler, "POST", raw, entry)

    def forward(self, handler, method, raw, entry):
        link, started = http.client.HTTPConnection(*loopback(self.upstream)), time.monotonic()
        with self.lock:
            self.links[id(link)] = link
        over = threading.Event()
        try:
            link.request(method, handler.path, raw or None, {"Content-Type": "application/json"})
            threading.Thread(target=self.watch, args=(handler.connection, link, over), daemon=True).start()
            reply = link.getresponse()
            status, body = reply.status, reply.read()
        except (OSError, http.client.HTTPException):
            # Also here: the arm stopped waiting, or the run is over. The request then stays no_reply.
            return self.send(handler, 502, b'{"error":"the model server gave no reply"}')
        finally:
            over.set()
            with self.lock:
                self.links.pop(id(link), None)
            link.close()
        if entry is not None:
            with self.lock:
                entry.update(read_reply(status, body), duration_ms=int((time.monotonic() - started) * 1000))
        self.send(handler, status, body)

    @staticmethod
    def watch(client, link, over):
        """Ollama stops working when its caller hangs up. Pass that on."""
        while not over.wait(0.2):
            try:
                if select.select([client], [], [], 0)[0] and client.recv(1, socket.MSG_PEEK) == b"":
                    return hang_up(link)
            except (OSError, ValueError):
                return


def hang_up(link):
    try:
        link.sock.shutdown(socket.SHUT_RDWR)
    except (OSError, AttributeError):
        pass


def read_reply(status, body):
    out = {"http_status": status, "reply_bytes": len(body), "outcome": "answered" if status == 200 else "refused"}
    try:
        # A streamed reply has its counts on the last line.
        doc = json.loads(body.strip().splitlines()[-1])
    except (ValueError, IndexError):
        doc = None
    if not isinstance(doc, dict):
        return {**out, "outcome": "unreadable" if status == 200 else "refused"}

    def count(key):
        value = doc.get(key)
        return value if isinstance(value, int) and not isinstance(value, bool) and value >= 0 else None

    def ms(key):
        value = count(key)
        return None if value is None else value // 1_000_000

    return {**out, "input_tokens": count("prompt_eval_count"), "output_tokens": count("eval_count"), "model_ms": ms("total_duration"), "load_ms": ms("load_duration")}


# Running a program and measuring it.

def process_table():
    text = subprocess.run(["ps", "-axo", "pid=,ppid=,rss="], capture_output=True, text=True).stdout
    return [tuple(int(v) for v in line.split()) for line in text.splitlines() if len(line.split()) == 3]


def family(table, root):
    """The pids of a process and of everything it started."""
    found, grew = {root}, True
    while grew:
        more = {pid for pid, parent, _ in table if parent in found} - found
        found |= more
        grew = bool(more)
    return found


def kill_family(root):
    for how in (signal.SIGTERM, signal.SIGKILL):
        for pid in sorted(family(process_table(), root), reverse=True):
            try:
                os.kill(pid, how)
            except (ProcessLookupError, PermissionError):
                pass
        time.sleep(0.5)


def measured(command, cwd, env, log, limit_s, sample_s=0.2):
    """Run a program to its end or to the time limit. Memory is the largest sum over the program and
    its children at one sample; pages that they share count more than once. CPU is what the system
    counted for the program and the children it waited for."""
    started = time.monotonic()
    with open(f"{log}.out", "wb") as out, open(f"{log}.err", "wb") as err:
        try:
            child = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err, start_new_session=True)
        except OSError as error:
            raise BenchError(f"cannot start {Path(command[0]).name}: {error.strerror}") from None
    peak, late, next_sample = 0, False, 0.0
    try:
        while True:
            pid, status, usage = os.wait4(child.pid, os.WNOHANG)
            if pid:
                break
            now = time.monotonic() - started
            if now > limit_s:
                late = True
                kill_family(child.pid)
                _, status, usage = os.wait4(child.pid, 0)
                break
            if now >= next_sample:
                table = process_table()
                mine = family(table, child.pid)
                peak = max(peak, sum(rss for pid, _, rss in table if pid in mine) * 1024)
                next_sample = time.monotonic() - started + sample_s
            time.sleep(0.01)
    except BaseException:
        kill_family(child.pid)
        raise
    child.returncode = os.waitstatus_to_exitcode(status)
    return {"exit": child.returncode, "late": late, "wall_ms": int((time.monotonic() - started) * 1000), "cpu_ms": int((usage.ru_utime + usage.ru_stime) * 1000),
            "peak_rss_bytes": peak or None, "out": Path(f"{log}.out").read_text(errors="replace"), "err": Path(f"{log}.err").read_text(errors="replace")}


def added(steps):
    """Several commands that ran one after the other, as one measurement."""
    peaks = [s["peak_rss_bytes"] for s in steps if s["peak_rss_bytes"]]
    return {"wall_ms": sum(s["wall_ms"] for s in steps), "cpu_ms": sum(s["cpu_ms"] for s in steps), "peak_rss_bytes": max(peaks, default=None), "commands": len(steps)}


def put(case, repo):
    """The files of a case, in the application's folder and in its index, also when the application ignores one."""
    shutil.copytree(case["root"], repo, dirs_exist_ok=True)
    git(repo, "add", "-f", "--", *(str(f.relative_to(case["root"])) for f in sorted(Path(case["root"]).rglob("*")) if f.is_file()))


def git(folder, *args):
    env = {**{k: v for k, v in os.environ.items() if not k.startswith("GIT_")}, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull}
    done = subprocess.run(["git", "-c", "user.name=bench", "-c", "user.email=bench@localhost", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false",
                           "-c", "gc.auto=0", "-c", "maintenance.auto=false", "-c", "core.autocrlf=false", "-c", "core.fsync=none", "-c", "core.looseCompression=0", *args], cwd=folder, env=env, capture_output=True, text=True)
    if done.returncode:
        raise BenchError(f"git {args[0]} failed: {done.stderr.strip()[:200]}")
    return done.stdout


# The application that both arms work on.

class App:
    """A Laravel application with its packages and PHP Molly installed. The benchmark only reads it."""

    def __init__(self, root):
        self.root = Path(root).resolve()
        for name in ("artisan", "composer.json", "composer.lock", "vendor/bin/pest", "vendor/composer/installed.json", "phpunit.xml"):
            if not (self.root / name).is_file():
                raise BenchError(f"the application has no {name}")
        packages = json.loads((self.root / "vendor/composer/installed.json").read_text())
        packages = packages.get("packages", packages)
        self.molly = next((p for p in packages if p["name"] == "sifrious/molly"), None)
        if self.molly is None:
            raise BenchError("the application does not have the package sifrious/molly")
        if (self.root / "vendor/sifrious/molly").is_symlink():
            raise BenchError("vendor/sifrious/molly is a link. Install with COMPOSER_MIRROR_PATH_REPOS=1, because Rust Molly leaves links out")

    def pins(self):
        source = {str(p.relative_to(self.root)): sha(p.read_bytes()) for p in sorted((self.root / "vendor/sifrious/molly/src").rglob("*.php"))}
        return {"lock_sha256": sha((self.root / "composer.lock").read_bytes()), "molly_version": self.molly.get("version"),
                "molly_reference": (self.molly.get("dist") or self.molly.get("source") or {}).get("reference"), "molly_source_sha256": sha(json.dumps(source, sort_keys=True).encode())}

    def copy(self, case, to, packages_in_git=False):
        """The application, with the files of one case if one is given, as one commit. Returns the commit."""
        shutil.copytree(self.root, to, symlinks=True, ignore=lambda folder, names: [n for n in names if n in (".git", ".env", ".molly", "node_modules")])
        git(to, "init", "-q")
        # What Laravel and PHP Molly write while they run is no part of a candidate.
        (to / ".git/info").mkdir(exist_ok=True)
        (to / ".git/info/exclude").write_text("/storage/\n/bootstrap/cache/\n/.molly/\n/database/*.sqlite*\n/.phpunit.cache/\n" + ("" if packages_in_git else "/vendor/\n"))
        git(to, "add", "-A")
        # Laravel does not start without these folders, and Git keeps no empty folder.
        for folder in ("bootstrap/cache", "storage/framework/cache", "storage/framework/sessions", "storage/framework/views", "storage/logs"):
            (to / folder).mkdir(parents=True, exist_ok=True)
            (to / folder / ".gitignore").write_text("*\n!.gitignore\n")
            git(to, "add", "-f", f"{folder}/.gitignore")
        if packages_in_git:
            git(to, "add", "-A", "-f", "vendor")
        if case:
            put(case, to)
        git(to, "commit", "-q", "-m", "Frozen base")
        return git(to, "rev-parse", "HEAD").strip()


def task_document(case, repo, revision=None, timeout_s=300):
    doc = {"id": f"php-rust-{case['id']}", "title": case["title"], "description": case["task"], "repo": str(repo), "symbols": case["symbols"],
           "acceptance": [f"vendor/bin/pest {case['test']} passes", "protected tests are unchanged"], "authorized_files": [case["file"]],
           "protected": [case["test"]], "verification": [{"cmd": ["vendor/bin/pest", case["test"]], "timeout_s": timeout_s}]}
    return {**doc, "revision": revision} if revision else doc


def workflow_text(model, attempts, timeout_s):
    """One attempt and its repairs, in the format of crates/molly-run/fixtures/m1/workflow.yaml."""
    repair = "  - { id: repair, uses: agent.repair, when: verification.failed, retry_to: verify, max_attempts: 1 }\n" if attempts > 1 else ""
    return f"""version: 1
name: php-rust-comparison
runtime: {{ execution: native-rust, inference: local-only, durable: false }}
workspace: {{ isolation: required, protect_tests: true, freeze_base_revision: true }}
retrieval: {{ strategy: lexical, max_context_tokens: 8192, require_provenance: true }}
stages:
  - {{ id: inspect, uses: graph.retrieve }}
  - {{ id: implement, uses: agent.patch, model: {json.dumps(model)}, max_attempts: {max(1, attempts - 1)}, request_timeout_s: {timeout_s} }}
  - {{ id: verify, uses: verification.independent }}
{repair}  - {{ id: conclude, uses: evidence.finalize, requires: verification.passed }}
supervision: {{ mode: exception_only, report: [blocked, budget_exhausted, completed] }}
"""


# The two arms, and the judge of both.

class Tools:
    """The programs and the limits of a comparison, the same for every run."""

    def __init__(self, app, molly_core, php="php", model="fake-model", attempts=3, request_timeout_s=600, run_limit_s=3600, php_isolation="default"):
        def program(name):
            found = shutil.which(name)
            if not found:
                raise BenchError(f"{Path(name).name} is not a program on this computer")
            return Path(found).absolute()

        self.app, self.core, self.php, self.model = app, program(str(molly_core)), program(str(php)), model
        if not 1 <= attempts <= 10:
            raise BenchError("--attempts is 1 to 10, the limits of both programs")
        self.attempts, self.request_timeout_s, self.run_limit_s, self.php_isolation = attempts, request_timeout_s, run_limit_s, php_isolation
        self.folder, self.bases = tempfile.TemporaryDirectory(prefix="php-rust-judge-"), {}

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.folder.cleanup()

    def base(self, case):
        """The judge's own repository and the commit of a case in it. The packages are in the first
        commit, so they are copied once and not for each case."""
        repo = Path(self.folder.name).resolve() / "repo"
        if not repo.exists():
            self.bases[None] = self.app.copy(None, repo, packages_in_git=True)
        if case["id"] not in self.bases:
            git(repo, "checkout", "-q", "-B", f"case-{case['id']}", self.bases[None])
            put(case, repo)
            git(repo, "commit", "-q", "-m", "Frozen base")
            self.bases[case["id"]] = git(repo, "rev-parse", "HEAD").strip()
        return repo, self.bases[case["id"]]

    def env(self, home, recorder_url=None):
        """No setting or key of this person reaches an arm: Molly's own home is a new folder."""
        home.mkdir(parents=True, exist_ok=True)
        # The verifier's sandbox needs PHP first on PATH, and an arm must not find another one.
        env = {k: os.environ[k] for k in ENV_ALLOW if k in os.environ}
        env.update(PATH=os.pathsep.join([str(self.php.parent), os.environ.get("PATH", os.defpath)]), MOLLY_HOME=str(home), MOLLY_PROVIDERS="ollama")
        return {**env, "OLLAMA_URL": recorder_url} if recorder_url else env

    def pins(self):
        def version(command):
            with tempfile.TemporaryDirectory() as home:
                done = subprocess.run(command, capture_output=True, text=True, env=self.env(Path(home)))
            return done.stdout.strip().splitlines()[0] if done.returncode == 0 and done.stdout.strip() else None

        return {"php": version([str(self.php), "-r", "echo PHP_VERSION;"]), "molly_core": version([str(self.core), "--version"]),
                "molly_core_sha256": sha(self.core.read_bytes()), "php_molly": self.app.pins(), "php_isolation": self.php_isolation,
                "limits": {"attempts": self.attempts, "request_timeout_s": self.request_timeout_s, "run_limit_s": self.run_limit_s},
                "platform": f"{platform.system()} {platform.machine()}"}

    def judge(self, case, diff, home):
        """`molly-core verify` on a base that no arm has touched."""
        if not diff.strip():
            return {"outcome": "FAIL", "blockers": ["empty_diff"], "isolation": None, "decided_by": "benchmark"}
        home.mkdir(parents=True, exist_ok=True)
        repo, base = self.base(case)
        (home / "candidate.diff").write_text(diff)
        (home / "task.json").write_text(json.dumps(task_document(case, repo)))
        done = measured([str(self.core), "verify", "--repo", str(repo), "--base", base, "--candidate-base", base, "--task", str(home / "task.json"),
                         "--diff", str(home / "candidate.diff"), "--out", str(home / "verdict")], home, self.env(home / "molly"), home / "verify", self.run_limit_s)
        found = {"outcome": "NOT_RUN", "blockers": ["verifier_time_limit" if done["late"] else "verifier_gave_no_verdict"], "isolation": None, "decided_by": "molly-core verify"}
        try:
            doc = json.loads((home / "verdict/verdict.json").read_text())
        except (OSError, ValueError):
            return found
        return found if done["late"] else {**found, "outcome": doc["outcome"], "blockers": blocker_codes(doc.get("blockers")), "isolation": isolation_of(doc)}


def blocker_codes(blockers):
    """The code of each blocker. What follows it can hold output or a path, so it stays out."""
    return sorted({m.group(0) if (m := re.match(r"[A-Za-z][A-Za-z0-9_]*", str(b))) else "unnamed" for b in blockers or []})


def isolation_of(verdict):
    found = verdict.get("isolation")
    mode = found.get("mode") if isinstance(found, dict) else None
    return mode if isinstance(mode, str) else None


class PhpArm:
    """`php artisan molly:start`, then `molly:retry` while the attempt budget lasts."""

    name = "php"

    def __init__(self, tools):
        self.tools = tools

    def run(self, case, home, recorder):
        t, work = self.tools, home / "app"
        t.app.copy(case, work)
        database = home / "molly.sqlite"
        database.touch()
        env = {**t.env(home / "molly", recorder.url), "MOLLY_AGENT": "ollama", "MOLLY_LOCAL_MODEL": t.model, "DB_CONNECTION": "sqlite", "DB_DATABASE": str(database),
               "APP_ENV": "local", "CACHE_STORE": "array", "SESSION_DRIVER": "array", "QUEUE_CONNECTION": "sync"}
        if t.php_isolation == "none":
            env["MOLLY_SANDBOX_ALLOW_UNSAFE"] = "true"
        elif t.php_isolation != "default":
            env["MOLLY_SANDBOX_CONTAINER"] = t.php_isolation
        (home / "molly/settings.json").write_text(json.dumps({"loop": {"max_iterations": t.attempts, "timeout_seconds": t.request_timeout_s, "test_timeout_seconds": 300}}))

        def artisan(name, *args, limit=600):
            return measured([str(t.php), "artisan", *args, "--no-interaction"], work, env, home / name, limit)

        # Not timed: a person creates a task once, and Rust Molly reads one from a file.
        for name, args in (("migrate", ["migrate", "--force"]),
                           ("create", ["molly:create", case["task"], f"--workspace={work}", f"--file={case['file']}", f"--test={case['test']}", "--name=bench", "--json"])):
            done = artisan(name, *args)
            if done["exit"]:
                return {"claimed": "refused", "reason": code_in(done["out"] + done["err"]) or f"{name}_failed", "steps": [], "diff": "", "attempts": 0, "agrees": None}
        steps, claimed, reason, tried = [], "refused", None, 0
        for number in range(1, t.attempts + 1):
            recorder.attempt = number
            left = t.run_limit_s - sum(s["wall_ms"] for s in steps) / 1000
            done = artisan(f"attempt-{number}", "molly:start" if number == 1 else "molly:retry", "bench", "--json", limit=left)
            steps.append(done)
            if done["late"]:
                claimed, reason, tried = "failed", "time_limit", number
                break
            doc = last_json(done["out"])
            status, report = doc.get("status"), doc.get("report") or {}
            if not doc.get("id"):
                # A refused start is no attempt. After an earlier attempt, that attempt's end stands.
                reason = code_in(str(report.get("error") or done["err"])) or "no_result"
                break
            tried, claimed = number, "passed" if status == "completed" else "failed"
            reason = None if status == "completed" else code_in(str(report.get("error") or "")) or "checks_failed"
            sent = [r for r in recorder.requests if r["attempt"] == number]
            # Rust Molly ends a run whose model does not answer. Do the same here.
            if status == "completed" or left - done["wall_ms"] / 1000 <= 0 or any(r["outcome"] in ("refused", "no_reply") for r in sent):
                break
        git(work, "add", "-A")
        return {"claimed": claimed, "reason": reason, "steps": steps, "diff": git(work, "diff", "--cached", "--no-ext-diff", "HEAD"), "attempts": tried, "agrees": None}


class RustArm:
    """`molly-core run` on the same commit, with its own repairs."""

    name = "rust"

    def __init__(self, tools):
        self.tools = tools

    def run(self, case, home, recorder):
        t, work = self.tools, home / "app"
        revision = t.app.copy(case, work)
        (home / "task.json").write_text(json.dumps(task_document(case, work, revision)))
        (home / "workflow.yaml").write_text(workflow_text(t.model, t.attempts, t.request_timeout_s))
        done = measured([str(t.core), "run", "--task", str(home / "task.json"), "--workflow", str(home / "workflow.yaml"), "--evidence", str(home / "evidence"),
                         "--state", str(home / "state"), "--run-id", "bench", "--ollama", recorder.url], home, t.env(home / "molly"), home / "run", t.run_limit_s)
        folder, doc = home / "evidence/bench", last_json(done["out"])
        verdict = doc.get("verdict")
        try:
            accounting = json.loads((folder / "accounting.json").read_text())
        except (OSError, ValueError):
            accounting = None
        diff = (folder / "candidate.diff").read_text() if (folder / "candidate.diff").is_file() else ""
        claimed = {"PASS": "passed", None: "refused"}.get(verdict, "failed")
        reason = None
        if done["late"]:
            claimed, reason = "failed", "time_limit"
        elif verdict != "PASS":
            try:
                blockers = blocker_codes(json.loads((folder / "verdict.json").read_text()).get("blockers"))
            except (OSError, ValueError):
                blockers = []
            reason = ",".join(blockers) or (verdict.lower() if verdict else "read_error")
        return {"claimed": claimed, "reason": reason, "steps": [done], "diff": diff, "attempts": len({a.get("attempt") for a in accounting["attempts"]}) if accounting else None,
                "agrees": agrees(accounting, recorder.requests) if accounting else None}


def agrees(accounting, requests):
    """Whether Rust Molly's own accounting has the tokens that the recorder saw."""
    def pairs(rows, given, made):
        # An unknown count is not 0, and sorts after every known one.
        return sorted(((r.get(given), r.get(made)) for r in rows), key=lambda pair: [(n is None, n or 0) for n in pair])

    sent = [r for r in requests if r["purpose"] == "write"]
    return pairs(accounting["attempts"], "prompt_tokens", "completion_tokens") == pairs(sent, "input_tokens", "output_tokens")


class FakeArm:
    """Stands in for one of the programs: asks for the file, writes it, repairs until it is right."""

    def __init__(self, name, attempts=3):
        self.name, self.attempts = name, attempts

    def run(self, case, home, recorder):
        wanted, text, tried, reason = reply_for(case, "fixed"), "", 0, "checks_failed"
        for tried in range(1, self.attempts + 1):
            recorder.attempt = tried
            try:
                status, doc = fetch(recorder.url, "POST", "/api/generate", {"model": "fake-model", "prompt": case["task"], "stream": False})
            except BenchError:
                status, doc = 0, {}
            if status != 200:
                reason = "model_unavailable"
                break
            text = doc["response"].removeprefix("```php\n").removesuffix("```\n")
            if text == wanted and case["expected"] == "fixed":
                reason = None
                break
        return {"claimed": "failed" if reason else "passed", "reason": reason, "steps": [], "diff": text, "attempts": tried, "agrees": None}


def fake_judge(case, diff, home):
    good = case["expected"] == "fixed" and diff == reply_for(case, "fixed")
    return {"outcome": "PASS" if good else "FAIL", "blockers": [] if good else ["not_the_known_fix"] if diff else ["empty_diff"], "isolation": None, "decided_by": "fake"}


def last_json(text):
    for line in reversed(text.strip().splitlines()):
        try:
            doc = json.loads(line)
        except ValueError:
            continue
        if isinstance(doc, dict):
            return doc
    try:
        doc = json.loads(text)
    except ValueError:
        return {}
    return doc if isinstance(doc, dict) else {}


def code_in(text):
    found = CODE.search(text)
    return found.group(1) if found else None


# One comparison.

def asked_for_work(requests):
    """The requests that asked for more than loading the model."""
    return [r for r in requests if r["purpose"] != "warm_up"]


def conclude(result, requests, judge):
    """PASS, FAIL and REVIEW_REQUIRED are the judge's. BLOCKED: the arm ended before it asked the model,
    whatever it called that. NOT_RUN: the model or the judge gave no answer, so nothing is known about
    the arm."""
    asked = asked_for_work(requests)
    if result["reason"] == "time_limit":
        return "FAIL", "time_limit", None
    if not asked:
        if requests and requests[-1]["outcome"] in ("refused", "no_reply"):
            return "NOT_RUN", "model_unavailable", None
        return "BLOCKED", result["reason"] or "asked_nothing", None
    if not result["diff"].strip() and any(r["outcome"] in ("refused", "no_reply") for r in asked):
        return "NOT_RUN", "model_unavailable", None
    verdict = judge(result["diff"])
    if verdict["outcome"] in ("PASS", "FAIL"):
        return verdict["outcome"], None if verdict["outcome"] == "PASS" else ",".join(verdict["blockers"]) or "failed", verdict
    outcome = "REVIEW_REQUIRED" if verdict["outcome"] == "REVIEW_REQUIRED" else "NOT_RUN"
    return outcome, ",".join(verdict["blockers"]) or outcome.lower(), verdict


def total(requests, key):
    """The sum, or null when one request did not report its count."""
    values = [r[key] for r in requests]
    return None if None in values else sum(values)


def cost(requests):
    given, made = total(requests, "input_tokens"), total(requests, "output_tokens")
    return {"requests": len(requests), "input_tokens": given, "output_tokens": made, "total_tokens": None if None in (given, made) else given + made,
            "requests_without_counts": sum(None in (r["input_tokens"], r["output_tokens"]) for r in requests)}


def split(requests):
    """Requests by the work they did: the first file of a run, its repairs, and reviews."""
    kinds = {"generation": [], "repair": [], "review": [], "warm_up": [], "unknown": []}
    for r in requests:
        kinds[("generation" if r["attempt"] == 1 else "repair") if r["purpose"] == "write" else r["purpose"]].append(r)
    return {**{k: cost(v) for k, v in kinds.items()}, "all": cost(requests)}


def compare(arms, judge, cases, plan, recorder, setup, out, load=lambda: None, play=lambda case: None, keep=None, say=lambda line: None):
    """Run the plan and append one line for each run, whatever became of it."""
    by_name = {a.name: a for a in arms}
    with tempfile.TemporaryDirectory(prefix="php-rust-", dir=keep, delete=keep is None) as folder:
        folder = Path(folder).resolve()
        for step in plan:
            case, arm = cases[step["case"]], by_name[step["arm"]]
            home = folder / f"{step['order']:03}-{step['case']}-{step['arm']}"
            home.mkdir()
            play(case)
            load_ms = load()
            recorder.begin()
            try:
                result = arm.run(case, home, recorder)
            finally:
                requests = recorder.end()
            outcome, reason, verdict = conclude(result, requests, lambda diff: judge(case, diff, home / "judge"))
            line = {"schema_version": VERSION, **setup, **step, "expected": case["expected"], "outcome": outcome, "reason": reason, "claimed": result["claimed"],
                    "claim_reason": result["reason"], "attempts": result["attempts"], "candidate_sha256": sha(result["diff"].encode()) if result["diff"].strip() else None,
                    "judge": verdict, "tokens": split(requests), "accounting_agrees": result["agrees"],
                    "process": added(result["steps"]) if result["steps"] else None, "model_load_ms": load_ms, "requests": requests}
            append(out, line)
            if keep is None:
                shutil.rmtree(home / "app", ignore_errors=True)
            say(f"{step['order']}/{len(plan)} {step['case']} {step['arm']}: {outcome}{f' ({reason})' if reason else ''}, the program said {result['claimed']}, {line['tokens']['all']['total_tokens']} tokens")


def calibrate(tools, cases, say=lambda line: None):
    """The judge must refuse a candidate that fixes nothing, and pass the known fix."""
    with tempfile.TemporaryDirectory(prefix="php-rust-check-") as folder:
        for case in cases.values():
            home = Path(folder).resolve() / case["id"]
            home.mkdir()
            wanted = [("wrong", "FAIL")] + ([("fixed", "PASS")] if case["expected"] == "fixed" else [])
            for kind, outcome in wanted:
                found = tools.judge(case, patch(case, reply_for(case, kind)), home / kind)
                if found["outcome"] != outcome:
                    raise BenchError(f"{case['id']}: the judge said {found['outcome']} for the {kind} candidate and not {outcome} ({', '.join(found['blockers'])})")
            say(f"{case['id']}: {', '.join(f'{kind} gives {outcome}' for kind, outcome in wanted)}")


def patch(case, text):
    with tempfile.TemporaryDirectory() as folder:
        git(folder, "init", "-q")
        path = Path(folder) / case["file"]
        path.parent.mkdir(parents=True)
        path.write_bytes((case["root"] / case["file"]).read_bytes())
        git(folder, "add", "-A")
        path.write_text(text)
        return git(folder, "diff", "--no-ext-diff")


def model_facts(url, model):
    """The installed model. The benchmark never downloads one."""
    status, tags = fetch(url, "GET", "/api/tags")
    listed = {m["name"]: m for m in (tags or {}).get("models", [])} if status == 200 else {}
    found = listed.get(model) or listed.get(f"{model}:latest")
    if found is None:
        raise BenchError(f"the model {model} is not installed in this Ollama")
    return {"name": model, "digest": found.get("digest"), "server": (fetch(url, "GET", "/api/version")[1] or {}).get("version")}


def load_model(url, model):
    """Load the model before each run and outside its time, so that no arm pays for it."""
    started = time.monotonic()
    status, _ = fetch(url, "POST", "/api/generate", {"model": model, "prompt": "", "keep_alive": "30m"}, timeout=1800)
    if status != 200:
        raise BenchError(f"Ollama could not load {model}: status {status}")
    return int((time.monotonic() - started) * 1000)


# Records and the report.

def check(line):
    return problems_in(line, json.loads(SCHEMA.read_text()))


def append(path, line):
    problems = check(line)
    if problems:
        raise BenchError(f"the record is not valid: {problems[0]}")
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a") as file:
        file.write(json.dumps(line, sort_keys=True) + "\n")


def read_runs(paths):
    out = []
    for path in paths:
        for number, text in enumerate(Path(path).read_text().splitlines(), 1):
            try:
                line = json.loads(text)
            except ValueError:
                raise BenchError(f"{Path(path).name}:{number} is not JSON") from None
            problems = check(line)
            if problems:
                raise BenchError(f"{Path(path).name}:{number}: {problems[0]}")
            out.append(line)
    return out


def is_accepted(run):
    """The program said it was done, and the judge agrees."""
    return run["claimed"] == "passed" and run["outcome"] == "PASS"


def spread(values):
    if not values or None in values:
        return "unknown"
    return f"{statistics.median(values):g}" + (f" ({min(values):g} to {max(values):g})" if len(set(values)) > 1 else "")


def table(head, rows):
    return "\n".join(["| " + " | ".join(head) + " |", "|" + " --- |" * len(head), *("| " + " | ".join(str(c) for c in row) + " |" for row in rows)])


def report(runs):
    """One table for each comparison. Runs with other programs, limits, cases or models are another
    comparison, also under the same name."""
    groups = {}
    for run in runs:
        key = json.dumps([run[k] for k in ("bench_id", "cohort_sha256", "model", "pins")], sort_keys=True)
        groups.setdefault(key, []).append(run)
    parts = []
    for group in groups.values():
        first = group[0]
        parts.append(f"## {first['bench_id']}\n\nModel: {first['model']['name']}. Attempts: {first['pins']['limits']['attempts']}. PHP isolation: {first['pins']['php_isolation']}."
                     + (" The model was scripted, so these numbers say nothing about either program." if first["model"]["source"] == "fake" else ""))
        rows, costs = [], []
        for case, arm in sorted({(r["case"], r["arm"]) for r in group}):
            mine = [r for r in group if (r["case"], r["arm"]) == (case, arm)]
            count = {o: sum(r["outcome"] == o for r in mine) for o in OUTCOMES}
            # A run that asked for nothing cost nothing, and would only make the arm look cheap.
            ran = [r for r in mine if r["outcome"] == "FAIL" or asked_for_work(r["requests"])]
            process = [r["process"] for r in ran if r["process"]]
            rows.append([case, mine[0]["expected"], arm, len(mine), sum(map(is_accepted, mine)), *count.values(),
                         sum(r["claimed"] == "passed" and r["outcome"] != "PASS" for r in mine)])
            whole = len(process) == len(ran)
            costs.append([case, arm, spread([r["attempts"] for r in ran]), *(spread([r["tokens"][k]["total_tokens"] for r in ran]) for k in ("generation", "repair", "review", "all")),
                          spread([round(p["wall_ms"] / 1000, 1) for p in process] if whole else []), spread([round(p["cpu_ms"] / 1000, 1) for p in process] if whole else []),
                          spread([p["peak_rss_bytes"] and round(p["peak_rss_bytes"] / 1e6) for p in process] if whole else [])])
        parts.append(table(["Case", "Expected", "Arm", "Runs", "Accepted", *OUTCOMES, "Said done, was not"], rows))
        parts.append(table(["Case", "Arm", "Attempts", "Generation tokens", "Repair tokens", "Review tokens", "All tokens", "Seconds", "CPU seconds", "Peak MB"], costs))
        lines = []
        for arm in ARMS:
            mine = [r for r in group if r["arm"] == arm and r["expected"] == "fixed"]
            if not mine:
                continue
            spent, good = [r["tokens"]["all"]["total_tokens"] for r in mine], sum(map(is_accepted, mine))
            each = "unknown, because a request did not report its tokens" if None in spent else "none was accepted" if not good else f"{sum(spent) / good:.0f}"
            lines.append(f"- {arm}: {good} of {len(mine)} runs accepted. Tokens for each accepted task, with the failed runs in the sum: {each}.")
        parts.append("Cases that can be fixed:\n\n" + "\n".join(lines) if lines else "No case that can be fixed.")
        off = sum(r["accounting_agrees"] is False for r in group)
        if off:
            parts.append(f"In {off} runs, Rust Molly's own accounting did not have the tokens that the recorder saw.")
    return "\n\n".join(parts) + "\n"


def options():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("check", "run"):
        sub = commands.add_parser(name)
        sub.add_argument("--app", help="a Laravel application with its packages and sifrious/molly installed")
        sub.add_argument("--molly-core", help="the molly-core program")
        sub.add_argument("--php", default="php")
        sub.add_argument("--cases", nargs="+")
    sub.add_argument("--runner", choices=("molly", "fake"), required=True, help="fake starts neither program")
    sub.add_argument("--fake-model", action="store_true", help="the real programs with a scripted model")
    sub.add_argument("--script", nargs="+", choices=("fixed", "wrong", "broken"), default=["fixed"], help="what the scripted model answers, one for each file request")
    sub.add_argument("--model")
    sub.add_argument("--ollama", default="http://127.0.0.1:11434")
    sub.add_argument("--reps", type=int, default=2)
    sub.add_argument("--seed", type=int, default=1)
    sub.add_argument("--attempts", type=int, default=3)
    sub.add_argument("--request-timeout", type=int, default=600)
    sub.add_argument("--run-limit", type=int, default=3600)
    isolation = sub.add_mutually_exclusive_group()
    isolation.add_argument("--php-container", help="the verifier image for PHP Molly (MOLLY_SANDBOX_CONTAINER)")
    isolation.add_argument("--php-without-sandbox", action="store_true", help="let PHP Molly run what the model wrote without a sandbox (MOLLY_SANDBOX_ALLOW_UNSAFE)")
    sub.add_argument("--bench-id", required=True)
    sub.add_argument("--out", required=True)
    sub.add_argument("--keep", help="keep the folders of the runs below this folder. They hold prompts and paths")
    for name in ("report", "validate"):
        commands.add_parser(name).add_argument("files", nargs="+")
    commands.add_parser("freeze")
    return parser


def run_command(args, cases, cohort, say):
    if args.reps < 1:
        raise BenchError("--reps is 1 or more")
    fake = args.runner == "fake"
    if not (fake or args.fake_model) and not args.model:
        raise BenchError("name the installed model with --model")
    model = "fake-model" if fake or args.fake_model else args.model
    if fake:
        arms, judge = [FakeArm(name, args.attempts) for name in ARMS], fake_judge
        pins = {"php": None, "molly_core": None, "molly_core_sha256": None, "php_molly": None, "php_isolation": "none", "platform": f"{platform.system()} {platform.machine()}",
                "limits": {"attempts": args.attempts, "request_timeout_s": args.request_timeout, "run_limit_s": args.run_limit}}
        return run_plan(args, cases, cohort, model, arms, judge, pins, say)
    with Tools(App(args.app), args.molly_core, args.php, model, args.attempts, args.request_timeout, args.run_limit,
               "none" if args.php_without_sandbox else args.php_container or "default") as tools:
        calibrate(tools, cases, say)
        run_plan(args, cases, cohort, model, [PhpArm(tools), RustArm(tools)], tools.judge, tools.pins(), say)


def run_plan(args, cases, cohort, model, arms, judge, pins, say):
    scripted = FakeModel() if model == "fake-model" else None
    try:
        url = scripted.__enter__().url if scripted else args.ollama
        facts = {**model_facts(url, model), "source": "fake" if scripted else "ollama"}
        setup = {"bench_id": args.bench_id, "recorded_on": datetime.date.today().isoformat(), "runner": args.runner, "cohort_sha256": cohort, "seed": args.seed, "model": facts, "pins": pins}
        with Recorder(url) as recorder:
            compare(arms, judge, cases, schedule(list(cases), args.reps, args.seed), recorder, setup, args.out, keep=args.keep, say=say,
                    load=(lambda: None) if scripted else lambda: load_model(url, model), play=(lambda case: scripted.play(case, args.script)) if scripted else lambda case: None)
    finally:
        if scripted:
            scripted.__exit__()


def main(argv=None):
    args = options().parse_args(argv)

    def say(line):
        print(line, file=sys.stderr, flush=True)

    try:
        if args.command == "freeze":
            freeze()
        elif args.command in ("report", "validate"):
            runs = read_runs(args.files)
            print(report(runs) if args.command == "report" else f"{len(runs)} records are valid")
        else:
            if getattr(args, "runner", "molly") == "molly" and not (args.app and args.molly_core):
                raise BenchError("give --app and --molly-core")
            cases, cohort = load_cohort(only=args.cases)
            if args.command == "check":
                with Tools(App(args.app), args.molly_core, args.php) as tools:
                    calibrate(tools, cases, say)
            else:
                run_command(args, cases, cohort, say)
    except BenchError as error:
        print(f"compare_php_rust: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
