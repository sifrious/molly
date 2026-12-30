#!/usr/bin/env python3
"""Trusted private-packet adapter for molly-core pipeline; never pushes."""
import argparse
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import urlsplit

NAME = re.compile(r"[A-Za-z0-9_.-]{1,128}\Z")
SHA = re.compile(r"[0-9a-f]{40}\Z")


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


def frozen_packet(manifest, lease):
    spec = lease["spec"]
    entry = manifest[spec["ticket"]]
    require(set(entry) == {"repo", "task", "workflow", "pins"} and entry["repo"] == spec["repo"],
            "packet_invalid", "manifest repository or fields do not match claim")
    task_file, workflow = (Path(entry[key]).resolve(strict=True) for key in ("task", "workflow"))
    task, repo, revision, actual = packet(task_file, workflow)
    require(entry["pins"] == actual and sorted(task["authorized_files"]) == sorted(spec["writes"]),
            "packet_invalid", "manifest digest or task write scope does not match claim")
    return task_file, workflow, repo, revision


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


def build(args, manifest, leased, base_dir):
    spec, attempt = leased["spec"], leased["attempt"]
    ticket = spec["ticket"]
    require(NAME.fullmatch(ticket) is not None and ticket not in (".", ".."),
            "packet_invalid", "lease ticket is not a safe path")
    root = base_dir / f"{ticket}-attempt-{attempt}"
    root.mkdir(mode=0o700, exist_ok=True)
    task, workflow, repo, revision = frozen_packet(manifest, leased)
    environment = dict(os.environ, MOLLY_HOME=str(root / "home"))
    (root / "home").mkdir(mode=0o700, exist_ok=True)
    evidence = root / "evidence"
    try:
        raw = command([args.runner, "run", "--task", str(task), "--workflow", str(workflow),
                       "--state", str(root / "state"), "--evidence", str(evidence),
                       "--run-id", "build", "--ollama", args.ollama], env=environment).stdout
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


def drive(args, manifest):
    args.ollama = loopback(args.ollama)
    base_dir = Path(args.attempt_dir).resolve()
    base_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    result = create_entry(args.coordinator, args.database, {"event": "claim", "worker": args.worker})
    for index in range(args.max_jobs):
        leased = result["claim"]
        if leased is None:
            break
        spec = leased["spec"]
        event = {"ticket": spec["ticket"], "repo": spec["repo"], "attempt": leased["attempt"], "worker": args.worker}
        try:
            event.update(event="built", sha=build(args, manifest, leased, base_dir))
        except Refusal as error:
            event.update(event="build_failed", reason=error.reason)
        except (OSError, ValueError, KeyError, subprocess.CalledProcessError):
            event.update(event="build_failed", reason="packet_invalid")
        next_worker = args.worker if index + 1 < args.max_jobs else None
        result = create_entry(args.coordinator, args.database, event, next_worker)
        require(result["changed"], "packet_invalid", "coordinator refused current build completion")
        print(json.dumps(event), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="operation", required=True)
    pin = sub.add_parser("pin", help="validate packet, print manifest entry; no model or coordinator action")
    for option in ("ticket", "repo", "task", "workflow"):
        pin.add_argument("--" + option, required=True)
    run = sub.add_parser("drive")
    for option in ("manifest", "database", "attempt-dir", "coordinator", "runner", "worker", "ollama"):
        run.add_argument("--" + option, required=True)
    run.add_argument("--max-jobs", type=int, default=1)
    args = parser.parse_args()
    try:
        if args.operation == "pin":
            task, workflow = (Path(getattr(args, key)).resolve(strict=True) for key in ("task", "workflow"))
            _, _, _, pins = packet(task, workflow)
            print(json.dumps({args.ticket: {"repo": args.repo, "task": str(task), "workflow": str(workflow), "pins": pins}}))
        else:
            require(1 <= args.max_jobs <= 32, "packet_invalid", "max-jobs must be 1–32")
            drive(args, json.loads(Path(args.manifest).read_bytes()))
    except (Refusal, OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(f"pipeline: {error if isinstance(error, Refusal) else type(error).__name__}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
