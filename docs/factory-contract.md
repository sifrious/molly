# The Factory read contract

The Factory is a board of the work Molly holds. It reads the records Molly already saves, and its projection writes none. A person can send approvals from its pages to the inbox, where the actions that already own them record them: see [Review candidates](#review-candidates). This page names each record, each field the board shows, and what the board shows when a record is missing.

The types are in `src/Factory`. `FactoryRecordKind` lists the records, `FactoryField` lists the fields with their sources, and `FactoryState` lists the states. `tests/Feature/FactoryContractTest.php` checks this page and those types against `tests/Fixtures/factory/contract.json`.

## Who decides what

The Factory decides nothing. It starts no worker, claims no task, renews no lease and resumes no run.

| Decision | Owner |
| --- | --- |
| Whether an approval of a saved task counts | `Sifrious\Molly\Actions\ReadDisplayStatus` with `Sifrious\Molly\Contracts\LifecycleLog` |
| The status of a saved task | `Sifrious\Molly\Actions\TransitionTask` with `Sifrious\Molly\Contracts\TaskTransition`, saved in `molly_tasks.status` |
| The claim, heartbeat and recovery of a saved task | `Sifrious\Molly\AgentBus\LocalAgentBus`, saved in `molly_tasks` |
| What happened to a saved task | `Sifrious\Molly\Actions\RecordLifecycleEvent`, saved in `molly_lifecycle_events` |
| Whether a run completed | `Sifrious\Molly\Actions\DecideRunCompletion` with `Sifrious\Molly\Verification\CompletionGate` |
| What a molly-core run did | `crates/molly-run/src/journal.rs`, saved in `journal.jsonl` |
| Which process may write a molly-core run | `crates/molly-run/src/durable.rs`, saved in `lease.json` |
| Which loop step runs next | `crates/molly-loop/src/facilitator.rs` |
| What a person decided in the inbox | `Sifrious\Molly\NeedsYou\Decisions`, saved in `decisions.jsonl` |
| Whether an approval sent from the Factory is recorded | `Sifrious\Molly\Actions\ApproveReviewCandidates`, which calls `ApproveTask` or `Decisions` |
| The approval of a molly-core run for landing | A person at a terminal with `molly-gate approve`, saved in `~/.molly/gate/decisions.jsonl` |
| Whether a start, retry or stop sent from the Factory is taken | `Sifrious\Molly\Actions\RequestTaskCommand`, which calls `LocalAgentBus::refuseUnclaimable()`, `QueueTask` or `StopTask` |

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
| `worker_setting` | `molly.agent_bus.lease_seconds`, `molly.agent_bus.worker_id`, `molly.memory.headroom_gb` and `queue.default` | One for the application | None | Read on each request |
| `worker_process` | `worker.json` or `orb-ORB_ID.json` in `.molly/worker` of the application, as `molly:worker status` reads it | The workspace and the name | None | Checked against the process table on each request |
| `gate_log` | The `approval` records of `decisions.jsonl` in `~/.molly/gate`, as `molly-gate approve` writes them | One for the account | `seq` | Read on each request. A log that fails a check gives no approval. |
| `queued_job` | A `StartSavedTask` row of the `jobs` table, when the default queue connection uses the `database` driver | `id` | `id` | Read on each request, the oldest 500. Another driver keeps no row Molly reads. |

A record that lacks a required field is refused with `FACTORY_RECORD_INVALID`. `FactoryRecordKind::required()` lists the required fields of each kind.

`FactoryRecords` holds the records of one projection as a set. A record that arrives twice is kept once. Of two versions of a row, the one with the later `updated_at` stays. The projection is a function of the set, so the order in which records arrive never changes it.

## The fields

Each field names its source for a saved task and for a molly-core run. "Unknown" means the board shows the word unknown. It never shows a guess.

| Field | Saved task | molly-core run | How many | When the record is missing |
| --- | --- | --- | --- | --- |
| `task_id` | `molly_tasks.id` | `id` of `task.json` | One | A run folder without `task.json` uses its folder name. |
| `title` | `nickname`, else the first 100 characters of the redacted `prompt` | `title` of `task.json` | One | The task ID is the title. |
| `ticket` | `molly_tasks.ticket` | The ticket of `handoff.json`, else the ticket key at the start of the task ID | Zero or one | The card shows the local task ID. |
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

- **Approval.** `awaiting`, `approved` or `rejected`. `Sifrious\Molly\Actions\ReadDisplayStatus` decides whether an approval counts: it is for the files as they were approved, so an approval of files that changed since is `awaiting`. A verified card that nobody approved stays `verified` with the approval `awaiting`. Approval is not delivery.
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

## The workers

`Sifrious\Molly\Factory\FactoryRoster` lists everything that holds work as a `FactoryWorker`. The name of a worker is what holds the work. The model and the provider are facts about a worker and never its name.

| Kind | Named by | Part of the capacity | Source |
| --- | --- | --- | --- |
| Queue worker | The workspace of its worker record | Yes | `worker_process`, and the `task` it claimed |
| Orb | `molly_orbs.id` | Yes, unless revoked | `orb`, and the `task` its reservation holds by `Sifrious\Molly\Models\Orb::holds()` |
| Claim outside the queue worker | `molly_tasks.worker_id` | No | `task` |
| molly-core process | `holder.node` and `holder.pid` of `lease.json` | No | `loop_lease` |

The capacity is the number of queue worker records plus the Orbs that are not revoked. Nothing sets a fixed crew size. With no Orb registered the roster shows one queue worker and says that more workers at once are not set up.

| State | When |
| --- | --- |
| `idle` | The process runs, or the Orb is healthy, and it holds no task. |
| `assigned` | It holds a claim or a lease that has not expired. |
| `starting` | It claimed a task whose run is not saved yet, an Orb is placed for an attempt that has not started, or a molly-core run has not frozen its base. |
| `recovering` | The last event of its task is `recovered`, or a molly-core lease of a later epoch last wrote `lease_recovered`, `reconciled` or `interrupted`. |
| `offline` | No worker record, a stale record, a revoked or unhealthy Orb, an expired lease, or a claim left on an ended task. |
| `unknown` | The worker record cannot be read, the Orb's health was not checked, or the claim has no lease time. |

A heartbeat is stale after the lease ends: `lease_expires_at` for a claim, which `LocalAgentBus` sets from `molly.agent_bus.lease_seconds`, and `renewed_at_ms` plus `ttl_ms` for a molly-core lease. An Orb has no stale threshold of its own, so its heartbeat is shown without one.

Every resource of a worker says where its value comes from: `configured` (a setting or an Orb's registration), `measured` (checked against the process table at this reading), `recorded` (written by the worker itself) or `unknown`. No record measures the memory of a worker, so memory is always `unknown`. The memory headroom of `molly.memory.headroom_gb` is shown as configured.

A worker links to the card it holds, and the card links to its worker. A worker that holds nothing keeps the card it last held. A worker ID that two tasks carry is one worker. On the board of one workspace, a card of another workspace is not named.

A queued card lists why the scheduler leaves it where it is:

- `write_scope`: another task runs in the same workspace, and Molly refuses a second run there with `WORKSPACE_BUSY`.
- `capacity`: no worker of the capacity runs, or every one holds a task.
- `preflight`: on a technically blocked card, the code and message of its `start_refused` event.

A question for a person is never a blocker. It makes the card `needs_you`.

## The loop steps and the evidence of a card

The page of a card reads more than the board does: the whole report of the latest run, the loop documents of the run folder, and the frozen evidence pack. `Sifrious\Molly\Factory\LoopSteps` and `Sifrious\Molly\Factory\FactoryEvidence` work both out. Neither reads a clock or estimates progress.

### The twelve steps

The steps are `hypothesis`, `evidence`, `statement`, `inventory`, `fix`, `system_check`, `plan_comparison`, `drafts`, `publish`, `monitor`, `compare` and `follow_up`. Their records are the entries of `loop.json`, which is the `{run, texts}` document that `molly-core run --loop` read. What the facilitator decided is in `loop-result.json`. The Factory never decides which step runs next. It shows the stored answer.

| State | When |
| --- | --- |
| `accepted` | The step handed over a record, and the stored facilitator answer names a later step or says the run finished. |
| `refused` | The stored answer names this step with the reason `refused`, or asks a person for what its record lacks. The missing fields are listed. |
| `returned` | A `need_context` or `challenge` entry cites the digest of its record, or a person answered a question the plan depends on. |
| `stale` | An earlier record changed or was sent back after this one, or `loop.json` no longer has the digest of the `loop_bound` journal entry. |
| `not_needed` | A `not_needed` entry skips the step, with its reason. |
| `stopped` | A `stopped` entry ends the step, with its cause. |
| `not_executed` | No entry names the step. |
| `handed_over` | The step handed over a record, and no stored answer says whether it was accepted. |

A saved task runs no loop, so its twelve steps are `not_executed` and the page says why. A stored answer whose `loop_sha256` is not the SHA-256 of `loop.json` is not used. The digest of a record is the SHA-256 of its JSON with sorted keys, as `crates/molly-loop/src/digest.rs` has it.

### The evidence

| Evidence | Saved task | molly-core run |
| --- | --- | --- |
| Checks that apply | `report.verification_outcomes`: the policy and state of each verifier, Tarpit among them | Whether the journal has an `intent` or a `result` of `verify`, `tarpit_baseline`, `tarpit_delta` and `route` |
| The seven Tarpit checks | `report.review.checks` A to G | `result.review.checks` of the `tarpit_delta` result |
| Clever measurements | `report.complexity_before` and `report.complexity_after` | The measurements of the `tarpit_baseline` and `tarpit_delta` results, when they hold any |
| Framework documents | Not recorded | `sources.framework` of the frozen pack: the package version of `composer.lock`, the documents revision and the manifest digest |
| Graph retrieval | Not recorded | The frozen pack: the status of the framework, application and work graphs and of each registered resource, the budget, each selected item by digest and revision, and each item left out with its reason |
| Reusable structures | Not recorded | The items of the pack whose kind names a reusable structure, a seam or scaffolding |
| Locked RED test | `test_lock` of `molly_tasks.source` with its `red_baseline` | The `test_locked`, `red_proven` and `red_not_proven` journal phases, and `test_contract` of `task.json` |
| GREEN verification | `report.verification`: the command, the exit status and the Pest counts | Each command of the `verify` result with its own exit status |
| Protected files | `report.protected_test` with its digest | `protected` of `task.json` with the digests of `test_contract` |
| Review findings | `report.review.findings` | `result.review.findings` of the `tarpit_delta` result |

A Tarpit check is shown as `passed`, `failed`, `skipped`, `refused`, `stale`, `missing` or `not_executed`. Only the recorded status `clean` is `passed`. A skipped or refused check, a check the record does not name and a review that did not run are each shown as what they are, and the seven counts are listed side by side and never added into a score. On a card with stale evidence every passed or failed check is `stale`, with what it was.

A Clever metric has a row with its value before, its value after and the difference. The unit is the one the metric names in its own name, such as `added_lines`. A metric that names none says "Not recorded". A probe that was skipped, and a side with no measurement, are shown as that. The limitations of each probe are listed below it.

The pack file is read only when the journal names it as `work/evidence-pack-e<epoch>.v2.json`, it is a regular file inside the run folder, and its bytes have the SHA-256 the `evidence_pack_frozen` entry recorded. A changed file is `stale` and none of its items are shown. Any other name is refused and never opened.

Everything a run wrote passes through `Sifrious\Molly\Redaction\SecretRedactor` with the `.env` of the workspace. When that file exists and cannot be read, the page shows no event, no step and no evidence of the card.

## Review candidates

A card whose change waits for a person has a `review`. The projection works it out from the records, so it is the same on every reading of the same records.

| Field of `review` | A saved task | A molly-core run |
| --- | --- | --- |
| `candidate` | `task:ID:RUNS`, the key of the inbox item, so a new attempt is a new candidate | `run:ID` while the inbox asks about the run, else null |
| `runId`, `attempt`, `revision` | The latest run, `attempt_number`, the `base_sha` of the run | The run folder, the highest attempt of the journal, the base of `base_frozen` |
| `digest` | `files_digest`: `DigestTaskFiles` of the task's files and test as they are now, which `ApproveTask` records | `diff_sha256` of the `verify` entry: the change the checks ran against |
| `diffDigest` | `report.diff.id` when the diff was captured | The same `diff_sha256` |
| `scope` | `paths` and `test_path` | `authorized_files` of `task.json` |
| `authority` | `web`, or `unavailable` when the files cannot be read | `web` for `REVIEW_REQUIRED` while the inbox lists the run, else `terminal`, as for `PASS` and for a run that waits for consent |
| `gate` | None | The `molly-gate approve` and `molly-gate check` commands, and the latest `approval` record of the gate log that names the run |

A saved task has a candidate while it is `verified` and its approval is `awaiting`. A molly-core run has one while its verdict is `REVIEW_REQUIRED`, no decision is saved, and its `run.json` names a verdict the inbox lists, because `Sifrious\Molly\Actions\ReadLoopRuns::unsettled()` lists runs by `run.json`. Only older run folders have that file, so `ReadFactoryRecords` keeps its verdict in the `loop_task` record as `inbox_verdict`. A passing run, and a run the inbox does not list, are approved for landing by a person at a terminal. The Factory shows the command with `<task.json>` and `<evidence>` in place of the task file and the evidence folder, which no record of the run folder names.

`ReadFactoryRecords` reads `files_digest` only for a task whose display status is `awaiting_approval`, and the `gate_log` record from `~/.molly/gate` of the account, or from `molly.gate.home`. The log is checked as `crates/molly-gate/src/log.rs` checks it: a folder only its owner can enter, files that are not links, are not shared and only their owner can write, the chain of `prev` hashes from the first line, `seq` in order, `at_ms` never going back, no cut-off line, and a `head` that names the last line. A log that fails gives no approval, and the board shows `gate_log_unverified`. The Factory does not check that a line is byte for byte what molly-gate writes. `molly-gate audit` does.

`POST /molly/needs-you/approvals` takes a `request` ID and up to 50 `items`, each with the `candidate`, the `run`, the `digest` and the `workspace` the person read. `Sifrious\Molly\Actions\ApproveReviewCandidates` reads the board once, then decides each item on its own, under a lock for that candidate:

| `outcome` | When |
| --- | --- |
| `accepted` | `ApproveTask` recorded `approval_resolved` with the digest, or `Decisions` recorded `accepted` for the run |
| `already_accepted` | The same digest was approved before, or the run was accepted before. Nothing new is recorded. |
| `stale` | `CANDIDATE_REPLACED`: another run is the latest. `DIGEST_CHANGED` or `APPROVAL_DIGEST_STALE`: the files or the change have another digest now. |
| `refused` | `WORKSPACE_MISMATCH`, `WEB_AUTHORITY_UNAVAILABLE`, `ALREADY_DECIDED`, `VERIFICATION_NOT_EXECUTED`, `NOT_IN_INBOX`, `FILE_UNREADABLE` or `DECISION_BUSY` |

The answer repeats the `request` ID. A second request for a candidate that was approved answers `already_accepted`, so a double click or a retry records one approval. The route sits behind `LocalUi` and the CSRF check of the `web` middleware. It takes no choice: rejecting, sending back and answering stay on the page of the inbox item.

## Commands and prerequisites

The page of a saved task lists four commands. Each is on only when the action that runs it would take it, and each one that is off says why.

| Command | On when | Runs |
| --- | --- | --- |
| `start` | `TaskTransition::Start` allows the status, no test waits for a lock, `ReadTaskAttempts` leaves an attempt, and `QueueTask::assertAvailable()` passes | `QueueTask` |
| `retry` | `TaskTransition::Retry` allows the status, an attempt is left, and the queue can run tasks | `QueueTask` |
| `stop` | The task is `pending` or `running` and no stop was requested | `StopTask` |
| `resume` | Never. Molly has no resume for a saved task. The next worker that starts recovers a task whose worker is gone. | None |

The Factory posts a command to the route of the task page, `POST /molly/tasks/{task}/start`, `retry` or `stop`, with `Accept: application/json` and the `expected_status` it showed. `RequestTaskCommand` refuses with `TASK_STATUS_CHANGED` when the status is another one now, as after a command in a terminal. Before a start or a retry it asks `LocalAgentBus::refuseUnclaimable()`, which refuses `TASK_NOT_PENDING`, `TASK_NOT_RETRYABLE` or an attempt refusal such as `ATTEMPT_LIMIT_REACHED` without changing anything. The answer is `accepted`, `already_requested` (the unique job of `StartSavedTask` is still queued, or a stop was requested) or `refused` with its code. It is never the outcome of a run: the page says it waits for the worker until the board reads another state, cursor or run for the card. The task page without JSON works as before.

Why a card cannot go on is a technical blocker with a kind. A question for a person is never one: it makes the card `needs_you`.

| Kind | Source |
| --- | --- |
| `capacity` | No worker of the capacity runs, or every one holds a task |
| `write_scope` | Another task runs in the same workspace |
| `queue` | `QueueTask::assertAvailable()` refuses the queue connection, so start and retry are off |
| `attempts` | `ReadTaskAttempts` refuses another attempt |
| `sandbox`, `model`, `package`, `lease`, `resources`, `preflight` | The code of the latest `start_refused` event: `SANDBOX_*`, `MODEL_*` or `PROVIDER*`, `PACKAGE_*`, `WORKSPACE_BUSY` or a lease code, `MEMORY_*` or `MODEL_MEMORY_INSUFFICIENT`, and any other code |

Molly records no dependency between saved tasks, so no card has a dependency blocker. A Linear blocker never blocks a claim.

A saved task shows where a start or a retry of it waits. With a `database` queue connection, the `queued_job` records give its place among the `StartSavedTask` jobs of its queue, oldest first, and whether a worker reserved it. With another driver the order is unknown, and the page says so. A pending task with no job waits for no worker: nobody asked to start it.

## Delivery

The page of a card lists five steps. A step is on record only when a receipt of that step is.

| Step | Receipt |
| --- | --- |
| `verified` | A `verification_receipt` artifact while the card is `verified` or `delivered`. A stale receipt does not count. |
| `approved` | The approval is `approved`, with the `approved_files` digest, or the gate log holds an approval of the run |
| `pull_request` | A `pull_request_opened` event |
| `merge` | A `merged` event |
| `deploy` | Never. Molly records no deploy. |

Nothing on the Factory runs git, opens a pull request or merges.

## Live updates

An open Factory page keeps its board up to date by polling the local server. Nothing else carries the updates: no broker, no socket and no queue. The requests are `GET`, behind the same `LocalUi` check as every other page, and they change no record. Molly runs the same whether a page is open or not.

`Sifrious\Molly\Actions\ReadFactory::handle()` gives every board a `revision`, and every card a `rev`, the first 16 characters of the SHA-256 of the card as the page shows it.

| Field of `revision` | What it is |
| --- | --- |
| `schema` | The form of the board. `ReadFactory::SCHEMA` is 2. |
| `instance` | The first 16 characters of the SHA-256 of the database, the run folders and the Molly home the server reads. |
| `sequence` | The highest lifecycle `sequence` the reading has. |
| `digest` | The SHA-256 of everything the board shows, apart from the moment it was read. A lease that expires changes it although no record changed. |
| `observedAt` | The moment of the reading, in milliseconds. |
| `cursor` | `schema.instance.sequence.digest`, which the page sends back. |

`FactoryController` adds `build`, the version of the built page files in `resources/dist`, to the page and to each answer. A page sends its `build` back. When it is another one, the controller answers `reset` with `build_changed` and reads no board, as Inertia does for its own requests.

`GET /molly/factory/live` with the `workspace` and `show` of the page, the `cursor` and `build` it holds, and `held`, the revisions of its cards, answers with one `status`:

| `status` | When | What the page does |
| --- | --- | --- |
| `snapshot` | No cursor was sent. | Shows the board in `board`. A snapshot is the authority, even when it is older than the board the page holds. |
| `unchanged` | The digest is the one in the cursor. | Keeps its board and notes the time of the answer. |
| `changes` | The board changed. Each card whose revision the page named in `held` is sent as `{id, rev, held: true}`, every other card in full, and `base` is the cursor the page sent. | Puts each held card back by ID and revision. A held card it does not have, a `base` that is not its cursor, or an `observedAt` older than its own makes it read a snapshot. |
| `reset` | The cursor is not one (`cursor_invalid`), it names other records (`instance_changed`) or a `sequence` this reading does not have (`cursor_ahead`), or the page holds another schema (`schema_changed`) or other page files (`build_changed`). | Reads a snapshot. For `schema_changed` and `build_changed` it stops and asks for a reload of the page, because only the new page files can show the new board. |

`GET /molly/factory/tasks/{task}/live` with the `cursor` of a card page answers `unchanged`, `reset`, or `snapshot` with the whole card. A card that left the board is 404.

The page, `resources/js/factory-live.js`, keeps these limits:

| Limit | Value |
| --- | --- |
| Interval between two requests while the tab is visible | 5 seconds |
| Requests out at once | 1. A request out when the page reads again is not repeated. |
| Timeout of one request | 10 seconds, then it is cancelled and counts as a failure |
| Wait after failures in a row | 10, 20, 40, then 60 seconds. The next request after a failure reads a snapshot. |
| No answer before the page says it may be out of date | 20 seconds |
| Hidden tab | No request. When the tab is shown again, the page reads a snapshot at once. |
| Offline browser | No request. When the browser is back online, the page reads a snapshot at once. |
| Cards of one state on the board | 24, or every card of the state named by `show` |
| Held revisions read from one request | 500. A page that names more is sent every card in full. |
| Saved events on the page of a card | The newest 200, with the total in `eventsTotal` |

An answer that arrives after the page sent a newer request, or after it switched to another workspace, is dropped. An answer for another workspace than the page shows makes it read a snapshot. Keyboard focus returns to the same link when its card moves, and the element in view keeps its place on the screen.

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
- A saved task records no evidence pack, so its framework documents and graph retrieval are shown as not recorded.
- `molly-core loop next` is not called. A run folder without `loop-result.json` shows its records as handed over, and no step as accepted.
- No record measures the memory a worker uses.
- The liveness of a molly-core lease depends on a process ID, which only the reader can check. The reader saves the answer in the `loop_lease` record as `process_alive`.
