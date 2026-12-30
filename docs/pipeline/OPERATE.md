# Run the local handoff

Use a private directory and SQLite file dedicated to this coordinator. The command does not run agents or contact GitHub. A trusted local adapter drives it and uses a different identity for each worker slot.

    export PIPELINE_DB="$PWD/private-pipeline.sqlite"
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

Feed CI only from a trusted GitHub transport verifying repository, pushed ref/head SHA, trusted check producer/workflow, freshness and terminal completion. The coordinator checks exact attempt, repository, commit and required check name but does not authenticate GitHub. False means an authoritative terminal failure, not pending, neutral or unknown. Explicit retry advances only that failed ticket and keeps its reservations.

Use next_worker to claim immediately within an accepted transition. If a worker lost its claim response, the same identity can request its persisted lease again; changed:false distinguishes recovery from a new claim. Do not start two active processes with the same worker identity. Automatic abandoned-worker takeover, remote reconciliation, and production adapter wiring are separate work.

## Tar Pit review

- A: Only accepted inputs and order persist. Stage, attempt counts, eligibility and reservations are derived.
- B: Core imports no I/O, clock, random or shell; step consumes an owned state and returns data.
- C: Shell branches only for I/O, pre-acceptance limits, invalid replay and persistence of returned changes. Its SQLite transaction stops two executables from claiming the same ticket; no daemon.
- D: Local build, pushed commit and CI are explicit data dependencies.
- E: One reachable local command, one existing SQLite dependency, no provider abstraction.
- F: Core is under 400 lines; stage rules use focused helpers and real CLI tests.
- G: No performance layer. Replay grows with accepted history; measure a real batch first. This is a bounded local pilot, not a proven high-volume scheduler.

## Connect a local builder

The Python standard-library bridge lives at scripts/molly-pipeline-build.py. It uses the existing coordinator and runner binaries, which can be separate builds during rollout. The workflow owns model choice. No checkout, patch, or CI reaches a remote.

    python3 scripts/molly-pipeline-build.py pin --ticket A --repo owner/project \
        --task "$PRIVATE_TASK_JSON" --workflow "$PRIVATE_WORKFLOW" > "$PRIVATE_MANIFEST"
    python3 scripts/molly-pipeline-build.py drive --manifest "$PRIVATE_MANIFEST" \
        --database "$PIPELINE_DB" --attempt-dir "$PRIVATE_ATTEMPTS" \
        --coordinator "$COORDINATOR_BIN" --runner "$RUNNER_BIN" \
        --worker builder-1 --ollama http://127.0.0.1:11434 --max-jobs 1

Pin is read-only except for the caller's redirected output. For more jobs, merge the per-ticket manifest maps offline, enqueue all corresponding tickets, and raise max-jobs up to 32. Drive never claims another ticket beyond that limit. Use an already-prepared isolated repo with the exact task revision and tracked protected verification; input task and workflow are trusted local files. State/evidence stay in each attempt directory and the local candidate commit is referenced by pipeline-candidate in its isolated commit-repo. Failed runs publish a typed build_failed fact with no SHA and never enter CI. The next independent lease can be built in the same process. Approval and pushing are external. After process loss, retrying the same lease can resume its runner; a collision with a partially made commit repository needs explicit operator recovery before redispatch.

Adapter regression (needs the built debug binary and compiler/toolchain for the protected fixture, not a live model):

    MOLLY_PIPELINE_TEST_BINARY="$PWD/target/debug/molly-core" python3 scripts/test-molly-pipeline-build.py
