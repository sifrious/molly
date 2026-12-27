# The Factory read contract

The Factory is a read-only board of the work Molly holds. It reads the records Molly already saves and writes none. This page names each record, each field the board shows, and what the board shows when a record is missing.

The types are in `src/Factory`. `FactoryRecordKind` lists the records, `FactoryField` lists the fields with their sources, and `FactoryState` lists the states. `tests/Feature/FactoryContractTest.php` checks this page and those types against `tests/Fixtures/factory/contract.json`.

## Who decides what

The Factory decides nothing. It starts no worker, claims no task, renews no lease and resumes no run.

| Decision | Owner |
| --- | --- |
| The status of a saved task | `Sifrious\Molly\Actions\TransitionTask` with `Sifrious\Molly\Contracts\TaskTransition`, saved in `molly_tasks.status` |
| The claim, heartbeat and recovery of a saved task | `Sifrious\Molly\AgentBus\LocalAgentBus`, saved in `molly_tasks` |
| What happened to a saved task | `Sifrious\Molly\Actions\RecordLifecycleEvent`, saved in `molly_lifecycle_events` |
| Whether a run completed | `Sifrious\Molly\Actions\DecideRunCompletion` with `Sifrious\Molly\Verification\CompletionGate` |
| What a molly-core run did | `crates/molly-run/src/journal.rs`, saved in `journal.jsonl` |
| Which process may write a molly-core run | `crates/molly-run/src/durable.rs`, saved in `lease.json` |
| Which loop step runs next | `crates/molly-loop/src/facilitator.rs` |
| What a person decided in the inbox | `Sifrious\Molly\NeedsYou\Decisions`, saved in `decisions.jsonl` |

Molly has two kinds of work, and the Factory keeps them apart as the origin of a card:

- `task`: a saved task, which is a `molly_tasks` row with its `molly_runs` rows and `molly_lifecycle_events` rows.
- `loop`: a molly-core run folder with `task.json`, `journal.jsonl` and `lease.json`.

No record joins the two. A saved task and a molly-core run with the same ticket are two cards.

## The records

| Kind | Where Molly keeps it | Identity | Order | Freshness |
| --- | --- | --- | --- | --- |
| `task` | `molly_tasks` row | `id` | `updated_at` | Read on each request |
| `run` | `molly_runs` row | `id` | `created_at`, then `id` | Read on each request |
| `lifecycle_event` | `molly_lifecycle_events` row | `event_id` | `sequence` | Append-only |
| `orb` | `molly_orbs` row | `id` | `updated_at` | Read on each request |
| `decision` | Line of `decisions.jsonl` in the Molly home folder | `item` and `at` | `at` | Append-only. The last line about an item counts. |
| `ticket_pass` | `molly_ticket_passes` row | `event_id` | `attempted_at` | Read on each request |
| `ticket` | Issue of the Linear project snapshot file | `key` | None | As old as the snapshot file |
| `loop_task` | `task.json` of a run folder | The name of the run folder | None | Written once |
| `loop_lease` | `lease.json` of a run folder | The name of the run folder | `epoch` | Read on each request. The token is never read. |
| `loop_journal_line` | Line of `journal.jsonl` of a run folder | The run folder and the line number | `seq` | Append-only |
| `loop_document` | `loop.json` or `loop-result.json` of a run folder | The run folder and the file name | None | Written by the caller of `molly-core run --loop` |
| `worker_setting` | `molly.agent_bus` and `molly.worker` configuration | One for the application | None | Read on each request |

A record that lacks a required field is refused with `FACTORY_RECORD_INVALID`. `FactoryRecordKind::required()` lists the required fields of each kind.

`FactoryRecords` holds the records of one projection as a set. A record that arrives twice is kept once. Of two versions of a row, the one with the later `updated_at` stays. The projection is a function of the set, so the order in which records arrive never changes it.

## The fields

Each field names its source for a saved task and for a molly-core run. "Unknown" means the board shows the word unknown. It never shows a guess.

| Field | Saved task | molly-core run | How many | When the record is missing |
| --- | --- | --- | --- | --- |
| `task_id` | `molly_tasks.id` | `id` of `task.json` | One | A run folder without `task.json` uses its folder name. |
| `title` | `nickname`, else the first 100 characters of the redacted `prompt` | `title` of `task.json` | One | The task ID is the title. |
| `ticket` | `molly_tasks.ticket` | The ticket key at the start of the task ID | Zero or one | The card shows the local task ID. |
| `ticket_status` | `status` of the issue in the Linear snapshot | The same | Zero or one | Unknown. It never changes the state of a card. |
| `category` | Unsupported | Unsupported | None | Not shown. |
| `workspace` | `workspace_id`, else `workspace` | `workspace_id` of the `evidence_pack_frozen` entry, else `repo` of `task.json` | One | The folder that holds the run folders names the workspace. |
| `revision` | `base_sha` of the run, else of the task | `base` of the last `base_frozen` entry | Zero or one | Unknown. |
| `run_id` | `molly_runs.id` | The name of the run folder | Zero or more for a task, one for a run folder | The task has no attempt yet. |
| `attempt` | `attempt_number`, which counts claims | The highest `inputs.attempt` of the journal, which counts patch attempts | One | Unknown until the run asks its model. |
| `worker_lease` | `worker_id`, `claimed_at`, `heartbeat_at`, `lease_expires_at` | `lease_id`, `holder`, `renewed_at_ms`, `ttl_ms`, `released` of `lease.json` | Zero or one | No worker holds the work. |
| `lease_generation` | Unsupported | `epoch` of `lease.json` | Zero or one | Unknown. |
| `cursor` | The highest `sequence` of the task's events | The highest `seq` of the journal | Zero or one | The card has no cursor. |
| `phase` | `report.phase` of the latest run, else the type of the latest event | The phase and command of the last journal entry | Zero or one | Unknown. |
| `outcome` | `molly_tasks.status` and `molly_runs.status` | `verdict` of the `conclude` result | One | The run has not concluded. |
| `elapsed_time` | From `claimed_at` to `ended_at` of the run | From the first `at_ms` to the last | Zero or one | Unknown. |
| `verification_receipt` | `report.verification_receipts` of the run: verifier, state, `evidence_digest` | The `verify` result with its `result_sha256`, and the `conclude` verdict | Zero or more | The card is never shown as verified. |
| `human_decision` | `approval_requested`, `approval_resolved` and `test_locked` events, and inbox decisions | Inbox decisions about `run:<id>`, and the `awaiting_approval` and `approved` journal phases | Zero or more | Nobody decided. |
| `delivery_receipt` | `pull_request_opened` and `merged` events, and the `molly_ticket_passes` row | Unsupported | Zero or more | The card is not delivered. |

### Unsupported fields

No durable record backs these fields at this commit. The board shows them as unknown or leaves them out. Nothing is filled in from a ticket title, a model name or a default.

| Field | Origin | Reason |
| --- | --- | --- |
| `category` | `task` | molly_tasks has no category column, and the Linear snapshot keeps no labels. |
| `category` | `loop` | task.json has no category field, and the Linear snapshot keeps no labels. |
| `lease_generation` | `task` | molly_tasks has no lease generation. attempt_number counts claims and is shown as the attempt. |
| `delivery_receipt` | `loop` | A molly-core run records ticket comments (tracker) and no pull request or merge. |

## The states

A card has exactly one state. The state comes from Molly's own records. The status of a Linear ticket is shown beside it and never sets it: a ticket that is done in Linear with a failed run is a failed card.

| State | A saved task | A molly-core run |
| --- | --- | --- |
| `queued` | `pending`, and no test waits for a lock | Never. molly-core has no queue. |
| `executing` | `running` with a lease that has not expired | No conclusion, and a lease that is not released, not expired, and whose process runs |
| `needs_you` | `pending` with an authored test that waits for a lock | An `awaiting_approval` entry with no approval after it, or the verdict `REVIEW_REQUIRED` |
| `verified` | `completed`, and the latest run has a passing receipt for every required verifier | The verdict `PASS` with a `verify` result, and no inbox rejection |
| `failed` | `failed`, unless the run was abandoned | The verdict `FAIL`, or an inbox rejection of the run |
| `technically_blocked` | `pending` and the latest event is `start_refused` | The verdict `NOT_RUN` |
| `interrupted` | `stopped`, a run with `RUN_ABANDONED` or `RUN_INTERRUPTED`, or `running` with an expired lease | No conclusion and no live lease |
| `delivered` | A `merged` event after a passing receipt | Never. See the unsupported fields. |
| `stale_evidence` | `completed`, and the passing receipt covers another test digest or another revision than the task has now | The verdict `PASS`, and `loop.json` no longer has the digest the `loop_bound` entry recorded |
| `unknown` | A status Molly does not define, or `completed` without a receipt | A damaged journal, or a concluded journal with a cut-off line |

Four more facts are shown on a card and do not change its state:

- **Approval.** `awaiting`, `approved` or `rejected`. A verified card that nobody approved stays `verified` with the approval `awaiting`. Approval is not delivery.
- **Delivery.** `pull_request` with the URL, `merge` with the commit, and `hub_report` with the state of the `molly_ticket_passes` row. Only a merge makes a card `delivered`.
- **Scheduling.** Whether a worker may claim the task: the task status and the attempt rule of `Sifrious\Molly\Actions\ReadTaskAttempts`. A ticket that is blocked in Linear does not block a claim, and a ticket that is ready does not allow one.
- **Problems.** Each damaged, missing or stale record, by a code such as `journal_corrupt` or `verification_receipt_missing`.

## Missing and damaged records

The Factory fails closed. A record that cannot be read never counts as a pass.

- A journal line that is not JSON, a `seq` that does not follow the line before it, or a `prev_sha256` that is not the SHA-256 of the line before it makes the journal `journal_corrupt`. The card is `unknown` and says so.
- A last journal line without a newline is a write that was cut off. A run that has not concluded keeps its state and shows `journal_torn_tail`. A concluded run with a cut-off line is `unknown`.
- A completed task without a verification receipt is `unknown` with `verification_receipt_missing`.
- A task whose status Molly does not define is `unknown` with `status_unrecognized`.
- A lease on a task that is not running is shown as `orphan_lease`. The Factory does not release it.

The Factory checks the order and the chain of a journal. It does not check the digest of a result or the key of a command, which `crates/molly-run/src/entry.rs` checks when molly-core reads the journal.

## The projection

`Sifrious\Molly\Factory\FactoryProjector::project()` takes a `FactoryRecords` set, the moment of the reading and an optional workspace, and returns a `FactorySnapshot`. It reads no file, no database and no clock, and it writes nothing. The same records and the same moment always give the same snapshot.

- **One card per task and workspace.** The key of a card is the origin, the workspace and the task ID, such as `loop:../../orchard:orc-14-reply-shape`. A retry adds a run to the card. The same task ID in another workspace is another card.
- **Runs are attempts.** A card lists every run, oldest first, each with its own ID. The latest run sets the state.
- **Order.** Cards are ordered by state, then by the newest change, then by key. Events are ordered by `sequence`, journal lines by their line number, and runs by `created_at` and then `id`.
- **Counts.** The counts are the cards of the workspace in scope, by state. They always add up to the number of cards shown.
- **Cursor.** A snapshot names the highest `sequence` it read, the number of records and the digest of the set. A card names the last `sequence` or `seq` of its own records.
- **Artifacts.** A card names the protected test, each verification receipt, the diff, the approved files, the evidence pack and the loop document by digest and revision.
- **Records without a card.** A run or an event that names a task that is not saved, and a lease without a journal, are counted in the problems of the snapshot.

A saved run without a task, a plan and a Linear ticket in review have no card. They stay on the Tasks, Plans and Needs you pages.

`tests/Fixtures/factory/replay.json` holds two workspaces with every state. `tests/Unit/FactoryProjectorTest.php` replays its records one at a time, in three shuffled orders and with every record twice, and compares the result with the snapshot of one full reading.

## Parity with earlier work

| Ticket | What it gave | State at this commit | What the Factory does |
| --- | --- | --- | --- |
| MME-5239 | Claims, leases, heartbeats and recovery for saved tasks | In the code: `Sifrious\Molly\AgentBus\LocalAgentBus` and the claim columns of `molly_tasks` | Reads the claim columns. A task has one claim, so one worker per task. |
| MME-9527 | A read-only dashboard of molly-core runs, `molly-core serve` | In the code: `crates/molly-core/src/dashboard` | Reads the same run folders through `Sifrious\Molly\Actions\ReadLoopRuns::directories()`. It does not call the dashboard. |
| MME-9405 | One durable authority for workflows, Orbs and native operations | Not in the code. Saved tasks and molly-core runs keep separate records. | Shows the two origins as separate cards and joins nothing. |
| MME-9528 | A supervisor protocol with compact events | Not in the code. `docs/rust/dashboard.md` says there is no supervisor and no queue for molly-core runs. | Shows no supervisor, and no queue for molly-core runs. |
| MME-5788 | Saved conversations and the four tables as the domain records | In the code: `docs/reference/ai-ownership.md` names `src/Conversations` and `database/migrations` | Reads the tables. It does not read conversations. |

Gaps that follow from this:

- A saved task has no lease generation. Two claims of one task are told apart by `attempt_number` only.
- A molly-core run has no queue, no pull request record and no merge record.
- `molly-core run --loop` does not copy its loop document into the run folder. The journal keeps its digest in the `loop_bound` entry. The Factory reads `loop.json` only when the caller stored it in the run folder, and compares the digest.
- No record has a category.
- The liveness of a molly-core lease depends on a process ID, which only the reader can check. The reader saves the answer in the `loop_lease` record as `process_alive`.
