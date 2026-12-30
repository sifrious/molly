# Local run dashboard (MME-9527, first slice)

`molly-core serve` is a small web view of runs that `molly-core run` has already
persisted. It changes no run. It is the first slice of MME-9527, not its full proof: it shows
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

While a run is still going, the counts of what was packed are missing: they are in the
evidence bundle, which is written at the end.

## When a file cannot be read

A file that is there and cannot be read is named on the list of runs, on the page of the run
and in what `molly-core show` prints, with its place and the reason:

```text
Could not read: <state>/demo-1/task.json (it cannot be parsed)
```

In the JSON this is the list `unreadable`, with a `file` and a `why` for each one. It is empty
when every file could be read. The list of runs reads only the files in the run directory, so
it does not name a file of the evidence. A missing file is normal, for example the
`pack.json` of a run that is still going, and is not named.

| Reason | What it means |
| --- | --- |
| `it cannot be parsed` | The file is damaged, or it is not what Molly writes under this name. |
| `too large: … bytes, the limit is …` | A journal over 4 MiB or another file over 512 KiB is not read, so that a few requests do not fill the memory. Open the file yourself at the place that the line names. |
| `not a regular file` | A link is not followed, because it could show any file of this machine. |
| `journal_corrupt at seq …` | The journal is damaged at this entry. |
| A message of the operating system, such as `Permission denied` | The file cannot be opened. |

The limits fit usual journals: with every file at its limit, eight requests at once took at most
464 MB in our measurements. A journal of 4 MiB made of 20,000 short entries took up to 1,290 MB,
but the longest of 358 real journals has 18 entries.

The status of a run comes from its journal and from nothing else. A damaged `task.json` does
not change it. When the journal itself cannot be read, the run has no result, and its status is
`journal_corrupt`, `journal_too_large` or `journal_unreadable`. The dashboard does not guess
how the run ended from the evidence. A run directory without a journal holds no run and is not
listed.

The folder `<evidence>/<run id>` has to be a real folder too. A linked one is shown as not found.

## Slow clients

Eight threads answer the connections. The system keeps others waiting in the order in which they
came, on macOS up to 128 of them, and refuses any more. A client has five seconds to send its
whole request, and then five seconds to take the whole answer. After that its connection is
closed.

So eight clients that send nothing stall the dashboard for five seconds. Eight clients that ask
for a long page and do not take it stall it for five seconds after the page is made. Every
further eight of them that came before you add the same time again. There is no option for these
numbers.

## What it does not do

- It only binds loopback (`127.0.0.1`, `::1`); `--addr` refuses anything else, and
  requests whose `Host` is not loopback get 403.
- It never starts, resumes or changes a run. The requests that write save custom loop steps in
  `<state>/loop-steps.json`, keep a question about a step beside its run, or index a graph into the
  knowledge store. A question goes to the model that you name on the page.
- A request with two `Host` lines gets 400. One with a line of more than 2048 bytes, more than
  100 header lines or more than 16 KB in all gets 431.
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

## Private stage status

Run a separate read-only status listener on the same Mac:

    molly-core serve --addr 127.0.0.1 --port 8790 --private-status /path/to/private/status.json

Open /private-status. This opt-in process serves only the status page,
its JSON representation and shared styles. Existing model, mutation and raw
run endpoints are not available from this listener. It requires loopback and
a loopback Host, uses no-store, and does not proxy remote requests.

An authorized local evidence publisher atomically replaces the private
manifest after validating receipts. Shape: version
molly.private_status.v1, rows with ticket, repo, completed_stage (0–11),
state (ready, blocked, prepared, verifying, running), optional tests and
assertions (both or neither), optional UTC evidence_at, optional
scope_limit docs_slice_only. The dashboard rereads it directly; a visible
page checks for changes every 15 seconds, without reloading unchanged data.
Neither this page nor the manifest closes tickets or proves a newer receipt
has been published. Never put raw receipts or private profile text in the
manifest, the repo, or CI.
