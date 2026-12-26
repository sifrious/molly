# Atomic tasks

An atomic task is a `molly-core run` whose workflow has a `verification.red` stage, or whose task has a `workflow` section ([single-dispatch workflows](workflow-dispatch.md)). One run id carries the whole task: intake, the context the model gets, a RED verification of the unpatched base, a locked and approved test contract, one local model request per attempt, the apply of its code, the GREEN verdict of `molly-core verify`, and a receipt. A workflow without `verification.red` runs exactly as before.

## Configuration

Add the stage before the patch stage:

```yaml
stages:
  - { id: inspect, uses: graph.retrieve }
  - { id: reproduce, uses: verification.red }
  - { id: implement, uses: agent.patch, model: "qwen2.5-coder:7b", max_attempts: 2 }
  - { id: verify, uses: verification.independent }
  - { id: repair, uses: agent.repair, when: verification.failed, retry_to: verify, max_attempts: 1 }
  - { id: conclude, uses: evidence.finalize, requires: verification.passed }
```

The stage takes no `model`, `max_attempts`, `when`, `requires` or `retry_to`, and it must come before `agent.patch`. The workflow loader refuses it otherwise.

The task approves its protected files by their SHA-256:

```json
"test_contract": {
  "approved_by": "fixture standalone/cli-option 1.0.0",
  "protected_sha256": {
    "Cargo.lock": "4c377563826bec9ef33f863bdc65261078d9ed483294cd1cf03739bfa987a627",
    "Cargo.toml": "53178ca39197ffbc8199a6e80457b1ed17ddf0804f5a76b9d7bd9881af4d5389",
    "tests/cli.rs": "4691c7bb33bfc47018a7b437a6a4132f6598e121086db70ffd4346f3e0cc887f"
  }
}
```

Every path must be covered by `protected`, and every digest must be 64 lowercase hex characters. A run with RED and no `test_contract` stops before the model with `test_contract_missing`, and the blocker lists each protected file with the digest to approve.

## The lifecycle

The journal entries of one atomic task, in order:

| Entry | What it records |
| --- | --- |
| `started`, `base_frozen` | The task and workflow digests, and the frozen base commit. When the copy left out a `.env` file or a link in `vendor/`, `base_frozen` also lists their paths in `left_out`. |
| `context_selected` | Each file the model gets, by path and SHA-256, what the token budget left out, and `context_sha256`. |
| `intent` and `result` of `red` | `molly-core verify --red` on the unpatched base. The result holds the RED verdict. |
| `test_locked` | The protected files at the base as the run read them, as the verifier read them at RED, and as the task approved them, with `lock_sha256`. Only the first lock of a base counts. |
| `intent` and `result` of `model_request` | One local model request. There is no paid fallback. |
| `intent` and `result` of `apply` | The code of one attempt written into the candidate. The result holds the diff, `diff_sha256` and the protected digests of the candidate. |
| `intent` and `result` of `verify` | The GREEN verdict of `molly-core verify` for that exact diff, and the protected digests of the candidate right after it. |
| `intent` and `result` of `conclude` | The evidence bundle is written between the two. |

RED is meaningful only when a test in a protected file fails on the base. The RED verdict also lists each protected file with a test in it and what became of every case (`red.files`), and each of its command records has `started_at` and `finished_at` in RFC 3339 UTC. A GREEN verdict keeps the shape of earlier verdicts and has neither. `molly-core verify --red` exits 0 for a meaningful RED, 1 when it refuses one, and 3 when nothing ran. The run stops with `NOT_RUN` and one of these reasons otherwise: `red_base_passes`, `red_unconfirmed`, `red_build_failed`, `red_no_protected_test_failed`, `red_unreliable` or `red_not_run`.

Only `molly-core verify` decides `PASS`. The run can take a `PASS` away and never adds one: a concluded diff that changes a protected or unauthorized file, has no verification receipt for that exact diff, was verified against another base, or ends with protected digests other than the lock's ends in `FAIL` with `test_lock_violated` or `unauthorized_file`, and the verdict keeps the verifier's outcome in `verifier_outcome`.

## Recovery

A process that takes over a run reads the journal and continues from the first step without a result:

- RED and the lock are recorded and no model request was sent. RED does not run again. `show` lists `red.reused` and `test_lock.reused`.
- A model request was sent and its reply never arrived. The request is recorded as `interrupted` and counts against `max_attempts`, the patch attempts plus the repair attempts. When the budget is used up, the run ends with `budget_exhausted` and sends nothing more.
- The GREEN verdict is recorded and the run is not concluded. The run concludes with that verdict and asks neither the model nor the verifier.
- The apply is recorded. The recorded diff is reused and the code is not written again. An apply that began without a result is recorded as `interrupted` and the same code goes once onto the fresh candidate of the new process. A verification that began without a result is recorded as `reconciled` and runs again.

An apply, a RED or a verification that is lost twice ends the run with `NOT_RUN` and `effect_lost_repeatedly`. A changed repository freezes a new base, which gets its own RED and lock; nothing recorded for the old base is reused.

## Evidence

The bundle of an atomic task adds:

- `red/verdict.json`, the RED verdict.
- `test-lock.json`, the lock entry.
- `apply/attempt-<n>.json`, each apply without its diff, which is in `verify/attempt-<n>/candidate.diff`.
- `receipt.json`, each stage with the sequence number of the journal entry it rests on, and the count of interrupted and reconciled steps.

## Standalone fixtures and the coverage suite

`crates/molly-run/fixtures/standalone` holds three versioned Rust crates with no dependencies: `cli-option`, `optional-config` and `normalize-sort`. Each compiles on its base, fails its protected tests on behaviour, and has a `task.json`, a `workflow.yaml`, the reference reply in `reply.rs`, and a `fixture.json` with the expected RED and GREEN tests.

`molly_run::standalone_suite` runs each fixture twice, as two clean runs with their own run ids, and records the verification command, the fixture version and base commit, the input digest, the expected and actual results, the exit codes, the model with its tokens and times, and the redacted evidence. It compares the two runs of each fixture, keeps the varying fields visible without comparing them, and counts one success per input. A retry, the same input over another transport, and a negative control never add a success.

```bash
cargo test --offline -p molly-core --test standalone_coverage
```

The test uses a scripted model on a loopback address and writes its report to `target/tmp/standalone-coverage/report.json`. To run the fixtures against a real local model as well, set both variables:

```bash
MOLLY_LIVE_OLLAMA_URL=http://127.0.0.1:11434 MOLLY_LIVE_MODEL=qwen2.5-coder:7b \
  cargo test --offline -p molly-core --test standalone_coverage
```

The report lists the live transport as `skipped`, with the reason, when either variable is missing or the URL is not on a loopback address.

The recovery points are tested in `crates/molly-core/tests/atomic_recovery.rs`, the refusals in `crates/molly-core/tests/atomic_controls.rs`, and the decisions from the journal alone in `crates/molly-run/tests/atomic.rs`.

## MOLLY-FLOW workflow files

`molly-core run` also accepts the MOLLY-FLOW files in `crates/molly-run/workflows/`. The flow loader checks each file first, with its unknown-key and policy rules. The file then runs as the Milestone 1 workflow it projects to, and that workflow passes the same Milestone 1 checks as a hand-written file. The projection in `crates/molly-run/src/flow/project.rs`:

- drops the flow-only keys `policy_version`, `budgets`, `tools`, `depends_on`, `parallel_group`, `timeout_s`, `max_tokens` and `escalation`
- drops `agent.plan`, and drops `agent.research` and `agent.review` only when the flow changes no code. A code-changing flow with a reviewer is refused.
- runs `tests.materialize` as `verification.red`. The RED gate runs the task's own commands. It does not write tests from the criteria.
- runs `hybrid`, `structural` and `three_graph` retrieval as `three_graph`, the runner's retrieval over every graph of the knowledge store that `molly-core run` resolves. A flow that asks for graphs is refused without a store and ends `NOT_RUN` without a model request when a graph is missing, stale or invalid. It never falls back to lexical retrieval. A Milestone 1 file that asks for `three_graph` behaves the same way.
- keeps each approval stage. A workflow with one runs only with a task whose `workflow` section has `approval_boundary` set to `human`. The runner then stops at `AWAITING_APPROVAL` until `--consent` is given, so `refactor.yaml` cannot reach `implement` without consent.

## Limitations

- Each fixture has one authorized file. A task that changes several files is not covered.
- Flow budgets are not enforced on this path. The Milestone 1 attempt limits still apply.
- A MOLLY-FLOW workflow without `agent.patch` (research, review, independent verification) loads and then stops with `no agent.patch stage`.
- A scripted run proves the pipeline, not a model. A live model's diffs differ between runs and are shown as variance.
- RED reads failing tests from the `test <name> ... FAILED` lines and the `failures:` list of `cargo test`. A command that exits non-zero without naming a failing test in that form gives `red_build_failed`, even when the base builds.
- A run concluded with `effect_lost_repeatedly` needs a new run id to try again.
