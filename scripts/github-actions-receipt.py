#!/usr/bin/env python3
"""Emit a local Molly pipeline event for one configured GitHub Actions job.

Only trusted local configuration may supply the repository, workflow ID and job
name. Select the candidate run explicitly; do not source these flags from a PR
body or a webhook. This tool reads GitHub via gh and never starts a run.
"""

import argparse
import json
import re
import subprocess
import sys


class ReceiptError(ValueError):
    pass


def normalise(args, run, jobs, workflow):
    if (run.get("id") != args.run_id
            or run.get("workflow_id") != args.workflow_id
            or run.get("path") != args.workflow_path
            or workflow.get("type") != "file"
            or workflow.get("sha") != args.workflow_blob
            or run.get("repository", {}).get("full_name", "").lower() != args.repo.lower()
            or run.get("head_repository", {}).get("full_name", "").lower() != args.repo.lower()
            or run.get("head_sha") != args.sha
            or run.get("event") != "push"
            or not run.get("head_branch", "").startswith("molly-ci/")):
        raise ReceiptError("Run does not match the configured repository, workflow and pushed commit")
    attempt = run.get("run_attempt")
    if type(attempt) is not int or attempt <= 0 or run.get("status") != "completed":
        raise ReceiptError("Run attempt is not completed")
    matches = [job for page in jobs for job in page.get("jobs", []) if job.get("name") == args.check]
    if len(matches) != 1:
        raise ReceiptError("Expected exactly one job with the configured name")
    job = matches[0]
    if (job.get("run_id") != args.run_id or job.get("head_sha") != args.sha
            or job.get("run_attempt") != attempt or job.get("status") != "completed"):
        raise ReceiptError("Job does not match the completed run attempt and pushed commit")
    conclusion = job.get("conclusion")
    if conclusion not in ("success", "failure", "timed_out", "cancelled", "action_required", "startup_failure"):
        raise ReceiptError("Job has no authoritative pass/fail conclusion")
    return {"event": {
        "event": "ci", "ticket": args.ticket, "attempt": args.attempt,
        "repo": args.repo, "sha": args.sha, "check": args.check, "success": conclusion == "success",
    }}


def gh_api(path, paginate=False):
    opts = ["--paginate", "--slurp"] if paginate else []
    return json.loads(subprocess.check_output(
        ["gh", "api", "--hostname", "github.com", *opts, path], timeout=30,
    ))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("repo", "ticket", "sha", "check", "workflow-path", "workflow-blob"):
        parser.add_argument("--" + name, required=True)
    for name in ("attempt", "workflow-id", "run-id"):
        parser.add_argument("--" + name, type=int, required=True)
    args = parser.parse_args()
    if (not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9_.-]+", args.repo)
            or args.repo.rsplit("/", 1)[1] in (".", "..")
            or not re.fullmatch(r"[0-9a-f]{40}", args.sha)
            or not re.fullmatch(r"[0-9a-f]{40}", args.workflow_blob)
            or not re.fullmatch(r"\.github/workflows/[a-zA-Z0-9_-]+\.ya?ml", args.workflow_path)
            or min(args.attempt, args.workflow_id, args.run_id) < 1
            or not args.ticket.strip() or not args.check.strip()):
        parser.error("Invalid binding: expected owner/repo, ticket, full lowercase SHA, exact job name and positive IDs")
    base = f"repos/{args.repo}/actions/runs/{args.run_id}"
    try:
        run = gh_api(base)
        attempt = run.get("run_attempt")
        if type(attempt) is not int or attempt < 1 or run.get("status") != "completed":
            raise ReceiptError("Run attempt is not completed")
        pages = gh_api(f"{base}/attempts/{attempt}/jobs?per_page=100", paginate=True)
        # Refuse a receipt when a rerun started while jobs were being fetched.
        current = gh_api(base)
        if current.get("run_attempt") != attempt or current.get("status") != "completed":
            raise ReceiptError("Run attempt changed while reading jobs")
        workflow = gh_api(f"repos/{args.repo}/contents/{args.workflow_path}?ref={args.sha}")
        print(json.dumps(normalise(args, current, pages, workflow), separators=(",", ":")))
        return 0
    except (ReceiptError, subprocess.SubprocessError, OSError, ValueError, TypeError, AttributeError) as error:
        print(f"No Molly receipt: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
