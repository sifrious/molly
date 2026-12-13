# Local run dashboard (MME-9527, first slice)

`molly-core serve` is a small, read-only web view of runs that `molly-core run` has
already persisted. It is the first slice of MME-9527, not its full proof: it shows
what one local run did, from its [journal](command-journal.md) and evidence, and nothing else.

## Run a fresh loop and open it

From the repository root, with local Ollama running and `nemotron-3.5-super:120b-a12b-nvfp4` pulled (79 GB; the first request after loading it takes minutes, which the workflow's `warmup` absorbs). To use a smaller model, set `model` on the `implement` and `repair` stages of a copy of the workflow:

```sh
cargo build -p molly-core

./target/debug/molly-core run --demo --run-id demo-1 \
  --task crates/molly-run/fixtures/m1/task.json \
  --workflow crates/molly-run/fixtures/m1/workflow.yaml \
  --evidence .molly/evidence --state .molly/runs

./target/debug/molly-core serve --state .molly/runs --evidence .molly/evidence
# then open http://127.0.0.1:8790/runs/demo-1
```

Use a new `--run-id` for each fresh loop; the same id replays the finished run from its
journal. `molly-core show demo-1 --state .molly/runs --evidence .molly/evidence` prints
the same stages in the terminal (`--json` for the scrubbed view model).
`.molly/` is gitignored.

## What it shows

For each run: the task (goal, frozen base, authorized and protected paths), retrieval
(what was packed and why), every model attempt with its tokens, latency and an excerpt
of the reply, the patch and its diff, the independent verdict from `molly-core verify`
(checks, protected tests confirmed by name, blockers, stated limits, commands), the
timeline, and the evidence files listed in `bundle.sha256`.

A run whose journal is damaged is listed with the status `journal_corrupt`. While a run is
still going, the counts of what was packed are missing: they are in the evidence bundle,
which is written at the end.

## What it does not do

- It only binds loopback (`127.0.0.1`, `::1`); `--addr` refuses anything else, and
  requests whose `Host` is not loopback get 403.
- GET and HEAD only; anything else gets 405. It never starts, resumes or changes a run.
- It never reads `lease.json`. Run ids are validated before any file is opened.
- Output passes through molly-redaction and replaces state, evidence, repository,
  temporary and home paths with labels such as `<evidence>`. A reply and a diff are cut
  to their excerpt after that, so half of a secret is never shown.
- It knows the environment of its own process, not that of the run. A secret that only
  the run's environment knew is found by its shape alone.
- Responses carry `Content-Security-Policy: default-src 'none'` (inline styles only),
  `X-Content-Type-Options: nosniff` and `Cache-Control: no-store`.
- No supervisor, queue, multi-run controls or remote access. Those belong to the rest
  of MME-9527 and MME-9528.
