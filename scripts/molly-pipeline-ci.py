#!/usr/bin/env python3
"""Record a confirmed GitHub push, or import exact Actions results into Molly.

Use trusted local coordinator configuration and a GitHub CLI login with read
access. This process never pushes, triggers a run, retries work, or uses a model.
"""

import argparse
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import sys
from types import SimpleNamespace
from urllib.parse import quote, urlencode

spec = importlib.util.spec_from_file_location(
    "actions_receipt", Path(__file__).with_name("github-actions-receipt.py")
)
actions = importlib.util.module_from_spec(spec)
spec.loader.exec_module(actions)

CHECKS = {
    "implementation": ("Molly PHP unit", "Molly Rust core"),
    "docs": ("Molly docs only",),
}
IDENTIFIER = re.compile(r"[A-Za-z0-9_.-]{1,128}\Z")
SHA = re.compile(r"[0-9a-f]{40}\Z")
WORKFLOW_PATH = ".github/workflows/molly-pipeline.yml"


def require(condition, message):
    if not condition:
        raise actions.ReceiptError(message)


def valid_name(s):
    return bool(IDENTIFIER.fullmatch(s)) and s not in (".", "..")


def branch_for(args):
    require(valid_name(args.ticket) and 0 < args.attempt <= 2**32 - 1,
            "Invalid ticket or attempt")
    require(len(names := args.repo.split("/")) == 2
            and all(valid_name(name) and name == name.lower() for name in names)
            and SHA.fullmatch(args.sha), "Use canonical lower-case repo and exact pushed SHA")
    return f"molly-ci/{args.lane}/{args.ticket}-attempt-{args.attempt}"


def remote_branch(args, branch, api):
    ref = api(f"repos/{args.repo}/git/ref/heads/{quote(branch, safe='/')}")
    require(ref.get("ref") == f"refs/heads/{branch}"
            and ref.get("object", {}).get("type") == "commit"
            and ref["object"].get("sha") == args.sha,
            "The GitHub attempt branch does not point to the accepted candidate SHA")


def run_for(args, branch, api):
    query = urlencode({"head_sha": args.sha, "event": "push", "branch": branch, "per_page": 2})
    result = api(f"repos/{args.repo}/actions/workflows/{args.workflow_id}/runs?{query}")
    runs = result.get("workflow_runs", [])
    require(result.get("total_count") == 1 and len(runs) == 1,
            "No unique GitHub Actions run for the bound branch, workflow and SHA")
    run_id = runs[0].get("id")
    require(type(run_id) is int and run_id > 0, "Invalid GitHub Actions run ID")
    return run_id


def event_for(args, branch, api):
    require(args.workflow_id > 0 and SHA.fullmatch(args.workflow_blob),
            "An approved workflow ID and a trusted workflow blob are required")
    run_id = run_for(args, branch, api)
    base = f"repos/{args.repo}/actions/runs/{run_id}"
    run = api(base)
    attempt = run.get("run_attempt")
    require(run.get("head_branch") == branch and type(attempt) is int and attempt > 0
            and run.get("status") == "completed", "The bound GitHub Actions run is not complete")
    jobs = api(f"{base}/attempts/{attempt}/jobs?per_page=100", paginate=True)
    pinned_workflow = api(f"repos/{args.repo}/contents/{WORKFLOW_PATH}?ref={args.sha}")
    current = api(base)
    require(current.get("head_branch") == branch and current.get("run_attempt") == attempt,
            "The Actions run changed while reading required jobs")

    # Read every required job before sending any CI result. A partial run can
    # never retain an accepted success and mix it with a later rerun attempt.
    checks = {}
    for check in CHECKS[args.lane]:
        binding = SimpleNamespace(**vars(args), run_id=run_id, check=check,
                                  workflow_path=WORKFLOW_PATH)
        checks[check] = actions.normalise(binding, current, jobs, pinned_workflow)["event"]["success"]
    remote_branch(args, branch, api)

    return {
        "event": "ci_batch", "ticket": args.ticket, "attempt": args.attempt,
        "repo": args.repo, "sha": args.sha, "checks": checks,
        "run_id": run_id, "run_attempt": attempt,
    }


def record(args, event):
    result = subprocess.run(
        [args.coordinator, "pipeline", args.database],
        input=json.dumps({"event": event}, separators=(",", ":")).encode(),
        capture_output=True, check=True, timeout=30,
    )
    return json.loads(result.stdout)


def handoff(args, api=actions.gh_api, accept=record):
    branch = branch_for(args)
    remote_branch(args, branch, api)
    if args.operation == "record-push":
        return [accept(args, {
            "event": "pushed", "ticket": args.ticket, "attempt": args.attempt,
            "repo": args.repo, "sha": args.sha,
        })]
    return [accept(args, event_for(args, branch, api))]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="operation", required=True)
    for operation in ("record-push", "verify"):
        command = commands.add_parser(operation)
        for flag in ("coordinator", "database", "repo", "ticket", "sha"):
            command.add_argument("--" + flag, required=True)
        command.add_argument("--attempt", type=int, required=True)
        command.add_argument("--lane", choices=tuple(CHECKS), required=True)
        if operation == "verify":
            command.add_argument("--workflow-id", type=int, required=True)
            command.add_argument("--workflow-blob", required=True)
    args = parser.parse_args()
    try:
        print(json.dumps({"outcomes": handoff(args)}, separators=(",", ":")))
        return 0
    except (ValueError, subprocess.SubprocessError, OSError, TypeError, KeyError, AttributeError) as error:
        print(f"Could not confirm Molly handoff: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
