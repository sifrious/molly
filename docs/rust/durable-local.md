# Local durable execution (MME-9526)

`molly-core run` keeps each run's state in a directory, so a run killed with `kill -9` can be restarted with the same `--run-id` and carry on. This is local and standalone. It needs no server, database or hosted connector, and does not wait on MME-9416.

```
molly-core run --task <task.json> --workflow <workflow.yaml> --evidence <dir> \
  --run-id <id> [--state .molly/runs] [--lease-ttl-ms 10000]
```

- The first call with a run id starts the run.
- A call with the same id resumes it if a holder was killed. A call after the run concluded replays it: it prints the stored summary and changes nothing.
- Exit codes: 0 for PASS, 1 for FAIL, 3 for NOT_RUN or REVIEW_REQUIRED, and 4 when another live process holds the run (`already_leased`), this process lost its lease (`lease_expired`, `foreign_lease`), or `lease.json` cannot be trusted (`lease_io_error`).
- Without `--run-id`, the run id is derived from the task id and is always a new directory. A task id with a path separator, a NUL or a leading dot is refused; any other is lowercased and reduced to `a-z`, `0-9` and `-`. A run id (given or derived) is 1 to 100 characters of `a-z`, `0-9` and `-`. The state and evidence directories are made directly under `--state` and `--evidence`, a symlink is refused, and an existing directory is used only for an explicit `--run-id` that names a run: it must be truly empty, or already contain `run.json` and only a run's own files. Leftover `write_atomic` temp files (regular files named `.{name}.{pid}.tmp`) do not block resume, but a directory that holds only stale leftovers is not adopted as a fresh start. Whether a temp is a mid-claim or leftover is decided in one pass: a matching temp that vanishes (renamed to `run.json`) is treated as in-flight, and `run.json` is re-checked before the directory is refused, so a start-race loser gets `already_leased` (exit 4) rather than "holds no run" (exit 1). A `.*.tmp` directory is not a leftover and is refused. A mix such as `{task.json, work/}` without `run.json` is refused. `lease.json` and `run.json` are inspected before `receipts/` or `work/` are created: a corrupt `lease.json` is `lease_io_error` (exit 4) and the directory is left as it was; an unreadable `run.json` is refused rather than treated as missing, so a truncated concluded run is not rebuilt as a new epoch. A new start writes `run.json` before `receipts/` and `work/`, so a second starter in a start race still gets exit 4 (`already_leased`). Evidence may already exist only when the run already has state to resume. Replaying with a different `--evidence` root prints the real bundle path when that root still has it, and an empty path when it does not, rather than a path that is not there. Relative `--state` and `--evidence`, including the default `--state .molly/runs`, are resolved against the caller's current directory before use, so they are not reinterpreted inside the trusted worktree.

## State directory: `<state>/<run-id>/`

| File | What it is | How it is written |
|---|---|---|
| `run.json` | Read model: run, attempt, status, `version`, lease (no token), base, result. Paths in it are relative (`trusted` to the run directory, `result.evidence` to the evidence root), so it holds no absolute local path | Atomic (temp file, fsync, rename); `version` rises on every save |
| `lease.json` | The lease, including its secret token, holder, epoch, TTL and renewal time | Atomic, mode 0600, changed only under `lease.lock`. The lock is held for the few milliseconds it takes to read or write `lease.json`. The lock file records the holder's process id for an operator looking at a leftover lock. Staleness is decided by age, not by signalling that pid (this crate forbids unsafe, and the critical section is only a few milliseconds): a lock older than four seconds is a killed holder, not a live one (one second made a paused holder 10× easier to steal than the old ten-second window, which stalled a waiter for about 11s). A waiter gives up after 15 seconds if a live holder keeps the lock. A missing `lease.json` is no lease. A file that is unreadable, not JSON, or missing its fields is `lease_io_error`, never "no lease", so a second process cannot take over a run whose holder may be alive and repeat its model request |
| `checkpoints.jsonl` | One line per step, with `seq`, `epoch`, `at_ms`, `event`, `data` | Append-only, fsynced per line. A last line with no newline is a torn write from a crash: it is discarded on reopen and the discard is recorded. A bad line anywhere else is corruption and stops the run with `checkpoints_corrupt` and the line number, leaving the file as it is, because dropping it would drop every later line, including requests already sent |
| `receipts/model-NNN.json` | A model reply, keyed by `sha256(run id, attempt, prompt sha256)` | Atomic, written only while holding the lease |
| `receipts/interrupted-NNN-eE.json` | A request that epoch E sent but never got a reply to | Atomic, written once per lost request |
| `receipts/verify-NNN.json` | The verifier's verdict for a diff, keyed by the diff's sha256 | Atomic, written only while holding the lease |
| `receipts/finalize.json` | The final summary | Atomic, written after the evidence bundle. `evidence` is relative to the evidence root |
| `task.json`, `workflow.yaml` | The frozen inputs. A resume with a different task or workflow fails with `stale_attempt` | Written once |
| `work/trusted-eE`, `work/candidate-eE`, `work/verify-NNN-eE` | The base repo, each epoch's own candidate worktree, and each epoch's verifier output | Per epoch, so a killed holder's partial files and orphaned verifier never mix with the live one |

## Logres contracts reused

The vocabulary and rules come from `sifrious/dep-logres` `docs/execution-state.md`. They are mirrored as a portable contract. Molly does not import Logres and is not a second scheduler.

- **Run, Attempt, Lease.** `run:<id>` has one `attempt:<id>:1`. After a crash, the expired Lease's non-terminal Attempt is reclaimed with a new `lease:<id>:<epoch>`, which is one of Logres's two allowed policies. Model and repair tries inside the loop are *patch attempts*, a separate thing.
- **At most one active Lease authorizes execution.** Acquiring a live lease fails with `already_leased`. A heartbeat renews the lease at a third of its TTL. Every side effect is fenced by a check that the lease is still this process's and still live:
  - each model request,
  - each receipt,
  - each verifier run,
  - finalization.
  A holder that was paused past its TTL or taken over stops with `lease_expired` or `foreign_lease`.
- **Rejection codes** match Logres: `already_leased`, `lease_expired`, `foreign_lease`, `stale_attempt`.
- **Statuses** use Logres's closed vocabulary:
  - The run moves from `pending` to `preparing` to `running`.
  - It concludes as `succeeded` (PASS), `failed` (FAIL or NOT_RUN) or `needs_input` (REVIEW_REQUIRED).
  - A concluded run is immutable. Replaying it converges on the same result.
- **The lease token is a secret.** It never leaves `lease.json`; the read model, checkpoints and evidence carry only the lease id, epoch and holder.
- **Version.** `run.json` carries a `version` like Logres's compare-and-swap version. On one host, the lease lock serializes the writers.

## Idempotency and accounting

- A model request with a receipt is never sent again on resume (`model.receipt_reused`).
- A request that was sent but has no receipt was lost in the crash. It is recorded once as `interrupted` and sent again. Its tokens are unknown, because Ollama may have finished generating after the holder died. `accounting.json` counts it under `interrupted_requests` and `model_requests`.
- A verdict with a receipt for the same diff is reused. Verification is a pure function of the frozen inputs, so rerunning it is safe.
- The evidence bundle is rebuilt from receipts when the run finalizes. Redoing finalization after a crash writes the same files.

## Proof

- `crates/molly-core/tests/durable_e2e.rs` runs the real binary against a scripted fake Ollama, sends SIGKILL at a chosen point, and restarts:
  - killed during a model request (lease refused while alive, reclaimed at epoch 2, lost request counted and resent once, replay changes nothing);
  - killed after the model receipt (reply reused, not requested again, tokens counted once);
  - a changed task cannot resume (`stale_attempt`);
  - a corrupt middle checkpoint fails loudly and nothing is dropped or resent;
  - a corrupt lease blocks the run instead of repeating the request;
  - run state, receipts and checkpoints hold no absolute path.
- `crates/molly-core/tests/run_id_containment.rs` runs the real binary with task ids and run ids that try to leave the roots (`../../x`, `../x`, `a/b`, a trailing `/`, `../victim/` into an existing directory, a directory that is not a run, a symlink) and checks that each exits non-zero and writes nothing outside the roots.
- `crates/molly-run/src/durable.rs` unit tests cover:
  - lease contention, expiry and takeover fencing;
  - heartbeat renewal (held for twice its TTL, checked throughout) and release;
  - corrupt lease files;
  - the token staying out of public views;
  - torn checkpoint tails and corrupt middle lines;
  - atomic receipts.
- `docs/rust/evidence/durable/` holds a real local-model run that was killed with `kill -9` mid-request and restarted.

## Not covered yet

- **More than one machine.** The lease lock is a local file, so leases across hosts need a shared CAS store (Logres's `ExecutionStateStore`).
- **Cancellation and timeout intents** (Logres `CancellationAuthorization`).
- **The dashboard reading this state** (MME-9527).
- **Crash points inside finalization** are covered by idempotent rebuild, but no test kills there.

`journal.jsonl` and `checkpoints.jsonl` are never followed if they are symlinks, and each is capped at 32 MiB. An append is refused when the current size plus the new line would exceed the cap, so a file that is already at the cap stays readable and a capped run can still be verified and replayed. A model reply larger than 4 MiB is not written raw into the journal. `receipts/` and `work/` are also refused if they are symlinks. A cap refusal releases the lease rather than holding it until the TTL runs out.
