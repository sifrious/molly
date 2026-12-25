# Opt-in Linear tracker (MME-9531)

Molly can post run progress to a Linear issue. It is **off** unless you ask for it, and a
run behaves identically with it off.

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

The journal itself is fenced: every append (including a `tracker` record) re-checks the
holder and epoch under `lease.lock` and refuses to write if the lease has been lost. A
holder paused (`SIGSTOP`) long enough for another process to take over cannot append
when it resumes, so it cannot fork the hash chain. The tracker also calls `lease.check()`
immediately before each post. The same exit 4 (`foreign_lease` / `lease_expired`) is
used on the concluded-replay path when a stale holder lost the lease mid-retry.
A replay of a finished run whose posts are already recorded does not take the lease,
so concurrent replays exit 0 and a read-only state directory still returns the result.

Posts are keyed by subject (`started`, or a digest of the run id and the command), not by journal
`seq`. The subject is the logical event being reported; `seq` numbers every line,
including `torn_tail_discarded` and `interrupted`, and is not the idempotency unit.

## Failure

A tracker failure never changes a run's verdict. It is journaled as `tracker_failed`
and retried on the next run or replay of the same `--run-id` (a finished run replays and
posts only what is missing). The error text in that entry is token-scrubbed and
passed through the same codename map as posted bodies.
