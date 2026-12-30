# Run the local handoff

Use a private directory and SQLite file dedicated to this coordinator. The command does not run agents or contact GitHub. A trusted local adapter drives it and uses a different identity for each worker slot.

    umask 077
    mkdir -p "$HOME/.molly/private-pipeline"
    export PIPELINE_DB="$HOME/.molly/private-pipeline/pipeline.sqlite"
    printf '%s\n' '{"event":{"event":"enqueue","spec":{"ticket":"A","repo":"owner/project","writes":["src/feature.rs"],"dependencies":[],"required_checks":["tests","lint"]}}}' | molly-core pipeline "$PIPELINE_DB"
    printf '%s\n' '{"event":{"event":"enqueue","spec":{"ticket":"B","repo":"owner/project","writes":["src/elsewhere.rs"],"dependencies":[],"required_checks":["tests","lint"]}}}' | molly-core pipeline "$PIPELINE_DB"
    printf '%s\n' '{"event":{"event":"claim","worker":"builder-1"}}' | molly-core pipeline "$PIPELINE_DB"

The worker receives the ticket and attempt number. The adapter executes it in its own isolated worktree. On a local commit, report the exact local SHA before delegating push:

    sha=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
    printf '{"event":{"event":"built","ticket":"A","worker":"builder-1","attempt":1,"repo":"owner/project","sha":"%s"},"next_worker":"builder-1"}\n' "$sha" | molly-core pipeline "$PIPELINE_DB"

Start the returned work immediately. The same operation persists A as waiting to push and returns B as a new build claim. A separate authorized adapter confirms the designated remote ref contains the exact claimed commit before reporting:

    printf '{"event":{"event":"pushed","ticket":"A","attempt":1,"repo":"owner/project","sha":"%s"}}\n' "$sha" | molly-core pipeline "$PIPELINE_DB"
    printf '{"event":{"event":"ci","ticket":"A","attempt":1,"repo":"owner/project","sha":"%s","check":"tests","success":true}}\n' "$sha" | molly-core pipeline "$PIPELINE_DB"
    printf '{"event":{"event":"ci","ticket":"A","attempt":1,"repo":"owner/project","sha":"%s","check":"lint","success":true}}\n' "$sha" | molly-core pipeline "$PIPELINE_DB"

Feed CI only from a trusted GitHub transport verifying repository, pushed ref/head SHA, trusted check producer/workflow, freshness and terminal completion. The coordinator checks exact attempt, repository, commit and required check name but does not authenticate GitHub. False means an authoritative terminal failure, not pending, neutral or unknown. A trusted adapter can send one atomic `ci_batch` for the complete required check map instead of sending each check separately. Both require the exact current attempt, repository and commit. A failed batch records the first failed check in check-name order. Explicit and triaged retry keep the failed ticket’s reservations.

Use next_worker to claim immediately within an accepted transition. If a worker lost its claim response, the same identity can request its persisted lease again; changed:false distinguishes recovery from a new claim. Do not start two active processes with the same worker identity. Automatic abandoned-worker takeover, remote reconciliation, and production adapter wiring are separate work.

## Tar Pit review

- A: Only accepted inputs and order persist. Stage, attempt counts, eligibility and reservations are derived.
- B: Core imports no I/O, clock, random or shell; step consumes an owned state and returns data.
- C: Shell branches only for I/O, pre-acceptance limits, invalid replay and persistence of returned changes. Its SQLite transaction stops two executables from claiming the same ticket; no daemon.
- D: Local build, pushed commit and CI are explicit data dependencies.
- E: One reachable local command, one existing SQLite dependency, no provider abstraction.
- F: Pure stage transitions use focused helpers and real CLI tests. The worker does not duplicate their decisions.
- G: No performance layer. Replay grows with accepted history; measure a real batch first. This is a bounded local pilot, not a proven high-volume scheduler.

## Connect a local builder

The Python standard-library bridge lives at scripts/molly-pipeline-build.py. It uses the existing coordinator and runner binaries, which can be separate builds during rollout. The workflow owns model choice. No checkout, patch, or CI reaches a remote.

    python3 scripts/molly-pipeline-build.py pin --ticket A --repo owner/project \
        --task "$PRIVATE_TASK_JSON" --workflow "$PRIVATE_WORKFLOW" \
        --loop "$PRIVATE_LOOP_ENVELOPE" > "$PRIVATE_MANIFEST"
    python3 scripts/molly-pipeline-build.py drive --manifest "$PRIVATE_MANIFEST" \
        --database "$PIPELINE_DB" --attempt-dir "$PRIVATE_ATTEMPTS" \
        --coordinator "$COORDINATOR_BIN" --runner "$RUNNER_BIN" \
        --worker builder-1 --ollama http://127.0.0.1:11434 --max-jobs 1

Pin is read-only except for the caller's redirected output. For more jobs, merge the per-ticket manifest maps offline, enqueue all corresponding tickets, and raise max-jobs up to 256. Drive never claims another ticket beyond that limit. Use an already-prepared isolated repo with the exact task revision and tracked protected verification; input task and workflow are trusted local files. State/evidence stay in each attempt directory and the local candidate commit is referenced by pipeline-candidate in its isolated commit-repo. Failed runs publish a typed build_failed fact with no SHA and never enter CI. The next independent lease can be built in the same process. Approval and pushing are external. After process loss, retrying the same lease can resume its runner; a collision with a partially made commit repository needs explicit operator recovery before redispatch.

Adapter regression (needs the built debug binary and compiler/toolchain for the protected fixture, not a live model):

    MOLLY_PIPELINE_TEST_BINARY="$PWD/target/debug/molly-core" python3 scripts/test-molly-pipeline-build.py

The default worker policy is private: pin the operator-approved, task-bound
native loop envelope, and keep its exact bytes private in an owner-only file
with one filesystem link. The adapter requires a
successful native loop preflight before opening a model run. It does not make
or finish the operator's receipts. Deliberately ordinary, non-private batches
must choose `--packet-policy ordinary`; that mode refuses an envelope rather
than ignoring it. Private rework must get a newly approved packet with its own
task and sealed loop; watched automatic triage only applies to ordinary lanes.

## Run multiple worker slots

Use the same reviewed binary for the coordinator and runner, and add
`--workers 2 --watch --max-jobs 32` to `drive`. Only an explicitly ordinary
lane may also use `--triage-dir /path/to/private-receipts`. Each worker identity has one active process and one SQLite claim.
Eligible scopes prepare and verify independently. Workers do not wait for
another ticket's push or CI. `--watch` leaves idle slots available until the
attempt budget for this command is used or the operator stops it; without it
idle slots exit. Each dispatch attempt counts towards `--max-jobs`.

Builders force the Ollama-only provider allowlist. Their model slot is separate
from the coordinator database, and held only while a generation or warm-up
request is in flight. Use the same `--model-slot /path/to/ollama-slot.sqlite`
for different local pools that share the inference service. One request holds
the slot at a time by default. Add `--model-slots N`, from 2 to 8, to let N
requests run at once: the runner then locks any free file among
`<model-slot>.slot-0` to `<model-slot>.slot-(N-1)`, and every pool that shares
the service must pass the same value. `drive` refuses a value above 1 when
`pipeline-capabilities` does not report `local_model_slots`. Other tools that
do not participate in this slot are not serialized by Molly. The slots share
no credentials and do not constrain third-party client or server processes.

## Retry after triage

A trusted triage producer writes a receipt to the watched private directory
only after classifying an exact terminal failure and preparing corrected
guidance. Store each JSON file under the lowercase SHA-256 of its exact bytes
plus `.json`, using an atomic rename. Up to 256 receipts fit in one inbox.
Example for one local run failure:

    {
      "schema":"molly.pipeline-triage.v1",
      "ticket":"A",
      "attempt":1,
      "repo":"owner/project",
      "classification":"retryable",
      "failure":{"reason":"run_failed"},
      "remedy":"Describe what the next attempt should correct without changing scope or its protected verification."
    }

For remote CI, bind the receipt to the exact checked commit and rejected
required check: `"failure":{"sha":"<40-hex commit>","check":"tests"}`.
The authenticated CI receiver must classify and summarize that failure; the
builder does not fetch or trust raw remote text. A receipt by itself is not
authority to change the protected test or publish.

A running builder picks up the receipt without waiting for another approval,
records it against the exact failed attempt, and then gives the next local
worker the retry. The new model attempt receives the bounded remedy and its
digest, but retains the original pinned source revision, write scope,
workflow, and protected verification. Replays, stale reports and repeated
digest values cannot grant another retry; automatically triaged work has
three total attempts per ticket. Unsafe scope/evidence, invalid packets,
and absent or invalid triage do not retry automatically. Workers do not
take over an abandoned slot under another worker identity.

## Retry after a review send-back

A reviewer who holds a candidate before push can send the candidate back with
notes. Write the notes file to the same private receipt directory, named by the
lowercase SHA-256 of its exact bytes plus `.json`:

    {
      "schema":"molly.pipeline-review-send-back.v1",
      "ticket":"A",
      "repo":"owner/project",
      "attempt":1,
      "sha":"<40-hex held commit>",
      "verifier_sha256":"<64-hex>",
      "diff_sha256":"<64-hex>",
      "review_sha256":"<64-hex>",
      "notes":"Describe what the next attempt must correct."
    }

`corrective_requirement` may replace `notes`. The file holds at most 8 KiB and
the text at most 4000 characters. Then record the send-back with
`molly-core pipeline-review-send-back <private-root>`, using that file's digest
as `notes_sha256` (see [Sending a held candidate back](../rust/pipeline-github-actions.md#sending-a-held-candidate-back)).
The builder never submits a notes file as triage.

The next claim of the ticket carries the digest in `retry_evidence`.
`scripts/molly-pipeline-build.py` writes `retry-task.json` in the new attempt
directory: the original `description` followed by the reviewer notes, with the
original `protected`, `required_tests`, `verification`, `authorized_files`, and
`revision`. The builder does not write to the held attempt directory, the
original `task.json`, or either receipt. Send-back retries run on ordinary
lanes with `--triage-dir`; a private lane still refuses rework until a new
sealed task and loop packet exists.

For the opt-in merge receipt and verification/follow-up window, see [Post-merge maintenance](MAINTENANCE.md).
