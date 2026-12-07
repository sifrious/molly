# Typed command journal (MME-9526)

Every effectful step of a `molly-core run` is a typed command with an idempotency key,
recorded in `<state>/<run-id>/journal.jsonl`. The journal is the source of truth for what
the run did. Recovery replays it, and receipts are derived from it.

## Commands

| Command | Inputs (what the key is made from) | Result |
| --- | --- | --- |
| `model_request` | attempt, stage, sha256 of the exact prompt | the model receipt |
| `verify` | attempt, sha256 of the exact diff | the independent verdict |
| `conclude` | none | the final summary |

`key = sha256(run id | command kind | sha256(inputs))`. The same command in the same run
always has the same key, so asking again is recognisably the same request.

## Lines

Append-only, fsynced, and hash-chained (`prev_sha256` is the sha256 of the previous line,
`seq` has no gaps):

- `intent`: written *before* the model is asked or the verifier started.
- `result`: the command finished; carries the result and its `result_sha256`.
- `interrupted`: an intent from an older epoch with no result. The request was still
  sent, so it is accounted once and the command runs again.
- `torn_tail_discarded`: a crash left an unterminated last line; it was dropped. A bad line followed by more content is not a torn tail: it is `journal_corrupt`.
- `tracker`: an optional tracker post for a journal subject (MME-9531).

A `journal.jsonl` (or `checkpoints.jsonl`) that is a symlink is refused; the file is never followed. A journal or checkpoint log over 32 MiB is refused as well, so a run cannot fill the disk.

When the journal is opened under a live lease, every append re-validates that holder
and epoch under `lease.lock`. A process that has lost the lease cannot write a line,
so a stale holder cannot fork the hash chain.

## Recovery

1. Open the journal: drop only an unterminated last line, verify the chain and every
   result digest. A broken chain, or a bad line followed by more content, is
   `journal_corrupt`, exit 1, and the file is left as it is. A concluded replay also
   verifies the journal (without rewriting it) when the file is present.
2. A command whose key has a `result` is never run again.
3. An `intent` from an older epoch with no `result` becomes an `interrupted` line.
4. `receipts/*.json` are projections of journal results. The file name is derived from
   the typed command (`model-NNN`, `verify-NNN`, `finalize`, `interrupted-NNN-eN`), never
   taken as a path from the stored `receipt` field. A name that does not match, or that
   is not a plain file name, is `journal_corrupt`. Any receipt that is missing or differs
   from the journal is rewritten (checkpoint `receipts.rebuilt_from_journal`), so a lost
   or edited receipt file cannot change what the run did.

`checkpoints.jsonl` is still written for the timeline and the dashboard; the journal is
what recovery trusts.

## What this does not protect against

The chain detects edits, removed lines and reordering. It cannot detect someone who
rewrites the whole file *and* every digest, because there is no signing key. Treat it as
tamper-evident against accident and casual edits, not against a determined local attacker.
