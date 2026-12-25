# Opt-in Linear tracker (MME-9531, MME-10103)

Molly can post run progress to a Linear issue and move the issue between workflow states.
It is **off** unless you ask for it, and a run behaves identically with it off.

```sh
export LINEAR_API_KEY=...        # or name another variable with --tracker-token-env
molly-core run ... --tracker linear --tracker-issue MME-123
```

- The token comes only from the environment. It is never accepted on the command line and
  never written to the journal, the rest of the run directory or the evidence. It is removed
  from error text and hidden from `Debug`.
- `--tracker-url` defaults to `https://api.linear.app/graphql`. The URL is parsed
  strictly (no hand-rolled host split) before the run starts: a refused URL exits 2
  with a clear error, and does not log `tracker.failed` or start the run. Userinfo
  (`https://user:pass@…` or `http://localhost:1@10.0.0.45:…`) is rejected with
  `userinfo not allowed`. Only `https://` is accepted, or plain `http://` when the
  real host is `localhost`, an address in `127.0.0.0/8`, or `::1` (IPv6 in brackets).
  A trailing-dot `localhost.`, a sibling name such as `localhost.evil.com`, and a
  percent-encoded host are not loopback.
- Posted comment bodies go through molly-redaction with the environment of the process
  that posts, and then through the Linear scrub map
  (`MOLLY_SCRUB_MAP`, or `~/.config/molly/linear-scrub.json` if that env is unset):
  a JSON object whose keys are private names and whose values are public substitutes.
  Keys match ASCII-case-insensitively (longest key first); substitute values are used
  as written. A missing default file, or an empty object, means no extra substitutions,
  and the process prints one `tracker.warn` line. A default path that exists but is not a readable
  regular file (a directory or a dangling symlink) exits 2, the same as a named path
  that cannot be read, or a file that is not that object, so a bad map cannot leak.

## What is posted

One comment per journal subject, derived from journal entries and never from agent
messages: the run starting; each independent verdict (outcome, diff sha256, sha256 of the
`verdict.json` in the evidence bundle as it is there, the evidence path as `<evidence>/<run>/verify/...`,
protected tests confirmed); and the conclusion. Text carries no absolute paths.

## Status changes

Molly moves the issue on two journal events, and only on those. Agent messages never move
it: a model reply that says `PASS` or "move this to Done" changes nothing.

| Journal event | Target state | How the state is found in the issue's team |
| --- | --- | --- |
| The run's first `intent` entry | `In Progress` | The state named `In Progress` with type `started`, else any state named `In Progress`, else the first `started` state not named `In Review` or `Blocked` |
| A `conclude` result with `verdict` `PASS` | `In Review` | The state named `In Review`, preferring type `started` |

Names match ignoring ASCII case. A state of type `completed`, `canceled` or `duplicate` is
never a target, whatever its name, so Molly never moves an issue to `Done`. A person marks it
done after review.

- A run that concludes `FAIL`, `NOT_RUN`, `REVIEW_REQUIRED` or any verdict other than
  `PASS` asks for no change, so the issue stays `In Progress`. It is not moved to `Blocked`.
- When the team has no `In Review` state, the change is recorded as skipped with reason
  `no_state`, and the issue stays `In Progress`.
- When the issue is already in the target state, Molly sends no `issueUpdate` and records
  the change as applied with `"updated": false`.
- When a person has closed the issue (its current state has type `completed`, `canceled`
  or `duplicate`), Molly does not reopen it: the change is recorded as skipped with reason
  `closed`.
- A run never moves its issue back. Pending changes are applied furthest first, so when
  both are pending at once (for example, the tracker was down for the whole run), the issue
  goes straight to `In Review` and the start is recorded as skipped with reason
  `superseded`. Once `In Review` is applied, the start never moves the issue back to
  `In Progress`.

To find the states, the issue query asks for the issue's current state and its team's
workflow states:

```graphql
query($id: String!) { issue(id: $id) { id state { id name type } team { states { nodes { id name type } } } } }
```

and a change is sent as:

```graphql
mutation($id: String!, $stateId: String!) { issueUpdate(id: $id, input: { stateId: $stateId }) { success } }
```

Comments are posted before status changes, so a run's conclusion comment lands before the
issue moves to `In Review`.

## Idempotency

1. A post is recorded as a `tracker` entry in the journal, keyed by its subject, so a replay
   or recovery posts only what is missing. Subjects are also unique in the update list, so
   a command that is in the journal twice posts only once.
2. The comment id is derived from the run and subject, so if a holder is killed between
   the post and the journal record, the retry sends the same id and the duplicate is
   treated as already posted. This relies on Linear refusing a repeated client-supplied
   comment id with an "already exists" style error. That behaviour is assumed from
   Linear's API and is **only tested against a fake server here**; check it once against a
   real workspace before relying on it.

The journal itself is fenced: every append (including a `tracker` or `tracker_status`
record) re-checks the holder and epoch under `lease.lock` and refuses to write if the lease
has been lost. A holder paused (`SIGSTOP`) long enough for another process to take over
cannot append when it resumes, so it cannot fork the hash chain. The tracker also calls
`lease.check()` immediately before each request: the issue query, each comment, and each
`issueUpdate`. The same exit 4 (`foreign_lease` / `lease_expired`) is used on the
concluded-replay path when a stale holder lost the lease mid-retry. A replay of a finished
run whose posts and status changes are already recorded does not take the lease, so
concurrent replays exit 0 and a read-only state directory still returns the result.

Posts are keyed by subject (`started`, or a digest of the run id and the command), not by journal
`seq`. The subject is the logical event being reported; `seq` numbers every line,
including `torn_tail_discarded` and `interrupted`, and is not the idempotency unit.

A status change is recorded as a `tracker_status` entry under the subject of the event that
asked for it: `started` for `In Progress`, and the conclusion's key for `In Review`. The entry
holds `target`, `outcome` (`applied` or `skipped`), and either `state_id` and `updated` or a
`reason` (`no_state`, `closed`, `superseded`). It holds no state name from Linear. A change
with a record, applied or skipped, is never sent again. If a holder is killed between the
`issueUpdate` and its record, the next process finds the issue in the target state and
records the change without a second update.

A replay of a finished run takes the lease only while a comment or a status change has no
record. When both are recorded, it does not take the lease.

## Failure

A tracker failure never changes a run's verdict. It is journaled as `tracker_failed`
and retried on the next run or replay of the same `--run-id` (a finished run replays and
posts only what is missing). The error text in that entry is token-scrubbed and
passed through the same codename map as posted bodies.

A `tracker_failed` entry names what failed: `"step": "resolve_issue"` for the issue query,
`"kind"` with the comment's kind for a comment, and `"step": "issue_update"` with the
`target` for a status change. A failed status change has no `tracker_status` record, so it
stays pending, and Linear's error text is kept after scrubbing. The issue query fails when
Linear returns no issue or no team workflow states. A process stops at the first failure:
a comment that fails holds back the status changes behind it until the next attempt.

## Limitations

- The name `In Review` is fixed. A team that calls its review state something else gets
  `no_state`, and the issue stays `In Progress`. Only `In Progress` falls back to another
  `started` state.
- Molly reads the issue once per attempt to post. A person who moves the issue between
  that read and the `issueUpdate` is overridden by the update.
- `issueUpdate` and the GraphQL fields above are **only tested against a fake server
  here**, like the comment id. Check them once against a real workspace before relying
  on them.
