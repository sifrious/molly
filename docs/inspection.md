# Inspecting tasks, runs, and conversations

Every task links to its runs, every run links to the conversation Molly had with the agent, and the conversation links back. `molly:inspect` follows those links from any starting point.

```bash
php artisan molly:inspect ready-check
php artisan molly:inspect --run=RUN_ID
php artisan molly:inspect --conversation=CONVERSATION_ID
php artisan molly:inspect --conversations
```

The first form shows the task, its runs, and the conversation of the latest run. `--run` starts from one run and includes its loop phase, timing, inputs, outputs, verification, receipts, and stop reason. `--conversation` prints the messages of one conversation. `--conversations` lists them all, and `--conversations --task=ready-check` those of one task. Add `--json` for scripts.

## When a run ended

`molly:inspect --run=RUN_ID` shows when a run started, when it ended, and how long that took:

```json
"timing": {
    "started_at": "2026-12-13T10:00:00+00:00",
    "finished_at": "2026-12-13T10:01:35+00:00",
    "duration_ms": 95000
}
```

`finished_at` is the column `ended_at` of the run, and `molly:task --json` and the MCP operations `show` and `show_run` print it under that name. Molly saves the moment once. When a run is ended a second time, for example because you stopped its task right after the last step, the status changes and the moment stays. The duration is worked out from the two times, which are saved to the second.

Both values are `null` while the run works, and for runs that ended before Molly saved the moment.

The duration is not always working time. A run whose process was killed ends when Molly notices it, and that can be days later. For the run of a task, that is at `molly:stop` or when the task is [recovered](tasks.md#recovery-after-a-crash). For [a `molly:run`](tasks.md#a-killed-mollyrun), it is when somebody looks at the run or the next run starts in the same checkout. The run of a seam step starts when the step is requested, so its duration includes the wait in the queue.

## The nine lines Molly and Merry share

`molly:task TASK --json` prints the task under `shared_task` too, in the nine lines that Molly, Merry, and a Linear ticket share. They are always in this order:

```json
"shared_task": {
    "schema": "task.v1",
    "key": "molly:11111111-1111-4111-8111-111111111111",
    "title": "export-pages",
    "text": "With a filter on, the file has only the first page of rows. Write every page.",
    "state": "needs_you",
    "needs": "approve change",
    "ticket": "MOB-9012",
    "project": "sample/reports",
    "files": ["app/Exports/PageReader.php"],
    "checks": ["tests/Feature/ExportReportTest.php"],
    "links": ["molly_run:22222222-2222-4222-8222-222222222222"]
}
```

`needs` belongs to `state` and says what a person has to do. It is `null` in every other state. `contracts/wave0/task-states.json` lists the state of each status Molly shows. The prompt is redacted as everywhere else.

Merry writes the same lines into the hand-off of a `molly-core` run. Molly reads the ticket from them, and the run in Needs you shows the task it began as. The lines are a copy. Molly keeps her own tasks and needs no Merry.

## Where things live

Tasks, runs, and the events of their history are rows in your application database (`molly_tasks`, `molly_runs`, and `molly_lifecycle_events`). Conversations are JSON files under `~/.molly/conversations/`, or `$MOLLY_HOME/conversations/` if you set `MOLLY_HOME`. A conversation has the ID of its run:

```bash
php artisan molly:inspect --conversation=RUN_ID
```

A run saves its conversation when it ends; looking at a run never changes one. A run that still works has no conversation yet, and its `conversation_id` is `null`. `molly:inspect --run=RUN_ID` shows its prompt and its current phase.

Some runs end without saving a conversation, such as a run whose process was killed before `molly:stop` or recovery settled it. Inspecting the run, its task, or the conversation list saves the missing conversation. Bloom's Tasks, Runs, and Conversations screens do the same. `--ensure-conversations` is still accepted and is not required.

When Molly cannot write the conversation at the end of the run, the saved report of the run has the reason as `conversation_error`. A later look saves the conversation and leaves the report as it is.

Conversations from earlier versions have an ID of their own. They keep it, and Molly finds them by their run once the run has ended. If you inspected a run while it worked and updated Molly before it ended, the run has two conversations. `molly:inspect` links to the complete one.

## What a conversation holds

The messages are the prompt Molly sent, the phase changes, the verification receipts, any error, and, for a run that was stopped, the stop reason, each with a timestamp and a provenance record naming the run it came from. Model responses that were rejected before they were applied are not replayed as messages; the error explains why.

Retrying or stopping stays with `molly:retry` and `molly:stop`. Inspecting never changes a task or a run, so you can do it while the run still works.

## In Bloom

Bloom's Tasks and Conversations screens are views over the same command. See [Molly with Bloom](bloom.md).

## Next

- [Tasks](tasks.md)
- [Verification](verification.md)
