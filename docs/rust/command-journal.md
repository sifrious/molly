# The run journal (MME-9526, MME-9688)

`journal.jsonl` is the authoritative record of a `molly-core run`. The run's status, its result and its receipts are not stored anywhere else: Molly works them out from the journal each time it needs them, so they cannot disagree with it.

A run directory, `<state>/<run-id>/`, holds these files:

| File | What it is |
| --- | --- |
| `task.json`, `workflow.yaml` | The frozen inputs, as the caller gave them. |
| `journal.jsonl` | What happened, one entry per line. |
| `lease.json` | Which process holds the run now. It is not a fact about the run. |
| `work/` | The copy of the repository, the candidate worktrees and the verifier's output. |

To see what a run did, use `molly-core show <run-id>`, or read the journal. Each line is one JSON object. `show` and the dashboard do not read a journal over 4 MiB, and say so: see [When a file cannot be read](dashboard.md#when-a-file-cannot-be-read).

## Entries

Every entry has `seq` (its line number, from 0), `epoch` (1 for the first process, one more after each restart), `at_ms`, `prev_sha256` (the digest of the line before it) and `phase`:

| `phase` | Written when | Holds |
| --- | --- | --- |
| `lease_acquired`, `lease_recovered` | A process took the run. `lease_recovered` means that the process before it was killed. | `holder`, `program_sha256`, `ttl_ms`, and for a recovery `previous_holder` and `expired_at_ms` |
| `started` | The inputs are frozen. | `task_sha256`, `workflow_sha256`, and for a `molly-core run` the `knowledge` it found: `{"store": "found", "origin", "workspace_id", "retrieval": "all_graphs"}`, or `{"store": "absent", "searched", "retrieval": "lexical"}` when no knowledge store exists. `origin` and `searched` name inputs (`--knowledge`, `MOLLY_KNOWLEDGE_STORE`, `workspace`, `MOLLY_HOME`), never a path. A resumed run keeps the retrieval this entry records. `reply_format` is `molly.edits.v1` when the run asks for exact edits (see [Reply formats](#reply-formats)), and is left out otherwise. |
| `base_frozen` | The repository was copied and committed. | `base`, and `left_out` when the copy left out a `.env` file or a link in `vendor/`: their paths relative to the repository, sorted. No content is recorded. |
| `evidence_pack_frozen` | The run froze its evidence pack from every graph of the workspace, before the first model request. A resumed or replayed run loads this pack and never compiles another. | `file`, `schema`, `pack_sha256`, `canonical_bytes_sha256`, `policy_sha256`, `base`, `source_revision`, `workspace_id`, `task_id`, `manifest_digests` (one digest for each graph, registered graphs included), and the counts of `items`, `omissions` and `blockers` |
| `loop_bound` | A run with `--loop` checked its frozen copy against [the loop's records](loop.md#start-a-run-from-the-loop). | `change`, `loop_sha256`, `statement_sha256`, `inventory_sha256` |
| `warmup` | The model was loaded before the first attempt. | `request_ms`, `error` when it failed, the `request` it sent with the Ollama version, and Ollama's counters when it answered |
| `intent` | A command is about to run. | `command`, `inputs`, and for a model request the `request`: the size, digest and logical input tokens of the exact prompt, the provider and the cost, and for a request to the local Ollama its `ollama_version` (`null` when it is not known). The `request` is not an input, so it changes no key or receipt. |
| `result` | The command finished. | `command`, `inputs`, `result`, `result_sha256` |
| `interrupted` | A request was sent by a process that was killed before the reply. | `command`, `inputs`, `lost_epoch` |
| `tracker`, `tracker_failed` | A comment was posted to the tracker, or posting or a status change failed. | See [the Linear tracker](linear-tracker.md) |
| `tracker_status` | A status change on the tracker issue was applied or skipped. | `subject`, `target`, `outcome`, and `state_id` and `updated` or `reason`. See [status changes](linear-tracker.md#status-changes) |
| `torn_tail_discarded` | A crash cut off the last line and the next process dropped it. | `bytes` |

`program_sha256` is the digest of the `molly-core` file that the process runs. When it differs between two processes, the second one may have sent another prompt for the same task, and then it asked the model again. It is `null` when the file was gone, and a journal from an earlier version does not have it.

A reply and a diff are in the journal as they were, with a secret in them if there was one. What Molly makes from the journal shows no secrets: see [secrets in a run](../operating/molly-first.md#secrets-in-a-run).

There are three commands:

| `command` | `inputs` | `result` |
| --- | --- | --- |
| `model_request` | The attempt, the stage and the sha256 of the exact prompt | The reply, the `thinking` of the model when Ollama returned any, Ollama's token, cache and duration counters, the reason it stopped and how long it took, or the error. A counter that Ollama did not report is `null`. [An answer that was cut off](#an-answer-that-was-cut-off) adds `num_predict`, `cut_replies` and `output_truncated`. |
| `verify` | The attempt and the sha256 of the exact diff | The diff and the independent verdict |
| `conclude` | None | The verdict, the number of attempts, requests and tokens, and the time. `attempts` is the highest attempt number among the requests, the lost ones too. `accounting` says whether the token totals count every request, see [accounting](durable-local.md#idempotency-and-accounting). |

## What a run does next

`crates/molly-run/src/next.rs` decides it. `next(plan, entries, diff)` reads the entries from the start and names one action:

| Action | When |
| --- | --- |
| `Warm` | The workflow asks for a warm-up, this process would send the first request, and it has not warmed the model. |
| `Settle` | An earlier process sent a request and was killed before the reply, and the journal has no `interrupted` entry about it yet. |
| `Ask` | The next attempt has no reply, or its last reply answers another prompt. |
| `Apply` | The reply has code, and nothing verified it since the reply and since the base was frozen. |
| `Verify` | The code was applied, and its diff is not the one that just failed. |
| `Conclude` | The model could not be loaded, the verdict is not `FAIL`, the model did not answer, the attempts are used up, or a repair repeated itself. |

The first two come first, in this order. A process that has to load the model tries that once. Then it settles every lost request, one by one, whatever prompt or attempt it was for. Only then does the run go on, or end because the model could not be loaded.

`next` opens no file, reads no clock and does not know about the lease. The same plan and entries always give the same action, so a process that takes over a run with the same prompts and base decides what the process before it would have decided.

Two processes can send different prompts for one attempt. The order of the entries says which verdict is about which code: a verification belongs to the last reply to its attempt that comes before it.

`run` in `crates/molly-run/src/run.rs` does what `next` says, one action at a time. It checks the lease before each action and writes the result to the journal after it. `bundle` in `crates/molly-run/src/bundle.rs` works out every evidence file from the entries, and `run` writes them.

## What follows from the entries

`crates/molly-run/src/view.rs` answers questions about a run from its entries. It opens no file and reads no clock.

* The status is `preparing` until there is a `base_frozen` entry, then `running`. The `conclude` result ends it: `succeeded` for `PASS`, `needs_input` for `REVIEW_REQUIRED` and `failed` for `FAIL` or `NOT_RUN`. `molly_verify::Outcome` holds this mapping and the one to exit codes.
* A receipt is the `result` entry of one exact command. Its name, such as `model-001`, follows from the command.
* The timeline in `molly-core show` and in the bundle's `events.jsonl` is the list of entries under the event names that were there before.
* `model.receipt_reused` and `verification.reused` name the results that a process went on from. Its first command says which ones: a process that begins with the verification of attempt 2 used the reply and the verdict of attempt 1, and the reply of attempt 2. A process that asks for attempt 1 again used none.

## Recovery

1. Molly checks the whole journal before it uses any of it: the line numbers, the chain, each command and each result digest.
2. A last line without a newline is what a crash leaves behind. The process that holds the lease cuts it off, and the journal says so.
3. Any other bad line stops the run with `journal_corrupt`, the line number and the reason (exit code 1). The file stays as it is. Dropping the line would drop every line after it, including requests that were already sent.
4. A command whose `result` still counts does not run again. [What a run does next](#what-a-run-does-next) says when it counts.
5. A model request that has an `intent` from an older epoch and no `result` after it gets an `interrupted` entry. It was sent, so it is counted once. The run asks again only if it still needs the answer.

Only the process that holds the lease can append. Each append checks the holder and the epoch under `lease.lock`, so a process that was paused and lost the run cannot write a line.

`result_sha256` looks like a second copy of something the chain already covers. It is not. The chain covers a line through the line after it, and nothing follows the conclusion of a finished run. This digest is what catches an edit there.

## An answer that was cut off

Ollama says `done_reason: "length"` when an answer reached its token limit (`options.num_predict`) or the end of the context window. The run does not read such an answer as code. It sends the same prompt again with more room, inside the same `model_request` command, and journals one `result` for all of the requests ([limit the output of Ollama](../providers.md#limit-the-output-of-ollama)).

| Field of the `result` | Holds |
| --- | --- |
| `thinking` | The reasoning that Ollama returned beside `response`. Left out when there was none. |
| `num_predict` | The `options.num_predict` of the request that gave this reply: a limit, `-1` for no limit, `null` when none was sent. Only in a reply that was cut off or that followed one. |
| `cut_replies` | Every earlier answer to this prompt that was cut off, oldest first. Each is a whole reply: `response`, `thinking`, the counters, `done_reason`, `request_ms` and its own `num_predict`. Left out when the first answer was complete. |
| `output_truncated` | `true` when this reply is cut off too and no request with more room was left: two retries were sent, or the request already had no limit. |

`response`, the counters and `request_ms` of the `result` are those of the last request. Accounting reads them, so the tokens and the time of the cut answers are in `cut_replies` only and in no total.

A `result` with `output_truncated` ends the run `NOT_RUN` with the blocker `model_output_truncated`. No repair is asked, and the text is never applied. A routed request is not sent again. Its `result` keeps `done_reason: "length"`, and the run reads its text as it reads any reply.

`thinking` is model text like `response`: the journal holds it as it was, and what Molly makes from the journal shows no secrets. `prompts.jsonl` keeps the redacted `thinking` of every reply, and gets a line for each cut answer when it arrives, with `done_reason` and `num_predict`.

## Reply formats

The task decides what a model reply holds. The `bounded_edit` key of the task sets it:

| `bounded_edit` | The reply |
| --- | --- |
| Left out, `null` or `true` | Exact edits, for a task with one authorized file or more, on the stage model and on a routed provider. |
| `false` | Whole files, as before exact edits were the default: the complete new contents of the one authorized file in a code block, or the files envelope `{"summary", "files": [{"path", "content"}]}` for a task with more files. |
| An object with `source_sha256`, `first_line` and `last_line` | The pinned single-file edit: one `molly.tier_zero.v1` edit of at most 24 lines against the pinned excerpt, on the two supported local models. |

Exact edits are one JSON object in a single `json` code block:

```json
{
  "edits": [{"path": "src/lib.rs", "find": "a - b", "replace": "a + b"}],
  "new_files": [{"path": "src/new.rs", "content": "pub fn new() {}\n"}]
}
```

`new_files` and an optional `summary` may be left out. The run applies the edits to the files of the base in the order of the reply, then checks the result as it checks any candidate: the size limit, the scope of the task, the protected files and the stage profile. It writes nothing and records a `FAIL` with `candidate_refused` when one of these holds:

| Blocker | Cause |
| --- | --- |
| `reply_not_edits` | The code block is not this JSON object, or has another key, such as the `files` of the envelope. |
| `reply_names_no_edit` | `edits` and `new_files` are both empty. |
| `edit_anchor_missing` | `find` is not in the file, character for character. |
| `edit_anchor_ambiguous` | `find` is in the file more than once. |
| `edit_anchor_empty`, `edit_no_change` | `find` is empty, or equals `replace`. |
| `edit_target_missing` | The edit names a file that the base does not have. Its contents belong in `new_files`. |
| `edit_target_not_text` | The file is not UTF-8 text. |
| `full_file_replacement` | `new_files` names a file that exists and is not empty, or a `find` covers the whole of a file of more than 8 lines. |

The next attempt gets these blockers in its prompt. An edit to a path outside the authorized files reads nothing, and the scope check refuses it by name, for example `protected_path: tests/arith.rs`.

A run keeps the reply format that it started with. A journal whose `started` entry has no `reply_format` was written by a run that asked for whole files or a pinned edit, including every run from before exact edits were the default. A process that resumes such a run composes the same whole-file prompts, so each recorded reply still answers its recorded prompt and no request is sent again because of the new default.

## Run directories from earlier versions

Earlier versions also wrote `run.json`, `checkpoints.jsonl` and `receipts/` into the run directory, and stored `key`, `inputs_sha256` and `receipt` in the journal's entries. `crates/molly-run/src/legacy.rs` reads these directories. It does not convert or change them.

| The directory has | `show`, `serve` | `run --run-id` |
| --- | --- | --- |
| A journal with a conclusion | Shows the run as before | Replays it as before |
| A journal without a conclusion | Shows how far it got | Refuses it. Start a new run. |
| No `journal.jsonl` | Holds no run | Refuses it and names the directory. Start a new run. |

When `run.json` and the journal disagree, the journal is right. This could happen when a process was killed between two writes.

## Files the run refuses

* `journal.jsonl` must be a regular file in the run directory. When it is a symlink, the run stops with `journal: journal.jsonl is a symlink; refusing to follow it` (exit code 1) and does not read or write the file the link points at. This holds for an empty target, a target with content and a dangling link, and for a journal that was swapped for a symlink before a resume or a replay. The journal is also opened with `O_NOFOLLOW`, so a link put in its place after the check is refused too.
* The journal is capped at 32 MiB (`JOURNAL_MAX_BYTES`). A larger journal stops the run with `journal: journal.jsonl is over 33554432 bytes; refusing to read, open or append to it`, and the file stays as it is. An append that would put the journal over the cap is refused and writes nothing. A journal of exactly 32 MiB can still be read and replayed. This limit is for the run itself; `show` and the dashboard have their own 4 MiB limit for reading.
* `work/` must be a real directory. When it is a symlink, the run stops with `work: work is a symlink; refusing to follow it` before it freezes the base, so the copy of the repository and the candidate checkouts are not written outside the run directory.

## What this does not protect against

The chain detects edits, removed lines and reordering. It cannot detect someone who rewrites the whole file and every digest, because there is no signing key.
