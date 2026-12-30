# Tasks

A task is a saved request: what should change, which Pest test proves it, and which files the agent may edit. A run records either a code-changing attempt or a seam verification request. This page covers creating, starting, inspecting, retrying, and stopping tasks from Artisan.

## Create a task

```bash
php artisan molly:create
```

Molly asks for the request, an optional nickname, the required Pest test, and the other files it may change. The same task from a script:

```bash
php artisan molly:create \
  'Add GET /ready returning exactly {"ready":true}. Preserve existing routes.' \
  --name=ready-check \
  --test=tests/Feature/ReadyTest.php \
  --file=routes/web.php \
  --json --no-interaction
```

Creating a task saves it and nothing else. The model is not called and no file changes.

`--ticket=MME-123` links the task to a Linear ticket. `molly:create`, `molly:story`, `molly:import`, the create form, the task form of a plan, and the MCP tool accept it. Molly refuses anything that is not a ticket id with `TICKET_INVALID` and never reads one from the prompt. When the task passes verification, Molly tells the hub; see [Ticket passes](#ticket-passes).

The test must already exist. Molly records its digest and protects it from the agent for the life of the task. If you want the agent to write the test, see [Write the test first](tutorials.md#write-the-test-first).

### File scope

Molly accepts paths under `app/`, `routes/`, `resources/`, and `tests/`. By default a task may name up to eight writable files, each up to 64 KB, and the protected test does not count toward that limit. Hidden paths, symlinks, directories, and paths that leave the workspace are rejected. `--workspace=PATH` points the task at another checkout; the default is the application itself.

## Start from a story

`molly:story` turns a plain-English story into a test-authoring task:

```bash
php artisan molly:story 'Guests see "Hello stranger". Signed-in users see "Hello world".' \
  --test=tests/Feature/HelloTest.php
```

The configured model returns three things, and Molly saves each on the task:

- Numbered acceptance criteria, in `source.acceptance`.
- The application files the implementation will create or change, in `source.scope.files`. Molly checks each path with the [file scope](#file-scope) rules and keeps the ones that pass. A path it drops, such as `config/app.php`, a migration, or the test itself, is listed in `source.scope.rejected` with the reason. The authoring run cannot write these files; it writes only the test.

  Molly reads the `livewire/livewire` version from `composer.lock`, or from `vendor/composer/installed.json`, and tells the model where that version looks for components: `App\Http\Livewire` in `app/Http/Livewire` for Livewire 2, and `App\Livewire` in `app/Livewire` for Livewire 3 and 4, with views in `resources/views/livewire`. Without Livewire, it uses the Livewire 3 and 4 layout. A component class the model puts in the other layout moves to the installed one, and each component class brings the view Livewire renders for it, such as `resources/views/livewire/user-table.blade.php` for `app/Livewire/UserTable.php`, within the file limit. Both changes are listed in `source.scope.adjusted` with a `LIVEWIRE_LAYOUT` or `LIVEWIRE_VIEW` reason, and `molly:story` prints them. The test-authoring run and the implementation run get the same layout in the model input as `livewire`.
- The Composer packages the behavior needs, in `source.scope.required_packages`. Molly compares each name with the `require` list in `composer.json` and with `composer.lock`, and marks it `required`, `dev_only`, `transitive`, or `missing`.

The command prints the criteria, the files, and three commands. Run them as printed:

```bash
php artisan molly:start TASK
php artisan molly:lock-test TASK --approve
php artisan molly:start TASK
```

The first run writes the test. When it finishes, Molly runs the test and checks why it fails. The check is saved on the run as `report.authored_test`, and `molly:start` and `molly:task` print it with the next command:

| Classification | What Molly prints next |
| --- | --- |
| `missing_behavior` | The tests fail because the behavior is not built yet. Review the test, then run `php artisan molly:lock-test TASK --approve`. |
| `bootstrap_error` | Some tests cannot run. Molly names each cause, such as `database_not_migrated`, lists the affected tests, and prints `php artisan molly:retry TASK`. The retry sends the model Molly's guidance for that cause. |
| `already_passing` | The test passed before any implementation, so it proves nothing. Molly still prints the lock command, and the implementation run then refuses with `RED_BASELINE_INVALID`. Edit the test so it asserts the new behavior, then lock it again. |

For example, a test that creates a user in a fresh Laravel app fails with `no such table: users` when neither the test file nor `tests/Pest.php` applies `RefreshDatabase`. That is `database_not_migrated`, not missing behavior, and the retry asks the model to add `uses(RefreshDatabase::class);` to the test file. The authoring run also gives the model `tests/Pest.php` to read, so it can see which `TestCase` and traits apply to every test. See [Troubleshooting](troubleshooting.md#the-authored-test-cannot-run) for each cause.

Molly's instructions to the model are general Laravel guidance and name no application's components, text, or actions. The story step asks for the negative cases a protected behavior needs, and the authoring run tests them even when a criterion leaves them out:

- Signing in: valid credentials sign the user in, and invalid credentials are rejected with an error and leave the visitor a guest. The test uses the routes the task names, or Laravel's `/login` and `/logout`.
- Signing out: the user is a guest afterwards, and the protected action refuses them again.
- Protected actions: a guest who calls the action or its endpoint directly is refused with one exact outcome, `assertForbidden()` for an action or a redirect to the sign-in page for a page behind the auth middleware. Criteria and tests never accept either outcome, and a hidden control does not count as a refusal.
- Changed state: the value before and after the action, after a fresh request when the change is kept, and what another user sees when the state belongs to one user.
- Specific assertions: rendered text, a labelled value, or a component property. Molly rejects an authored test whose `assertSee()`, `assertSeeText()`, `assertDontSee()`, or `assertDontSeeText()` checks one character, such as `assertSee('1')`, with `TEST_AUTHORING_INVALID`, because such a check passes or fails on almost any page.

The test never registers components, defines routes, or creates tables; it exercises the application.

Read the test before the second command. `molly:lock-test --approve` locks the test, allows the implementation to change the derived files, prints them, and records the RED baseline. Pass `--file` to replace the derived files with your own. The last command runs the implementation against the locked test.

When a package is not in `require`, `molly:story` prints a command such as `composer require livewire/livewire`. Run it before the implementation run, which cannot add packages. Molly never runs Composer for you. Molly depends on `livewire/livewire`, so when Molly is installed with `--dev`, Livewire is present during development but shows as `dev_only`: your application does not declare it, and a production install leaves it out.

When the model names no usable file, `molly:story` fails with `SCOPE_EMPTY` and saves no task. See [Troubleshooting](troubleshooting.md#the-story-has-no-implementation-files).

## Start a task

```bash
php artisan molly:start ready-check
```

The run happens in your terminal: the model proposes a change, Molly applies it, runs the test, reviews the diff, and records the result. The command prints the run ID and exits `0` when the run completed, `1` otherwise, and `130` or `143` when Ctrl-C or `SIGTERM` stopped it (see [Stop a task](#stop-a-task)). No queue worker is needed for Artisan.

Molly refuses to start a second run in the same workspace while one is active (`WORKSPACE_BUSY`), and refuses to start a task that already completed. To run the task on a registered local Orb, with that Orb's model, add `--orb=NAME`; [Execution targets](execution-targets.md#local-orbs) covers Orbs.

You do not need a clean working tree. A run writes only the task's selected files. Other edits, staged changes, and untracked files stay exactly as they were, and Molly never stages or commits. When a write fails partway, Molly restores the selected files it had written, with their original contents and file modes.

## Inspect tasks and runs

```bash
php artisan molly:tasks
php artisan molly:task ready-check
php artisan molly:show RUN_ID --verbose
php artisan molly:receipt RUN_ID
```

`molly:tasks` lists the newest tasks. `molly:task` shows one task, its display status (for example `awaiting_approval` after a completed run), any recorded pull request, and every attempt. `molly:show` reads a run's evidence, and `molly:receipt` reads its verification receipts. Reading never calls the model.

### Task and run identity

Every task and run in one checkout carries the same `project_id`, `workspace_id`, `repository_id`, and `checkout_id`. Molly creates these UUIDs the first time it binds the checkout, stores them in `.molly/identity.json`, and reads them back on every later command. When the checkout is a registered project, `project_id` is the ID from `.molly/project.json` and `molly:projects`. `base_sha` records the Git HEAD when the task was created; on a run it records the HEAD when that run started.

Molly never rewrites the IDs of saved rows. Tasks created before this file existed keep the IDs they were given. A damaged `.molly/identity.json` stops task creation with `WORKSPACE_IDENTITY_INVALID` instead of minting new IDs.

`molly:inspect` follows the links between a task, its runs, and the saved conversations:

```bash
php artisan molly:inspect ready-check
php artisan molly:inspect --run=RUN_ID
```

## Retry a failed task

```bash
php artisan molly:retry ready-check
```

A retry creates another run and keeps the earlier one. Before the run, Molly puts the task's files and its Pest test back as they were when the task was saved, or, after `molly:lock-test`, as they were when the test was locked. Edits a failed attempt left behind do not carry over, and a locked test stays the file you approved. Molly sends the model a bounded summary of the previous failure. A task may make three code-changing attempts in its current scope by default, counted across starts and retries; the limit is `molly.max_attempts`. Before the first approved test lock, test-authoring runs use that scope's budget. After the lock, only code-changing runs after that boundary count; re-locking does not reset the budget. A saved run spends a slot even if it fails, stops, or produces no patch. Seam verification runs (including the `implementation` scope check) remain visible in the run history but spend neither this budget nor the repeated-failure budget. See [Seam verification](seams.md) for the independent step limit. Each failed run also records `failure_fingerprint`, a digest of the failing verifiers, error code, failing test names, and blocking Tarpit codes. Message wording is left out, so a reworded failure keeps its fingerprint. When the latest fingerprint has failed `molly.repair.per_failure` times (3 by default), Molly refuses another attempt with `REPAIR_BUDGET_EXHAUSTED`. A test-authoring run whose test cannot run is fingerprinted by the causes of its authored test check alone, so a model that renames tests but keeps the same mistake reaches the budget too. The message then names the cause and tells you to edit the test and lock it. Molly never retries on its own.

Read the failed run before retrying. If the failure is in the test itself, fix the test in a new task rather than weakening it.

## Stop a task

```bash
php artisan molly:stop ready-check
```

A pending task stops immediately. A running task is asked to stop at its next step, and Molly records the request. Applied edits may already be in the working tree, so check `git status` afterward. A stopped task can be retried.

To stop a run in your own terminal, press Ctrl-C while `molly:start` or `molly:retry` runs. Sending `SIGTERM` to the command does the same. Molly records the stop request, as `molly:stop` does, and sends `SIGTERM` to the processes the run started, such as Pest and the parallel checks. The run ends at its next step as `stopped`, its report gets a `stop_reason` that names the signal, the task becomes `stopped`, and the command exits with `130` for Ctrl-C or `143` for `SIGTERM`. With `--json`, the command still prints the run document. A model request already waiting for an answer finishes or reaches `molly.timeout` first, and Molly then stops before it applies any change. A signal that arrives before the task is claimed leaves the task unchanged. `SIGKILL` cannot be handled; see [Recovery after a crash](#recovery-after-a-crash). `molly:run` does not handle any of these signals: its run is ended later, as [a killed `molly:run`](#a-killed-mollyrun).

## Name a task

```bash
php artisan molly:name TASK_UUID ready-check
php artisan molly:name old-name new-name
```

A nickname starts with a letter and uses lowercase letters, digits, and hyphens. Renaming keeps the UUID and the run history.

## Ask what to do next

```bash
php artisan molly:advice ready-check
```

Advice reads the saved state, the attempt limit, and the repair budget, and tells you which action is allowed: start, inspect, retry, stop, or done. It never performs the action. [Task advice](task-advice.md) covers the optional Jev suggestion.

## Approve, then record the pull request

After a run completes, the task waits for a person:

```bash
php artisan molly:approve ready-check --approve
php artisan molly:pr-body ready-check
```

`molly:approve` records that you reviewed the change. `molly:pr-body` then prints a pull request description built from the evidence. Molly does not open or merge pull requests. When a person does, record it:

```bash
php artisan molly:pr-opened ready-check --url https://github.com/OWNER/REPO/pull/123 --approve
php artisan molly:merged ready-check --sha MERGE_SHA --approve
```

`molly:approve` approves the files as they are at that moment, including edits someone made after the run. Molly saves the approval in its database with a digest of the files the task may change and the task's Pest test. The latest attempt must have completed, or the command refuses with `APPROVAL_NOT_REQUESTED`.

When one of those files changes before you record the pull request, the task goes back to `awaiting_approval`, and `molly:pr-body` and `molly:pr-opened` refuse. Review the change and run `molly:approve` again. Once the pull request is recorded, later edits leave the approval in place. Another attempt of the task needs a new approval when it completes.

Three things an approval does not cover:

- The digest is for the task's files. Molly does not open the pull request, so it cannot see that you committed other files along with them.
- `molly:approve --approve` does not check who runs it. A program with access to your shell can run it, so an approval shows that the command ran for those files. It does not prove that a person read the diff.
- A program that can write to the application's database can write an approval.

An approval from a version of Molly that did not save the digest no longer counts. The task shows `awaiting_approval`, so run `molly:approve` again if you still need to record its pull request. A pull request that is already recorded stays recorded, and you can still record its merge.

## Task states

| State | Meaning |
| --- | --- |
| `pending` | Saved and ready to start. |
| `running` | An attempt is in progress. |
| `completed` | The required checks passed. Review the diff before committing. |
| `failed` | The attempt ended without the evidence needed to complete. |
| `stopped` | Work stopped before completion. |

When `molly:start` or `molly:retry` is refused before an attempt begins, for example with `GIT_MISSING`, `SANDBOX_UNAVAILABLE`, `RED_BASELINE_MISSING`, `WORKSPACE_BUSY`, or `PROTECTED_TEST_MISSING`, no run is saved. The task keeps its state and attempt count, and `.molly/lifecycle.jsonl` gets one `start_refused` event with the code and message when that file already exists. The state, input, Git, and sandbox checks run before Molly takes the task lock, so those refusals never create `.molly/`. `WORKSPACE_BUSY`, `BASELINE_MISSING` and `BASELINE_INVALID` come after the claim, which is then written back exactly as it was. `BASELINE_INVALID` names a file that Molly may not restore and the reason, for example that its directory is a symbolic link now. No file was changed then, so put the directory back first. Fix the cause and run the same command again. A failure after the run is saved still marks the task `failed`.

### Event history

Molly records the history of a task as events, such as `created`, `agent_started`, `verification_finished`, `stopped`, and `merged`. Each one is a row of `molly_lifecycle_events`. An event that records a change of the task is saved in the same database transaction as that change, so a crash leaves both or neither. Once the event is saved, Molly appends it to `.molly/lifecycle.jsonl` in the workspace, which other programs such as Bloom read.

When Molly cannot write that file, the command ends with `LIFECYCLE_UNWRITABLE`. The change and its event are saved all the same: `molly:task` shows them, and the next event Molly records in that workspace also writes the missing lines. In the same way, deleting `.molly/lifecycle.jsonl` does not clear the history. The next event writes the saved events to a new file. Events that an earlier version of Molly recorded are only in the file, so keep it when you upgrade.

Any program that can write in the workspace can write that file, so Molly takes no decision from it. A line added by hand shows up in the history of the task, before the events Molly saved, and changes neither the display status nor what a command allows. A changed line has no effect: Molly shows the event as it was saved.

When the first event of an attempt cannot be written, the run and its task end as `failed` with that error, and the model is not asked. Make the file writable, then run `molly:retry`.

### Ticket passes

Molly records `verification_finished` only when an attempt ends `completed`, which means every required check passed. For a task with a Linear ticket, Molly then tells the needs-you hub once, so its Activity view can show "Passed verification" for that ticket. Nothing else Molly records, and no change in Linear, says that.

The hub is off until it has an address and a token; see [Ticket passes to the hub](reference/configuration.md#ticket-passes-to-the-hub). With the hub set up, Molly saves the pass as a row of `molly_ticket_passes` in the same transaction as the event, and sends `POST /api/v1/ticket-passes` with the event's `event_id` and `occurred_at` after the transaction commits. A pass that Molly recorded while the hub was off is never sent.

| Hub answer | What Molly does |
| --- | --- |
| `201` or `200` | Marks the pass `sent`. |
| `404` or `422` | Marks the pass `refused`, logs a warning with the ticket and the event id, and never sends it again. |
| `401`, `403`, `503`, another status, a timeout, or no connection | Keeps the pass, logs a warning, and waits `molly.hub.retry_seconds` before any pass is tried again. |

The request has a timeout of `molly.hub.timeout` seconds, and the task's own result never depends on it: a slow or missing hub costs at most one timeout per pass. The next event Molly records sends the passes that waited long enough. `php artisan molly:ticket-passes` sends every waiting pass at once. The log never contains the token.

### Recovery after a crash

A process that is killed, for example with `kill -9`, or that dies with its host cannot record anything, so its task and run stay `running`. Molly recovers such a task in two cases:

- Its lease expired. A live run renews the lease at every step, for longer than the slowest step (`molly.timeout` or `molly.test_timeout`, plus 30 seconds).
- The claim came from a process on this host, and no process holds the task's lock in `.molly/`. A live run holds that lock for its whole attempt, so a free lock means the process exited. Molly checks this when `molly:start` or `molly:retry` takes the lock. A worker ID set in `molly.agent_bus.worker_id` does not name a host, so those claims wait for the lease.

The parallel checks of a killed run do not keep running. Each `molly:check` process starts a shell that looks every second for the command that started the check. When that command is gone, the shell sends `SIGKILL` to the process group of the check, which holds the check, the shell, and Pest. This takes about one second, and the check saves no result.

`molly:start` and `molly:retry` recover the task they were asked to run. `molly:worker start` and `molly:worker restart` check every running task before they launch the queue worker, so after a host restart, starting the worker settles what the old one left behind. See [Queue worker](reference/commands.md#queue-worker).

Recovery marks the task `failed` and retryable, or `stopped` when a stop had been requested, and clears the claim. Each run the dead process left `running` gets the same status, an `error` that starts with `RUN_ABANDONED:` and names the worker, and a `recovery` entry with the `reason` (`lease_expired` or `worker_exited`), `worker_id`, and `recovered_at`. The run keeps the evidence it had saved, and an Orb the task held is free for its next task. When `.molly/lifecycle.jsonl` exists, the recovery appends a `failed` or `stopped` event with the same `reason`, the old `worker_id`, and the recovered run IDs, so `molly:task` and MCP `molly_task` show the recovered status too.

A lease can also expire while its worker is still alive, for example on a Mac that slept. That worker ends its run at its next step, and the run then has the worker's own status, error, and evidence, without the `RUN_ABANDONED` error and the `recovery` entry. The task keeps the status the recovery gave it, and the event keeps the reason.

After a crash, run `php artisan molly:retry TASK`. The retry recovers the task, then starts a new attempt from the recorded baseline. When the retry is then refused, for example with `SANDBOX_UNAVAILABLE`, the task stays `failed` and retryable, not `running`. `molly:start` recovers it too, then refuses with `TASK_NOT_PENDING`. Nothing runs the task again on its own. A queued start job that a killed worker had reserved is delivered again after the queue's `retry_after`, and Laravel fails it with `MaxAttemptsExceededException` because Molly's jobs allow one attempt.

`molly:task` also shows a display status that folds in approvals and pull requests: `awaiting_approval`, `approved`, `handed_off`, and `merged`. Molly works it out from the events in its database each time, and for a task that waits for a pull request it also reads the approved files. A task without saved events shows the status of the task itself: `awaiting_approval` when it completed, or `approved` or `merged` when its pull request or merge is recorded. The web pages, the journal, and MCP show the same display status.

## One-off runs

To make a change without saving a reusable task:

```bash
php artisan molly:run 'Rename the greeting method.' \
  --test=tests/Feature/GreetingTest.php \
  --file=app/Greeting.php
```

The run saves a report but cannot be retried or stopped later.

### A killed `molly:run`

A `molly:run` has no task, so it has no claim and no lease. When its process is killed, its run stays `running` until one of these happens:

- Somebody looks at the run, with `molly:show`, `molly:inspect run:RUN_ID`, MCP `molly_task` with `show_run`, or the run page.
- The next run starts in the same checkout, with `molly:run`, `molly:start`, or `molly:retry`.

Molly then ends the run as `failed`, with an `error` that starts with `RUN_INTERRUPTED:`. The run keeps the evidence it had saved and gets its conversation.

Molly ends the run only when it is certain that nothing works on it. A run holds `.molly/run.lock` for its whole time, and a check it started holds `.molly/checks.lock` until the check ends, even when the run is gone. Looking never waits for these locks: while one of them is held, or when one of them does not exist, the run stays as it is.

The run must also belong to the checkout at its saved path, by the checkout ID in `.molly/identity.json`. A run of a checkout that was removed stays `running`. Local locks say nothing about another machine, so do not share one Molly database between two machines that have the same checkout, copied with its `.molly/` folder, at the same path.

## Next

- [Verification](verification.md)
- [Task advice](task-advice.md)
- [Tutorials](tutorials.md)
- [Commands](reference/commands.md)
