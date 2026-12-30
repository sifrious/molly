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

## Holding an exact candidate before push

On macOS and Linux, `molly-core pipeline-review-hold <private-root>` records a
semantic rejection of the current unpushed candidate. The directory must be
owned by the effective OS user (mode 0700), with the existing
`pipeline.sqlite` and an owner-only, regular, single-link
`review-hold.json` (mode 0600). The receipt's schema is
`molly.pipeline-review-hold.v1` and it includes `ticket`, `repo`, `attempt`,
`sha`, `verifier_sha256`, `diff_sha256`, and `review_sha256` only besides
`schema`. Those evidence digests are assertions from the local owner
workspace, not independent verification of artifact bytes or proof of a human
identity. Choose a trusted private workspace path: canonicalization can resolve
intermediate aliases (such as macOS `/tmp`), while the final root directory
and fixed database, receipt, and sidecar names are checked and cannot themselves
be symlinks.

The hold appends an event without changing the previous build evidence. The
held candidate retains its write reservation; the coordinator will not accept
a push, CI completion, or retry for it. The ordinary pipeline stdin does not
admit this operation, and there is no override operation in this version. Do
not publish the database or receipt. This control does not prevent a privileged
operation outside the coordinator, such as a direct Git push or an owner
editing the SQLite database.

## Sending a held candidate back

`molly-core pipeline-review-send-back <private-root>` gives a held candidate
one fresh attempt with reviewer notes. The command reads
`review-send-back.json` from the same private directory, under the same
ownership, mode, single-link, and symlink checks as `review-hold.json`. The
receipt's schema is `molly.pipeline-review-send-back.v1`. Besides `schema`, the
receipt holds the seven fields of the hold receipt and `notes_sha256`, the
lowercase SHA-256 of the reviewer notes file.

The coordinator accepts the receipt only when `ticket`, `repo`, `attempt`,
`sha`, and the three evidence digests equal the current held candidate, the
attempt is below the limit of three, and the ticket has not used that notes
digest before. The ticket then moves to `rework_ready` with `retry_evidence`
set to `notes_sha256`, and keeps its write reservation. Any other receipt
prints `changed: false` and appends nothing. A third held attempt cannot be
sent back.

The send-back appends one event. The earlier `review_hold` event, the
`review-hold.json` receipt, and the held attempt directory stay as recorded.
The ordinary pipeline stdin does not admit this operation.
`molly-core pipeline-capabilities` reports `"review_send_back":true`.
