#!/usr/bin/env python3
"""Trusted private-packet adapter for molly-core pipeline; never pushes."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import fcntl
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import subprocess
import stat
import sys
import threading
import time
from urllib.parse import urlsplit

NAME = re.compile(r"[A-Za-z0-9_.-]{1,128}\Z")
SHA = re.compile(r"[0-9a-f]{40}\Z")
DIGEST = re.compile(r"[0-9a-f]{64}\Z")


class Refusal(Exception):
    def __init__(self, reason, detail):
        super().__init__(detail)
        self.reason = reason


def require(condition, reason, detail):
    if not condition:
        raise Refusal(reason, detail)


def command(args, data=None, env=None):
    return subprocess.run(args, input=data, capture_output=True, check=True, env=env)


def git(repo, *args):
    return command(["git", "-C", str(repo), *args]).stdout


def create_entry(coordinator, database, event, next_worker=None):
    request = {"event": event, "next_worker": next_worker}
    return json.loads(command(
        [coordinator, "pipeline", database], json.dumps(request).encode()
    ).stdout)


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def loopback(url):
    parts = urlsplit(url)
    require(parts.scheme == "http" and not parts.username and not parts.password
            and parts.path in ("", "/") and not parts.query and not parts.fragment
            and parts.hostname is not None,
            "packet_invalid", "use a plain loopback HTTP Ollama origin")
    try:
        valid = ipaddress.ip_address(parts.hostname).is_loopback
        _ = parts.port
    except ValueError:
        valid = False
    require(valid, "packet_invalid", "use a numeric loopback Ollama address with a valid port")
    return url.rstrip("/")


def packet(task_file, workflow):
    task = json.loads(task_file.read_bytes())
    revision = task.get("revision", "")
    require(isinstance(revision, str) and SHA.fullmatch(revision), "packet_invalid", "task needs a full pinned Git commit")
    repo_field = Path(task["repo"])
    require(not repo_field.is_absolute() and ".." not in repo_field.parts,
            "packet_invalid", "task repository must be relative")
    repo = (task_file.parent / repo_field).resolve(strict=True)
    require(Path(os.fsdecode(git(repo, "rev-parse", "--show-toplevel").strip())) == repo,
            "packet_invalid", "packet must name a repository root")
    require(git(repo, "cat-file", "-t", revision).strip() == b"commit", "packet_invalid", "pinned commit unavailable")
    return task, repo, revision, {"task": sha256(task_file), "workflow": sha256(workflow)}


def frozen_packet(manifest, lease, policy):
    spec = lease["spec"]
    entry = manifest[spec["ticket"]]
    private = policy == "private"
    fields = {"repo", "task", "workflow", "pins", "loop"} if private else {"repo", "task", "workflow", "pins"}
    require(set(entry) == fields and entry["repo"] == spec["repo"],
            "packet_invalid", "manifest repository or fields do not match claim")
    task_file, workflow = (Path(entry[key]).resolve(strict=True) for key in ("task", "workflow"))
    task, repo, revision, actual = packet(task_file, workflow)
    loop = read_loop(Path(entry["loop"])) if private else None
    if loop is not None:
        actual["loop"] = hashlib.sha256(loop).hexdigest()
    require(entry["pins"] == actual and sorted(task["authorized_files"]) == sorted(spec["writes"]),
            "packet_invalid", "manifest digest or task write scope does not match claim")
    return task_file, workflow, repo, revision, loop


def read_loop(path):
    # Only a trusted local operator supplies an envelope. The native gate,
    # not this bridge, authenticates its task/step/test-binding structure.
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as handle:
        info = os.fstat(handle.fileno())
        require(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid() and info.st_nlink == 1
                and not (info.st_mode & 0o077) and info.st_size <= 8_388_608,
                "packet_invalid", "private loop must be a bounded owner-only file with one link")
        data = handle.read(8_388_609)
    require(0 < len(data) <= 8_388_608, "packet_invalid", "invalid private loop size")
    return data


def private_loop_args(root, data):
    if data is None:
        return []
    info = root.stat()
    require(info.st_uid == os.getuid() and stat.S_IMODE(info.st_mode) == 0o700 and not root.is_symlink(),
            "packet_invalid", "private attempt directory must be owner-only")
    sealed = root / "loop.private.json"
    try:
        with os.fdopen(os.open(sealed, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600), "wb") as file:
            file.write(data)
    except FileExistsError:
        require(read_loop(sealed) == data, "packet_invalid", "resumed private loop does not match its pin")
    return ["--loop", str(sealed)]


def private_preflight(argv, env):
    try:
        result = json.loads(command(argv + ["--private-preflight", "true"], env=env).stdout)
    except (subprocess.CalledProcessError, ValueError, KeyError) as error:
        raise Refusal("packet_invalid", "native private preflight refused this attempt") from error
    require(isinstance(result, dict) and result.get("status") == "private_protocol_ready"
            and type(result.get("model_requests")) is int and result["model_requests"] == 0,
            "packet_invalid", "native private preflight did not confirm the required loop")


def passed_diff(evidence, summary, task, workflow):
    run = (evidence / summary["run_id"]).resolve(strict=True)
    require(run.parent == evidence and run == Path(summary["evidence"]).resolve(strict=True),
            "evidence_invalid", "evidence is not in the attempt directory")
    require((run / "task.json").read_bytes() == task.read_bytes() and
            (run / "workflow.yaml").read_bytes() == workflow.read_bytes(),
            "evidence_invalid", "runner did not use the pinned packet")
    diff = (run / "candidate.diff").read_bytes()
    require(diff and json.loads((run / "verdict.json").read_bytes())["outcome"] == "PASS",
            "evidence_invalid", "candidate is empty or final verdict is not PASS")
    matching = any(
        (receipt.parent / "candidate.diff").read_bytes() == diff
        and json.loads(receipt.read_bytes())["outcome"] == "PASS"
        for receipt in run.glob("verify/attempt-*/verdict.json")
    )
    require(matching, "evidence_invalid", "no independent PASS for the exact candidate diff")
    return diff


def make_commit(root, repository, revision, expected, diff, ticket):
    destination = root / "commit-repo"
    command(["git", "clone", "--shared", "--no-checkout", str(repository), str(destination)])
    git(destination, "remote", "remove", "origin")
    git(destination, "read-tree", revision)
    try:
        command(["git", "-C", str(destination), "apply", "--cached", "--whitespace=nowarn", "-"], diff)
    except subprocess.CalledProcessError as error:
        raise Refusal("scope_refused", "could not apply verified diff to its pinned base") from error
    actual = git(destination, "diff", "--cached", "--name-status", "-z", "--no-renames", revision, "--").split(b"\0")[:-1]
    changes = list(zip(actual[::2], actual[1::2]))
    require(changes and len(actual) == 2 * len(changes) and all(
        action in (b"M", b"A", b"D") and os.fsdecode(path) in expected
        for action, path in changes
    ), "scope_refused", "independent Git review found changes outside the claimed write scope")
    tree = git(destination, "write-tree").strip().decode()
    sha = git(destination, "-c", "user.name=Molly local builder", "-c", "user.email=molly-local@localhost",
              "commit-tree", tree, "-p", revision, "-m", f"Implement {ticket}").strip().decode()
    git(destination, "update-ref", "refs/heads/pipeline-candidate", sha)
    return sha


def triage_receipt(path):
    require(not path.is_symlink() and path.is_file() and path.stat().st_size <= 4096,
            "packet_invalid", "triage must be a regular local receipt of at most 4 KiB")
    with path.open("rb") as handle:
        data = handle.read(4097)
    digest = hashlib.sha256(data).hexdigest()
    receipt = json.loads(data)
    require(len(data) <= 4096 and path.name == digest + ".json"
            and isinstance(receipt, dict) and set(receipt) ==
            {"schema", "ticket", "attempt", "repo", "classification", "failure", "remedy"}
            and receipt["schema"] == "molly.pipeline-triage.v1"
            and receipt["classification"] == "retryable" and isinstance(receipt["remedy"], str)
            and 1 <= len(receipt["remedy"].strip()) <= 1200
            and all(ch.isprintable() or ch == "\n" for ch in receipt["remedy"]),
            "packet_invalid", "triage receipt digest, schema or bounded remedy is invalid")
    failure = receipt["failure"]
    require(isinstance(receipt["ticket"], str) and NAME.fullmatch(receipt["ticket"])
            and isinstance(receipt["repo"], str) and re.fullmatch(r"[a-z0-9_.-]+/[a-z0-9_.-]+", receipt["repo"])
            and type(receipt["attempt"]) is int and 1 <= receipt["attempt"] < 3
            and isinstance(failure, dict) and (failure == {"reason": "run_failed"}
                 or set(failure) == {"sha", "check"} and isinstance(failure["sha"], str)
                 and SHA.fullmatch(failure["sha"]) and isinstance(failure["check"], str)
                 and 1 <= len(failure["check"]) <= 128 and failure["check"].isprintable()),
            "packet_invalid", "triage does not name a retryable failed step")
    return receipt, digest


SEND_BACK = "molly.pipeline-review-send-back.v1"
HELD = ("ticket", "repo", "attempt", "sha", "verifier_sha256", "diff_sha256", "review_sha256")
LOCKED = ("protected", "required_tests", "verification", "authorized_files", "revision")


def send_back_notes(path):
    """Reviewer notes for a held candidate, or None when the file is another kind of receipt."""
    require(not path.is_symlink() and path.is_file() and path.stat().st_size <= 8192,
            "packet_invalid", "retry receipt must be a regular local file of at most 8 KiB")
    with path.open("rb") as handle:
        data = handle.read(8193)
    try:
        receipt = json.loads(data)
    except ValueError:
        return None
    if not isinstance(receipt, dict) or receipt.get("schema") != SEND_BACK:
        return None
    keys = [key for key in ("notes", "corrective_requirement") if key in receipt]
    require(len(data) <= 8192 and path.name == hashlib.sha256(data).hexdigest() + ".json"
            and len(keys) == 1 and set(receipt) == {"schema", *HELD, keys[0]},
            "packet_invalid", "review send-back notes digest or fields are invalid")
    notes = receipt[keys[0]]
    require(isinstance(notes, str) and 1 <= len(notes.strip()) <= 4000
            and all(ch.isprintable() or ch == "\n" for ch in notes)
            and isinstance(receipt["ticket"], str) and NAME.fullmatch(receipt["ticket"])
            and isinstance(receipt["repo"], str)
            and type(receipt["attempt"]) is int and 1 <= receipt["attempt"] < 3
            and isinstance(receipt["sha"], str) and SHA.fullmatch(receipt["sha"])
            and all(isinstance(receipt[key], str) and DIGEST.fullmatch(receipt[key]) for key in HELD[4:]),
            "packet_invalid", "review send-back notes do not name one held candidate with bounded text")
    return receipt, notes


def retry_packet(path, leased, original, repo, root):
    digest = leased.get("retry_evidence")
    require(digest is None or isinstance(digest, str) and DIGEST.fullmatch(digest),
            "packet_invalid", "invalid retry evidence digest")
    if digest is None:
        return original
    require(path is not None, "packet_invalid", "retry needs its private triage receipt directory")
    sent_back = send_back_notes(path / (digest + ".json"))
    if sent_back is None:
        receipt, _ = triage_receipt(path / (digest + ".json"))
        guidance = f"Local triage for previous attempt ({digest}): {receipt['remedy']}"
    else:
        receipt, notes = sent_back
        guidance = (f"Reviewer notes for held attempt {receipt['attempt']} at {receipt['sha']} "
                    f"({digest}): {notes}")
    spec = leased["spec"]
    require(receipt["ticket"] == spec["ticket"] and receipt["repo"] == spec["repo"]
            and receipt["attempt"] == leased["attempt"] - 1,
            "packet_invalid", "retry receipt is not for this exact prior attempt")
    source = root / "pinned-repo"
    if not source.is_symlink():
        source.symlink_to(repo, target_is_directory=True)
    require(source.resolve(strict=True) == repo, "packet_invalid", "retry repository does not match pinned root")
    pinned = json.loads(original.read_bytes())
    retry = dict(pinned, repo=source.name, description=pinned["description"] + "\n\n" + guidance)
    require(all(retry.get(key) == pinned.get(key) for key in LOCKED),
            "packet_invalid", "retry task must keep the pinned tests, scope and revision")
    encoded = json.dumps(retry).encode()
    derived = root / "retry-task.json"
    if not derived.exists():
        with derived.open("xb") as file:
            file.write(encoded)
    require(not derived.is_symlink() and derived.read_bytes() == encoded,
            "packet_invalid", "resumed retry task does not match its fixed receipt")
    return derived


def build(args, manifest, leased, base_dir):
    spec, attempt = leased["spec"], leased["attempt"]
    ticket = spec["ticket"]
    require(NAME.fullmatch(ticket) is not None and ticket not in (".", ".."),
            "packet_invalid", "lease ticket is not a safe path")
    root = base_dir / f"{ticket}-attempt-{attempt}"
    task, workflow, repo, revision, loop = frozen_packet(manifest, leased, args.packet_policy)
    if loop is not None and leased.get("retry_evidence") is not None:
        digest = leased["retry_evidence"]
        valid_sb = (
            attempt == 2
            and args.triage_dir is not None
            and isinstance(digest, str)
            and DIGEST.fullmatch(digest) is not None
            and send_back_notes(args.triage_dir / (digest + ".json")) is not None
        )
        require(valid_sb,
                "packet_invalid", "private rework allows at most one valid review send-back retry")
    root.mkdir(mode=0o700, exist_ok=True)
    orig_task_sha = sha256(task)
    task = retry_packet(args.triage_dir, leased, task, repo, root)
    if loop is not None and leased.get("retry_evidence") is not None:
        doc = json.loads(loop)
        cp = doc.get("private_protocol", {}).get("checkpoint")
        if isinstance(cp, dict) and cp.get("task_sha256") == orig_task_sha:
            new_sha = sha256(task)
            cp["task_sha256"] = new_sha
            prev = None
            def _canon(obj):
                if isinstance(obj, dict):
                    return {k: _canon(obj[k]) for k in sorted(obj)}
                if isinstance(obj, list):
                    return [_canon(x) for x in obj]
                return obj
            new_receipts = []
            for rec in cp.get("receipts", []):
                outs = {}
                for k, v in sorted(rec.get("outputs", {}).items()):
                    val = v["value"]
                    sha = v["sha256"]
                    if isinstance(val, dict) and val.get("task_sha256") == orig_task_sha:
                        val = dict(val, task_sha256=new_sha)
                        sha = hashlib.sha256(json.dumps(val, separators=(",", ":"), ensure_ascii=False, sort_keys=True).encode("utf-8")).hexdigest()
                    outs[k] = {"sha256": sha, "value": val}
                ordered = {
                    "stage": rec["stage"],
                    "stage_id": rec["stage_id"],
                    "prior_receipt_sha256": prev,
                    "task_sha256": new_sha,
                    "base_revision": rec["base_revision"],
                    "profile_sha256": rec["profile_sha256"],
                    "outputs": outs,
                }
                raw_rec = json.dumps(ordered, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
                prev = hashlib.sha256(raw_rec).hexdigest()
                new_receipts.append(ordered)
            cp["receipts"] = new_receipts
            loop = json.dumps(doc).encode()
    environment = dict(os.environ, MOLLY_HOME=str(root / "home"),
                       MOLLY_PROVIDERS="ollama", MOLLY_LOCAL_MODEL_SLOT=str(args.model_slot))
    (root / "home").mkdir(mode=0o700, exist_ok=True)
    evidence = root / "evidence"
    argv = [args.runner, "run", "--task", str(task), "--workflow", str(workflow),
            "--state", str(root / "state"), "--evidence", str(evidence),
            "--run-id", "build", "--ollama", args.ollama, *private_loop_args(root, loop)]
    if loop is not None:
        private_preflight(argv, environment)
    try:
        raw = command(argv, env=environment).stdout
        summary = json.loads(raw)
        require(summary["verdict"] == "PASS", "run_failed", "Molly run not accepted")
    except (subprocess.CalledProcessError, ValueError, KeyError) as error:
        raise Refusal("run_failed", "Molly did not return a passing run") from error
    try:
        diff = passed_diff(evidence, summary, task, workflow)
    except (OSError, ValueError, KeyError) as error:
        raise Refusal("evidence_invalid", "could not verify local evidence") from error
    try:
        return make_commit(root, repo, revision, set(spec["writes"]), diff, ticket)
    except subprocess.CalledProcessError as error:
        raise Refusal("commit_failed", "could not create isolated local commit") from error


def submit_triage(args, accepted):
    if args.triage_dir is None or getattr(args, "packet_policy", "ordinary") == "private":
        return
    paths = sorted(args.triage_dir.glob("*.json"))
    require(len(paths) <= 256, "packet_invalid", "archive old private triage receipts before continuing")
    for path in paths:
        if path.name in accepted:
            continue
        try:
            if send_back_notes(path) is not None:
                # Only `molly-core pipeline-review-send-back` can submit this receipt.
                accepted.add(path.name)
                continue
            receipt, digest = triage_receipt(path)
        except (Refusal, OSError, ValueError, KeyError, TypeError):
            accepted.add(path.name)
            print("pipeline: skipped an invalid private triage receipt", file=sys.stderr, flush=True)
            continue
        event = {key: receipt[key] for key in ("ticket", "attempt", "repo", "classification", "failure")}
        event.update(event="triaged_retry", evidence_sha256=digest)
        if create_entry(args.coordinator, args.database, event)["changed"]:
            accepted.add(path.name)


def drive(args, manifest):
    require(args.packet_policy == "ordinary" or args.triage_dir is None or not args.watch,
            "packet_invalid", "private rework needs a new approved packet, not a watched triage directory")
    args.ollama = loopback(args.ollama)
    require(NAME.fullmatch(args.worker) and args.worker not in (".", "..") and len(args.worker) <= 120,
            "packet_invalid", "worker is not a safe pool identity")
    args.database = str(Path(args.database).resolve())
    args.triage_dir = (Path(args.triage_dir).resolve(strict=True) if args.triage_dir else None)
    args.model_slot = Path(args.model_slot or args.database + ".model.sqlite").resolve()
    require(args.model_slot != Path(args.database), "packet_invalid", "use a separate database for the model slot")
    base_dir = Path(args.attempt_dir).resolve()
    base_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    if args.workers > 1:
        require(json.loads(command([args.runner, "pipeline-capabilities"]).stdout)["local_model_slot"],
                "packet_invalid", "parallel builds require a runner that supports the model slot")
    budget = args.max_jobs
    scheduler = threading.Lock()
    stop = threading.Event()
    accepted = set()

    def next_claim(worker, event=None):
        nonlocal budget
        with scheduler:
            if event is None:
                if budget == 0 or stop.is_set():
                    return None
                submit_triage(args, accepted)
                event = {"event": "claim", "worker": worker}
                result = create_entry(args.coordinator, args.database, event)
            else:
                result = create_entry(args.coordinator, args.database, event)
                require(result["changed"], "packet_invalid", "coordinator refused current build completion")
                print(json.dumps(event), flush=True)
                return None
            if result["claim"] is not None:
                budget -= 1
            return result["claim"]

    def lane(worker):
        lock_file = Path(args.database).with_name(Path(args.database).name + "." + worker + ".lock")
        with os.fdopen(os.open(lock_file, os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600), "rb") as slot:
            try:
                fcntl.flock(slot, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise Refusal("lease_busy", "this worker identity is already active") from error
            while not stop.is_set():
                leased = next_claim(worker)
                if leased is None:
                    if not args.watch or budget == 0:
                        return
                    stop.wait(0.25)
                    continue
                spec = leased["spec"]
                event = {"ticket": spec["ticket"], "repo": spec["repo"], "attempt": leased["attempt"], "worker": worker}
                try:
                    event.update(event="built", sha=build(args, manifest, leased, base_dir))
                except Refusal as error:
                    event.update(event="build_failed", reason=error.reason)
                except (OSError, ValueError, KeyError, subprocess.CalledProcessError):
                    event.update(event="build_failed", reason="packet_invalid")
                next_claim(worker, event)

    def worker(name):
        try:
            lane(name)
        except BaseException:
            stop.set()
            raise

    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = [pool.submit(worker, args.worker if index == 0 else f"{args.worker}-{index + 1}")
                   for index in range(args.workers)]
        try:
            for future in futures:
                future.result()
        finally:
            stop.set()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="operation", required=True)
    pin = sub.add_parser("pin", help="validate packet, print manifest entry; no model or coordinator action")
    for option in ("ticket", "repo", "task", "workflow"):
        pin.add_argument("--" + option, required=True)
    pin.add_argument("--loop", help="caller-approved private native loop envelope")
    run = sub.add_parser("drive")
    for option in ("manifest", "database", "attempt-dir", "coordinator", "runner", "worker", "ollama"):
        run.add_argument("--" + option, required=True)
    run.add_argument("--packet-policy", choices=("private", "ordinary"), default="private")
    run.add_argument("--max-jobs", type=int, default=1)
    run.add_argument("--workers", type=int, default=1)
    run.add_argument("--watch", action="store_true", help="keep idle slots available for new work or triage")
    run.add_argument("--triage-dir", help="private directory of hash-named retryable review receipts")
    run.add_argument("--model-slot", help="shared local SQLite slot for heavyweight requests")
    args = parser.parse_args()
    try:
        if args.operation == "pin":
            task, workflow = (Path(getattr(args, key)).resolve(strict=True) for key in ("task", "workflow"))
            _, _, _, pins = packet(task, workflow)
            entry = {"repo": args.repo, "task": str(task), "workflow": str(workflow), "pins": pins}
            if args.loop is not None:
                loop = Path(os.path.abspath(args.loop))
                pins["loop"] = hashlib.sha256(read_loop(loop)).hexdigest()
                entry["loop"] = str(loop)
            print(json.dumps({args.ticket: entry}))
        else:
            require(1 <= args.max_jobs <= 32 and 1 <= args.workers <= 8,
                    "packet_invalid", "max-jobs must be 1–32; workers must be 1–8")
            drive(args, json.loads(Path(args.manifest).read_bytes()))
    except (Refusal, OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(f"pipeline: {error if isinstance(error, Refusal) else type(error).__name__}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
