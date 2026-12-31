# Molly ticket runs as durable workflows (MME-10180)

`crates/molly-workflows` records each Molly ticket attempt as a laravel-rust 0.4 durable workflow, so the workflow dashboard can show runs, queues and workers. It is a recorder for now: the runners still do the work and keep their own SQLite queues.

## What is recorded

- One `molly.ticket` run per ticket attempt, keyed by runner, ticket and attempt. The `molly_workflow_attempts` table maps that key to the run, so starting the same attempt again, even after it finished, returns the same run.
- The run waits on an inbox. Each of Molly's 12 steps the runner reports (hypothesis, evidence, statement, inventory, fix, system_check, plan_comparison, drafts, publish, monitor, compare, follow_up) is recorded as a workflow step. A step reported `failed` fails the run.
- The attempt's end completes the run, or fails it when reported `failed`.
- Runs use the `molly-tickets` queue. After each write the command drains that queue itself, so no separate worker is needed for recording.

## Commands

```shell
cargo build --release -p molly-workflows
molly-workflows migrate
molly-workflows workflow:start    --ticket MME-1234 --attempt 1 --runner claude-lanes
molly-workflows workflow:step     --ticket MME-1234 --attempt 1 --step hypothesis [--status completed|failed|skipped]
molly-workflows workflow:complete --ticket MME-1234 --attempt 1 [--status completed|failed] [--detail "..."]
molly-workflows workflow:attempt  --ticket MME-1234 --attempt 1
molly-workflows workflow:work     # long-lived queue worker, which the workflow dashboard's worker list shows
molly-workflows workflow:list --name=molly.ticket
```

The database is `MOLLY_WORKFLOW_DB`, default `~/.molly/private/workflows/workflows.sqlite`. The shell's `DB_*` variables are ignored.

## Claude lanes recorder

`scripts/workflows/durable_recorder.py` calls the binary for the lanes. It does nothing unless `MOLLY_DURABLE_WORKFLOWS` is `1`, `true`, `yes` or `on`, and it never raises into the runner. `MOLLY_WORKFLOWS_BIN` names the binary; otherwise it is found on `PATH` or at `~/.local/bin/molly-workflows`.

```python
import durable_recorder as dw
dw.start(ident, attempt)
dw.steps_from_loop_result(ident, attempt, loop_result_path)
dw.complete(ident, attempt, "completed")  # or "failed"
```

The lanes do not call it yet. The cutover is: install the binary, run `migrate`, add those calls to the lanes' orchestrator at the start of a ticket, after `loop-result.json` is written and at the end, and start the lanes with `MOLLY_DURABLE_WORKFLOWS=1`. Until then `queue.sqlite` and the local runner's `state.sqlite` stay the source of truth.

## Pointing the workflow dashboard at the workflow database

the workflow dashboard is a provider inside a laravel-rust 0.4 application and reads that application's database. The workflow dashboard example app `examples/onboarding` in its own repository can host it:

1. Build and migrate the workflow database as above.
2. In the workflow dashboard host app, set `DB_CONNECTION=sqlite` and `DATABASE_URL="sqlite://$HOME/.molly/private/workflows/workflows.sqlite?mode=ro"` (the default database at `~/.molly/private/workflows/workflows.sqlite`, with the home directory expanded), or `mode=rwc` if the workflow dashboard's own observation migrations still need to run there (`cargo run -- migrate` in the host app adds the workflow dashboard's two tables).
3. Start the host app and open the dashboard path. Runs are listed under the workflow `molly.ticket`, with ticket, runner and attempt as attributes, and each of the 12 steps as a step. Queue depth comes from the `jobs` table of the same database.

Retries and requeues still come from the runners' own queues. Moving them to the workflow engine (`workflow:retry`, step `tries` and backoff) is the step after the recorded runs look right in the workflow dashboard.
