# Opt-in Linear tracker (MME-9531)

Molly can post run progress to a Linear issue. It is **off** unless you ask for it, and a
run behaves identically with it off.

```sh
export LINEAR_API_KEY=...        # or name another variable with --tracker-token-env
molly-core run ... --tracker linear --tracker-issue MME-123
```

- The token comes only from the environment. It is never accepted on the command line and
  never written to state, receipts, evidence, the journal or checkpoints. It is removed
  from error text and hidden from `Debug`.
- `--tracker-url` defaults to `https://api.linear.app/graphql`. The URL is parsed
  strictly (no hand-rolled host split). Userinfo is rejected. Only `https://` is
  accepted, or plain `http://` when the real host is `localhost`, an address in
  `127.0.0.0/8`, or `::1` (IPv6 in brackets). A trailing-dot `localhost.`, a sibling
  name such as `localhost.evil.com`, and a percent-encoded host are not loopback.

## What is posted

One comment per journal subject, derived from journal entries and never from agent
messages: the run starting; each independent verdict (outcome, diff sha256, sha256 of the
`verdict.json` in the evidence bundle, the evidence path as `<evidence>/<run>/verify/...`,
protected tests confirmed); and the conclusion. Text carries no absolute paths.

## Idempotency

1. A post is recorded as a `tracker` line in the journal, keyed by its subject, so a replay
   or recovery posts only what is missing. Subjects are also unique in the update list, so
   a repeated journal key posts only once.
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
immediately before each post.

## Failure

A tracker failure never changes a run's verdict. It is checkpointed as `tracker.failed`
and retried on the next run or replay of the same `--run-id` (a finished run replays and
posts only what is missing).
