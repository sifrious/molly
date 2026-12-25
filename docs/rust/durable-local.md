# Local durable execution (MME-9526)

`molly-core run` keeps each run's state in a directory, so a run killed with `kill -9` can be restarted with the same `--run-id` and carry on. This is local and standalone. It needs no server, database or hosted connector, and does not wait on MME-9416.

```
molly-core run --task <task.json> --workflow <workflow.yaml> --evidence <dir> \
  --run-id <id> [--state .molly/runs] [--lease-ttl-ms 60000]
```

- The first call with a run id starts the run.
- A call with the same id resumes it if a holder was killed. A call after the run concluded replays it: it prints the stored summary and changes nothing.
- A run that was killed and goes on under a newer version may ask the model again from its first attempt, when that version sends another prompt for the same task. The verdict is then made from the new answers only.
- Exit codes: 0 for PASS, 1 for FAIL, 3 for NOT_RUN or REVIEW_REQUIRED, and 4 when another live process holds the run (`already_leased`), this process lost its lease (`lease_expired`, `foreign_lease`), or `lease.json` cannot be trusted (`lease_io_error`).
- Without `--run-id`, the run id is derived from the task id and is always a new directory. A task id with a path separator, a NUL or a leading dot is refused; any other is lowercased and reduced to `a-z`, `0-9` and `-`.
- A run id (given or derived) is 1 to 100 characters of `a-z`, `0-9` and `-`. The state and evidence directories are made directly under `--state` and `--evidence`, and a symlink is refused.
- An existing directory is used only for an explicit `--run-id`, and only when it is empty or holds nothing but a run's own files, with at least one of `journal.jsonl`, `lease.json`, `lease.lock` and `work`. A directory that holds only `task.json` or `workflow.yaml` is refused. Leftover `.*.tmp` files do not block a resume. A second process in a start race gets exit 4 (`already_leased`), not exit 1.
- Evidence may already exist only when there is a run to resume. Replaying with a different `--evidence` root prints the real bundle path when that root has the bundle, and an empty path when it does not.
- Relative `--state` and `--evidence`, including the default `--state .molly/runs`, are resolved against the caller's current directory before use.
- A run directory that an earlier version wrote can be read and replayed, but not resumed. See [the run journal](command-journal.md#run-directories-from-earlier-versions).
- A resume first looks at the copy that the run froze, `work/trusted-eE`. When its `.git` is not a directory, Git could work in another repository, so the run is refused before Git starts. An earlier version made such a copy when the task named a linked worktree. Start a new run with [a commit of that repository, or a copy without `.git`](../operating/molly-first.md#2-say-what-the-run-works-on).

## State directory: `<state>/<run-id>/`

| File | What it is | How it is written |
|---|---|---|
| `journal.jsonl` | What the run did. It is the only record: status, result and receipts are worked out from it. See [the run journal](command-journal.md). It holds no absolute local path | Append-only, hash-chained and synced per line, written only while holding the lease |
| `lease.json` | The lease, including its secret token, holder, epoch, TTL and renewal time | Atomic, mode 0600, changed only under `lease.lock`. A missing file is no lease. A file that is unreadable, not JSON, or missing its fields is `lease_io_error`, never "no lease", so a second process cannot take over a run whose holder may be alive and repeat its model request |
| `task.json`, `workflow.yaml` | The frozen inputs. A resume with a different task or workflow fails with `stale_attempt` | Written once |
| `work/trusted-eE`, `work/candidate-eE`, `work/verify-NNN-eE` | The base repository, each epoch's own candidate worktree, and each epoch's verifier output. Nothing here is a fact about the run | Per epoch, so a killed holder's partial files and orphaned verifier never mix with the live one |

## Logres contracts reused

The vocabulary and rules come from `sifrious/dep-logres` `docs/execution-state.md`. They are mirrored as a portable contract. Molly does not import Logres and is not a second scheduler.

- **Run, Attempt, Lease.** `run:<id>` has one `attempt:<id>:1`. After a crash, the expired Lease's non-terminal Attempt is reclaimed with a new `lease:<id>:<epoch>`, which is one of Logres's two allowed policies. Model and repair tries inside the loop are *patch attempts*, a separate thing.
- **At most one active Lease authorizes execution.** Acquiring a live lease fails with `already_leased`. A heartbeat renews the lease at a third of its TTL. A check that the lease is still this process's and still live comes before:
  - each action of the run: a model request, a verifier run, the conclusion,
  - each journal entry, under the lease lock.

  A holder that was paused past its TTL or taken over stops with `lease_expired` or `foreign_lease`.
- **Rejection codes** match Logres: `already_leased`, `lease_expired`, `foreign_lease`, `stale_attempt`.
- **Statuses** use Logres's closed vocabulary:
  - The run is `preparing` until its base is frozen, then `running`.
  - It concludes as `succeeded` (PASS), `failed` (FAIL or NOT_RUN) or `needs_input` (REVIEW_REQUIRED).
  - A concluded run is immutable. Replaying it converges on the same result.
- **The lease token is a secret.** It never leaves `lease.json`; the journal and the evidence carry only the epoch and the holder.
- **Version.** Logres keeps a compare-and-swap version. On one host, the lease lock serializes the writers, and the number of the last journal entry says how far the run got.

## Idempotency and accounting

- A model request is not sent again on resume when the last reply to its attempt answers it (`model.receipt_reused`). A process can have another prompt for the same attempt, for example because it had to freeze the base again and found other files. It sends its own request then, and that reply is the one that counts. The journal says which program each process was ([`program_sha256`](command-journal.md#entries)).
- A request that was sent but has no result was lost in the crash. The next process records it once as `interrupted`, before it asks for anything or ends the run, and asks again only if the run still needs the answer. It does not need it when the model cannot be loaded, or when the first patch passes on a base that was frozen again. Its tokens are unknown, because Ollama may have finished generating after the holder died. `accounting.json` counts it under `interrupted_requests` and `model_requests`.
- Every model request is counted once, in `accounting.json` and `model-requests.jsonl` (accounting schema 2, MME-9587). A second `result` for the same command from the same process, a receipt that a later process journaled again without an `intent` of its own, and a second `interrupted` entry for the same lost request are repeats. A request that was lost and sent again is two requests.
- Each request keeps its counters apart. `logical_input_tokens` counts the whole prompt before it is sent, with `tokenizer` `utf8_bytes_div_4_ceil_v1`: one token for every four bytes, rounded up, the rule that the context pack budgets with. Molly has no offline copy of a local model's tokenizer, so `logical_input_tokens_kind` is `estimate`. `prompt_tokens_evaluated` is Ollama's `prompt_eval_count`, `prompt_tokens_cached` is its `prompt_eval_cached_count`, and `completion_tokens` is its `eval_count`. The same prompt has the same `prompt_bytes`, `prompt_chars`, `prompt_sha256` and logical tokens whether Ollama's cache is cold, warm or partly warm. The three input counters overlap, so no total adds one to another.
- Whether `prompt_eval_count` includes a prefix that Ollama reused from its cache depends on the Ollama version. Older versions left it out. Ollama 0.40.21 and 0.40.22 count the whole prompt: on 13 December 2026 the same prompt counted 2462 cold, and 2462 with 2457 cached when warm. Each request and warm-up records how to read it:
  - `provider_version` is the version of the local Ollama, or `null`. `molly-core` reads it once per process from `ollama --version`. That command asks the Ollama in `OLLAMA_HOST` (`127.0.0.1:11434` by default) for its version, so Molly runs it only when that is the loopback URL of the run; otherwise the version is `null`. Molly sends no request of its own. `MOLLY_OLLAMA_VERSION` sets the version instead, or `none` for unknown, so tests do not depend on the Ollama of the machine.
  - `prompt_eval_count_semantics` is `whole_prompt` for a version that was measured to count the whole prompt, which so far is 0.40.21 and 0.40.22. Without such a version, a cached count above `prompt_eval_count` proves the older reading, `uncached_only`; anything else is `unknown`. `claude-code` and `anthropic-api` are `uncached_only`, because their `input_tokens` leave out cache reads and writes; their counts are read from `attempt_usage`, and the tokens they wrote to their cache count as evaluated. A request journaled without a provider came from the local Ollama client and is read as Ollama.
  - `prompt_input_tokens` is the whole prompt as the provider counted it, and `prompt_tokens_uncached` the prompt tokens it evaluated rather than reused. Each is `null` when the reading or a count it needs is unknown. When Ollama reports 0 cached tokens, both readings agree, and both equal `prompt_eval_count`. Neither is in a total, and `prompt_tokens`, `prompt_tokens_evaluated` and `prompt_tokens_cached` keep the values the provider reported.
  - The Ollama 0.40.22 binary declares `prompt_eval_cached_count` with Go's `omitempty`, so an answer leaves it out when it is 0. A cold request then records `prompt_tokens_cached` `null`, and its `prompt_tokens_uncached` is `null` as well; its `prompt_input_tokens` is still known.
- A counter that nobody reported is `null`, never 0. A lost request keeps the measurements of its prompt from its `intent`, and its provider counters are `null`. Each total says how many requests reported it and whether it is `complete`, `partial` or `unknown`, and the conclusion's `accounting.completeness` says the same about `prompt_tokens` and `completion_tokens`. A request to Ollama on a loopback address has `billed_cost_usd` 0.0 with `billed_cost_status` `local_zero`. `provider` is the provider the request went to. A routed request journals an `intent` that names `ollama`, so its record takes the provider from `attempt_usage` of its reply, or from its route when the reply names none. `claude-code` is paid by subscription and reports no cost for one request: `billed_cost_usd` `null`, `billed_cost_status` `subscription`. `anthropic-api` is metered: its `cost_usd` when the reply recorded one, with `reported`, else `null` and `unknown`. A routed request whose provider is not known has `null` and `unknown`.
- A request journaled before schema 2 has `null` prompt measurements and cost, with the kind and status `unknown`. Its `prompt_tokens` is still Ollama's `prompt_eval_count`. Warm-ups are listed apart in `accounting.json` and are not in the totals.
- A verdict is reused only for the reply and the base that it is about. It has to come after the last reply to its attempt and after the last `base_frozen` entry in the journal. Otherwise the code is verified again, which is safe.
- A reply with code that nobody verified counts as `no_progress` with `FAIL` when the repair returned the patch that had just failed. When the run ended before it looked at the code, or asked for the attempt again, the reply counts as `patch_proposed` with `NOT_RUN`.
- The evidence bundle is written from the journal when the run finalizes, and the conclusion is journaled after it. Redoing finalization after a crash writes the same files.
- A killed process can leave its scratch directories in the temp directory: `molly-revision-<pid>-<nanos>` for a commit, and `molly-verify-…` and `molly-red-…` for the verifier. Each process that starts a run, makes a commit copy, or runs the verifier removes the directories of the processes that are gone. It keeps a directory of a live process, a link, a file, and any name that does not have this shape. When `/bin/ps` cannot list the processes, it removes nothing.

## Proof

- `crates/molly-core/tests/durable_e2e.rs` runs the real binary against a scripted fake Ollama, sends SIGKILL at a chosen point, and restarts:
  - killed during a model request (lease refused while alive, reclaimed at epoch 2, lost request counted and resent once, replay changes nothing);
  - killed after the model's reply (reply reused, not requested again, tokens counted once);
  - a changed task cannot resume (`stale_attempt`);
  - a corrupt line in the middle of the journal stops the run, and nothing is dropped or sent again;
  - a corrupt lease blocks the run instead of repeating the request;
  - the journal holds no absolute path.
- `crates/molly-core/tests/record_e2e.rs` runs the real binary and checks that the journal is enough:
  - a finished run replays from the journal alone;
  - a run killed right after its conclusion is concluded;
  - an edited conclusion is refused;
  - the evidence bundle has the same file names and shapes as one from an earlier version;
  - old run directories replay and show as before, and unfinished ones are refused unchanged.
- `crates/molly-core/tests/run_id_containment.rs` runs the real binary with task ids and run ids that try to leave the roots (`../../x`, `../x`, `a/b`, a trailing `/`, `../victim/` into an existing directory, a directory that is not a run, a symlink) and checks that each exits non-zero and writes nothing outside the roots.
- `crates/molly-core/tests/resume_e2e.rs` compares the evidence of a disturbed run with an undisturbed one:
  - a run writes what was recorded in `crates/molly-run/fixtures/recorded`;
  - a run that stops after any entry of its journal is finished by the next process with the same evidence, and nothing that was answered is asked again;
  - a process killed in the middle of writing the evidence bundle leaves no conclusion in the journal, and the next one writes the whole bundle;
  - a process that loses its lease during a model request or during a verification writes nothing and exits 4;
  - a process that lost its lease before its first action does not even load the model;
  - a process that gets other code than the one before it has that code verified, and does not end with the earlier verdict.
- `crates/molly-core/tests/counting_e2e.rs` runs the real binary and checks the totals:
  - killed during a model request, and the next process cannot load the model (lost request counted, run ends as `NOT_RUN`, replay changes nothing);
  - killed during a model request, and the next process has another prompt (lost request and new one counted);
  - a concluded run keeps the number of attempts in its conclusion.
- `crates/molly-run/src/durable/tests.rs` covers:
  - lease contention, expiry and takeover fencing;
  - heartbeat renewal (held for twice its TTL, checked throughout) and release;
  - corrupt lease files;
  - the token staying out of the holder's name.
- `crates/molly-run/tests/` covers the journal's lines (`entry.rs`), the file (`journal.rs`), what follows from the entries (`view.rs`, `view_lost.rs`, `view_reused.rs`, `events.rs`, `accounting.rs`, `bundle.rs`), what a run does next (`next.rs`, `next_restart.rs`, `next_recorded.rs`) and old run directories (`legacy.rs`).
- `docs/rust/evidence/durable/` holds a real local-model run that was killed with `kill -9` mid-request and restarted.

## Not covered yet

- **More than one machine.** The lease lock is a local file, so leases across hosts need a shared CAS store (Logres's `ExecutionStateStore`).
- **Cancellation and timeout intents** (Logres `CancellationAuthorization`).
