# Molly pipeline handoff to GitHub Actions

Use a trusted local Molly checkout, the native coordinator binary, its private
SQLite database, and a GitHub CLI login with read access. Do not place the
database, task packet, private loop configuration or evidence on GitHub.

1. Enqueue the implementation lane with both required checks (exact names
   `Molly PHP unit` and `Molly Rust core`). Only authorize the docs-only lane for
   Markdown scope; it requires `Molly docs only`.
2. Let a local worker build and verify the private packet. Its accepted build
   binds the ticket attempt to the exact Git commit and releases the worker.
3. After the authorized push, record the pushed revision without waiting for
   Actions. The expected branch is `molly-ci/<lane>/<ticket>-attempt-<n>`. The
   command checks the remote ref; it does not push.
4. Once Actions returns, read the result. Use the numeric workflow ID for
   `.github/workflows/molly-pipeline.yml` from the approved repository and the
   blob object ID of that file from your trusted local integration commit.
   Never calculate the approved blob from a candidate branch.

```bash
CI=(--coordinator "$MOLLY_CORE" --database "$PRIVATE_PIPELINE_DB"
    --repo "$APPROVED_REPO" --ticket "$TICKET" --attempt "$ATTEMPT"
    --sha "$ACCEPTED_COMMIT" --lane implementation)

python3 scripts/molly-pipeline-ci.py record-push "${CI[@]}"
python3 scripts/molly-pipeline-ci.py verify "${CI[@]}" \
  --workflow-id "$APPROVED_WORKFLOW_ID" --workflow-blob "$APPROVED_WORKFLOW_BLOB"
```

A missing, ambiguous, partial or superseded run creates no CI transition.
Verification submits one exact required-job batch to the native coordinator.
An output with `changed: false` means the reducer did not advance (for example,
it already handled the event, or the ticket attempt no longer matches). CI
does not dispatch work or retry it; a separate approved retry must retain its
own new attempt and evidence. The scoped PHP unit and core Rust checks do not
certify the full app or replace deployment verification.
