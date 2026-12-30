# Web interface

Molly has a small browser interface for reading tasks, runs, plans, and the project graph, and for creating and starting tasks. It is off by default, local-only, and has no login. Do not expose it beyond your machine.

## Enable it

Add to `.env`:

```dotenv
APP_ENV=local
MOLLY_UI_ENABLED=true
```

Clear the configuration cache and serve the application:

```bash
php artisan config:clear
php artisan serve --host=127.0.0.1 --port=8000
```

Open `http://127.0.0.1:8000/molly`. The route prefix is `molly.ui.prefix` in `config/molly.php`.

`--port=8000` tells `serve` to use only port 8000. If another program holds it, `serve` prints `Failed to listen on 127.0.0.1:8000 (reason: Address already in use)` and exits with status 1. Leave out `--port` and `serve` moves to the next free port and prints the address it chose. Molly itself opens no port; see [The port is already in use](troubleshooting.md#the-port-is-already-in-use).

Molly accepts requests only in the `local` and `testing` environments and only from `localhost`, `127.0.0.1`, or `[::1]`. A custom development domain, a tunnel, or a remote client gets a 403.

## The pages

| Page | What it shows |
| --- | --- |
| `/molly/needs-you` | Everything that waits for a person, and the decisions already made. See [Needs you](#needs-you). |
| `/molly/needs-you/{kind}/{id}` | One item with the request, the change, what the checks said, and the action that resolves it. |
| `POST /molly/needs-you/approvals` | Approve the review candidates a person chose on the Factory, each read again and answered on its own. See [Review on the Factory](#review-on-the-factory). |
| `/molly` | The latest 100 tasks with status, the model that writes them, attempts and created time. Select a status to filter by it. |
| `/molly/status` | What Molly works on now and the step it reached, which models write changes on this machine, the results and the event log of the latest 25 runs, and the health checks. |
| `/molly/factory` | Every saved task and molly-core run as a card, in the lanes Queued, Executing, Needs you and Verified, with Failed, Technically blocked, Interrupted, Delivered, Stale evidence and Unknown below them. See [Factory](#factory). |
| `/molly/factory/tasks/{task}` | One card: its task, run, attempt, workspace, worker lease, approval, delivery receipts, evidence by digest and saved events. |
| `/molly/factory/live` | The board as JSON for an open Factory page: a snapshot, or what changed since the cursor the page sends. See [Live updates](factory-contract.md#live-updates). |
| `/molly/factory/tasks/{task}/live` | One card as JSON for its open page: unchanged, or a new snapshot. |
| `/molly/readiness` | Doctor checks for the workspace in the `workspace` query. Unknown is not a pass. Refresh does not install a model or start a task. |
| `/molly/tasks/{task}` | One task: status, display status, workspace, protected test, Linear ticket when it has one, nickname form, prompt, selected files, journal links, start, retry, and stop forms, the advice button, and every attempt. |
| `/molly/runs/{run}` | One run: a summary of Pest, Tarpit, and Clever, then the full Tarpit table, measurements before and after, Pest output, changed files, and receipts. |
| `/molly/tasks/create` | The same form as `molly:create`. |
| `/molly/plans` and `/molly/plans/{plan}` | Saved plans, the guided questions, and the Jev suggestion when one was requested. |
| `/molly/graph` | The project graph for a workspace, with one lane for each task: what it may change, its attempts, their checks, and what blocked it or came out. The tables below list every record. |
| `/molly/phone` | Each component beside its phone twin. See [Phone components](phone-components.md). |
| `/molly/screens` | The screens captured by `molly:screens` for the workspace in the `workspace` query: how many routes were captured and views rendered, what failed, was not reached or was excluded, and a thumbnail for each route. Filter by text, status, kind, state, persona and viewport. Without a catalogue, the page prints the command that creates one. |
| `/molly/screens/{slug}` | One route or Blade view. A route shows its captures for each state and viewport, the details of the selected capture, and the screens it links to and from. A view shows its source file and the screens that rendered it. |
| `/molly/guide` | The bundled planning guide and its sources. |
| `/molly/tickets/upcoming` | Every open ticket in a Linear project, grouped by epic: what is in progress, what is ready, what is blocked and by which ticket. The tasks page links here when a project snapshot exists. |
| `/molly/tickets` | The Linear ticket map as a tracker: counts by state, the critical path, and tickets grouped into Ready, Waiting, Blocked, In progress and Done. Dense shows one line per ticket; Detail adds why each ticket is in its state. |
| `/molly/tickets/milestones` | The same map in milestone lanes, with Linear blocks, curated order and the critical path drawn between tickets. |
| `/molly/tickets/{key}` | One ticket: what comes before and after it, why it is in its state, the next step, its properties and the acceptance criteria it serves. |

Task, run, and plan pages read saved records. The project graph page rebuilds that workspace's graph. The readiness page runs the doctor checks described below. None of these pages install a model or start a task by being opened.

## The status bar

A bar at the top of every page says what Molly works on now: the ticket, the task and the step. When several tickets are in work, the bar shows each one with its own step and model. Open it for the attempt, how long each has run, what the last checks found and what finished before it. The bar also counts what needs you. It asks for new data every 5 seconds while the page is visible. "Event log and health checks" opens `/molly/status`.

The bar and the page show two kinds of work:

- Runs of the Rust loop (`molly-core run`). Set `MOLLY_RUN_PATHS` to the `--state` folder those runs use. Separate several folders with commas; a path may start with `~` and contain `*`. The default is `.molly/runs` in the application.
- Tasks saved in this application.

```dotenv
MOLLY_RUN_PATHS="~/work/molly/.molly/runs,~/queue/runs/*/state"
```

Molly works out each run from its `journal.jsonl`, `task.json`, `workflow.yaml` and `lease.json`, and stores nothing. She shows the lines as they are and does not check the journal's hash chain; `molly-core` does that when it opens the run. The steps are Prepare, Write, Check and Finish. A run is in progress while its lease holds and its process exists. A run with no result whose process is gone says "Stopped early". The model's replies and the lease token are never sent to the page.

The health checks are the worker, the loop's run folders and the Linear snapshot, then the checks of `molly:doctor` without the database write probe.

### Which model

The pages name the model that writes a change instead of saying "the model":

- **Local model** is a model in Ollama on this machine, shown by its name and size, such as `nemotron-3.5-super:120b`. Hold the pointer over it for the full name.
- **Cloud model** is a model behind a command-line tool. Amp is the only one Molly can run. Amp picks the model and does not tell Molly which one, so the page says Amp.
- **On the Orb** names the Orb when the work is placed on one. An Orb has its own agent and model.

A run of the loop takes the model from its `workflow.yaml`. A saved task takes it from the settings its last run used, or from the settings its first run will use. "Not recorded" means the run has no settings.

## Needs you

The inbox lists work that stopped because a person has to look at it. Molly keeps no separate list. An item is there while its own record says it waits:

| Needs | What it is | What you can do |
| --- | --- | --- |
| Review | The newest run of a loop task, when its checks ran but the loop could not confirm each test. `molly-core` can confirm single tests only for `cargo test`, so every run checked with Pest ends here. | Accept, reject with a note, or set aside. |
| Review | A ticket whose status is In Review in the Linear project file. | Open it in Linear, then mark it as dealt with. |
| Approve | A saved task whose required checks passed. | Approve, as `molly:approve --approve` does. |
| Approve | A test Molly wrote. | Name the files and lock it, as `molly:lock-test --approve` does. Molly runs the test first. |
| Fix or retry | A failed or stopped saved task. | Retry through the queue while another attempt is allowed, or set aside. The page says why a retry is not allowed. |
| Fix or retry | The newest run of a loop task, when its checks failed. | Accept, reject with a note, or set aside. |
| Answer | A guided plan with an open question. | Answer it. The next question follows. |

A loop run leaves the inbox when a newer run of the same task exists or its ticket is done in the Linear project file. A run that ended without a result is on Status only.

Accept, reject and set aside save a line in `MOLLY_HOME/decisions.jsonl`, or `~/.molly/decisions.jsonl` when `MOLLY_HOME` is not set. They do not apply a change, commit, start a run or write to Linear. Every application on the machine that reads the same folder shows the same decisions. "Decided" at the end of the page lists them, and Reopen brings an item back. A task you set aside comes back when a new attempt fails.

For a saved task, the change is the output of `git diff HEAD` for the task's files as the workspace is now. It can include edits made after the run. For a run on an Orb, it is the patch saved after the run.

## Factory

Open `/molly/factory` to see the work Molly holds as a board. A card is one task in one workspace. A retry adds a run to the card and never a second card.

```text
/molly/factory
/molly/factory?workspace=<workspace>
/molly/factory?show=failed
```

The page only reads. It starts no worker, claims no task, renews no lease and resumes no run. Molly runs the same whether the page is open or not.

While the page is open, it asks `/molly/factory/live` every 5 seconds what changed since the board it holds. The line under the heading says whether the page is live, paused while the tab is hidden, offline, disconnected, or out of date, and when Molly last answered. A page that loses the server waits 10, 20, 40 and then 60 seconds between attempts, and reads a whole new board when the server answers again. Keyboard focus and the scroll position stay where they were when a card changes. [Live updates](factory-contract.md#live-updates) lists the limits.

When a reading shows a card in another state, the card glides there from where it was, with a short lift and tilt. When the roster shows a worker on a new card, a copy of the worker's mark travels from the roster to the card, and the roster keeps its own mark with an arrow to the card it works on. A card that becomes Verified or Delivered glows once. A screen reader hears what moved, up to five changes for each reading. The motion follows the browser's reduced motion setting until you press Reduce motion, which this browser remembers. With reduced motion nothing travels, tilts, springs or glows, and the board shows the same states and the same text. A whole new board, such as after a hidden tab or a reconnect, is shown without motion. Motion changes no record, and no card can be dragged.

- The four counts at the top are the cards of the workspace in scope. The workspace links change the scope.
- A card shows the ticket or the local task ID, the title, the phase, the attempt, the elapsed time, the worker, and each problem with its code. The elapsed time, the phase and the worker say "Unknown" or "None" when no record has them.
- The state of a card comes from Molly's own records. The status of the Linear ticket is shown beside it and never sets it.
- Approval and delivery are separate. A verified card that nobody approved says "Approval: awaiting". Only a merge on record makes a card Delivered.
- A damaged journal, a completed task without a receipt and a status Molly does not define are Unknown. None of them counts as verified.
- The side panel lists the workers: the queue worker of the application, each Orb, and any other process that holds a claim or a lease. Each worker shows its state, the card it holds or last held, its heartbeat, and its workspace, runtime, model, process and memory, each marked configured, measured, recorded or unknown. The number of worker slots is the worker record plus the registered Orbs.
- A queued card says why the scheduler leaves it: another run in the workspace, no free worker, or a refused start. These are not questions for you. A card that waits for you is in Needs you.
- Each state lists its first 24 cards. "Show all" loads the rest of that state.
- The runs, the evidence and the saved events of a card load when you open the card. Back returns to the board as you left it.
- On a narrow screen the four lanes become tabs. The arrow keys, Home and End move between tabs.
- Without JavaScript, the page lists the same cards by state, and each card links to a page with its evidence.

The page of a card also shows:

- **Loop steps.** The twelve steps of a molly-core run, each as accepted, refused, returned, stale, not needed, stopped, not executed or handed over, with what the facilitator says next and the open questions. The page shows no percentage and no timer. It needs `loop.json` and `loop-result.json` in the run folder. Without them it says which one is missing.
- **Tarpit review.** All seven checks with the status each record holds. A skipped check is shown as skipped and is never counted as passed.
- **Clever measurements.** Each metric before and after the change, with its unit when the metric names one, and the limitations of each probe. A measurement that was not taken says so.
- **Framework documents and graph retrieval.** The package version of `composer.lock` the documents belong to, the status of each graph, the retrieval budget, what was selected and what was left out. Missing documents are named.
- **Locked test and verification.** The RED run of the locked test, who locked it, each GREEN command with its exit status, and the protected files by digest.

When a record changes after the run, the page marks what depended on it as stale. Secrets are masked. A card links to its task page, its run page, Status and Loop Studio.

### Review on the Factory

A verified change that waits for a person shows a Review link on its card, and the side panel lists the changes this page can approve. The Review section of a card page shows what you approve: the candidate ID, the run, the attempt, the base revision, the exact digest the approval is bound to and what it covers, the diff digest, the files in scope, the protected files, the RED and GREEN commands with their outcomes, the Tarpit checks that did not pass with their findings, and the risks still open.

- A saved task is approved with ApproveTask, as Approve on its inbox page does. The candidate is `task:ID:RUNS`, and the digest is the one `DigestTaskFiles` gives the task's files and its test. The approval records that digest.
- A molly-core run whose checks could not confirm the change is accepted in the inbox, as `run:ID`, while the inbox lists it. That records a decision in `decisions.jsonl`. It applies, commits and lands nothing. The inbox lists a run by its `run.json`, which only older run folders have.
- A passing molly-core run, and one the inbox does not list, are approved in a terminal. The page shows the `molly-gate approve` command for the run, and the approval when the gate log records it. The page cannot approve them.
- Reject, send back and answer stay on the page of the inbox item. The Review section links there.

Select one or more changes and press Approve. The page lists them, with their digests, and asks once more. Molly then reads each candidate again: it must still wait in the inbox, name the same run, workspace and digest, and have passed its checks. Each one comes back on its own as approved, already approved, stale or refused, with the reason. A stale or refused change stays unapproved and does not stop the others. A card moves only when the board reads its new state. If no answer comes, Send the same request again repeats it with the same request ID, and an approval that was recorded is reported as already approved. Nothing here commits, pushes, merges or opens a pull request.

### Commands on the Factory

The page of a saved task lists Start, Retry, Stop and Resume. A command that is off says why beside it: the status does not allow it, the attempts are used up, a person locks the test first, or the queue connection cannot run tasks. Resume is always off, because Molly has no resume for a saved task. Press a command and confirm it. The answer says whether Molly took it, already had it, or refused it, and why. It is not the outcome of the run: the page waits until the board reads what the worker recorded. A command from a page that a terminal command made out of date is refused with `TASK_STATUS_CHANGED`. A second click while a start waits in the queue adds no second job.

A queued card says where its start waits in a database queue, such as "Start waits in the queue, 2 of 3", or that nobody asked to start it. Technical blockers name what is missing: a free worker, the workspace, the queue, an attempt, the sandbox, the model, the linked package, a lease another run holds, or memory. A question for a person is in Needs you and is never one of these.

Delivery lists Verified, Approved, Pull request, Merge and Deploy. Each says "On record" only with the receipt of that step, and why not otherwise. Molly records no deploy.

Send `Accept: application/json` to `/molly/factory/tasks/{task}` to get the card as JSON. The page of a card lists the newest 200 saved events and says how many there are.

[The Factory read contract](factory-contract.md) names each record and field the board reads and what it shows when one is missing. No record has a category at this commit, so no card shows one.

## Tickets

The ticket pages read two files that `scripts/linear/ticket-graph.php` writes: the Linear snapshot and the curated order. They never call Linear. By default they read `docs/rust/ticket-graph.snapshot.json` and `scripts/linear/ticket-graph.json` under the application's base path. Point `MOLLY_TICKET_SNAPSHOT` and `MOLLY_TICKET_CURATED` at other copies. If either file is missing or is not valid JSON, the page names the file and the error.

A ticket's state comes from those files:

- **Done** and **In progress** come from the Linear status. In Review counts as In progress.
- **Blocked** means Linear records a blocker that is not done, or a blocker that is not on the map.
- **Waiting** means nothing in Linear blocks the ticket, but the curated order puts it after a ticket that is not done.
- **Ready** means neither applies.

A blocking relation counts when either of its two tickets has it in the snapshot. A ticket is hands-off when its group in the curated order has `"handsOff": true`. The label `claude` alone does not mark it.

`TicketGraph::from()` in `src/Tickets/TicketGraph.php` works all of this out from the two files. The pages and `docs/rust/ticket-graph.md` show its result, so they agree.

The critical path is the longest chain of tickets that are not done, following Linear blocks and the curated order.

### Upcoming tickets

The upcoming page reads a whole Linear project instead of the curated map. `scripts/linear/project-snapshot.php` writes that file to `MOLLY_HOME/linear/project.json`, or `~/.molly/linear/project.json` when `MOLLY_HOME` is not set. Set `MOLLY_LINEAR_PROJECT` to read another copy. The file keeps titles as Linear has them, private names included, so keep it out of repositories. The page reads the file and never calls Linear, so run the script again to see newer work:

```bash
LINEAR_API_KEY=... php scripts/linear/project-snapshot.php --fetch <project-uuid>
```

A ticket appears when it is open and none of its children are open. It is listed under the nearest parent whose title starts with `[EPIC]` or `Epic:`, or under its topmost parent in the project. Epics with work in progress come first, then epics by priority.

- **In progress** means Linear counts the status as started. Open blockers are still listed.
- **Ready** means the snapshot has the ticket's blockers and none of them is open.
- **Blockers not read** means the snapshot has no blocker data for the ticket. `--fetch` reads blockers for every ticket. `--import` has them only for the tickets whose relations were exported.
- **Blocked** means a blocker is open, or the Linear status is Blocked.

Next up lists the first eight ready tickets by priority, then by how many open tickets each one unblocks.

The inbox, status and ticket pages are React with Inertia. The other pages are Blade. All of them use the same stylesheet, and the navigation comes from `src/Http/Navigation.php`. The package ships the built files in `resources/dist`, including the Playfair Display and IBM Plex Mono fonts, and serves them from `/molly/assets`. The host application does not need Node, Vite or its own Inertia setup. Molly serves these files itself because files published to `public/` would skip the local-only check. To change the pages, run `npm ci` and `npm run build` in the package and commit `resources/dist` with the change. [A push checks the built files](contributing.md#built-page-files). The font licenses are in `resources/fonts`.

## Readiness

Open Readiness in the navigation, or add `?workspace=` with the same directory a task stores. From a task page, "Check workspace readiness" opens that task's workspace.

The page calls `CheckEnvironment::handle()` in `src/Actions/CheckEnvironment.php` with the database write probe turned off. `molly:doctor` still inserts one plan row inside a transaction and rolls it back. On the page, Run history is Unknown, code `database_write_not_probed`, until you run the command. A check Molly could not measure is Unknown. Unknown is not Passed. A failed check shows that check's own message as the next step.

Refresh submits the workspace again and runs the checks again. The request does not call `InstallModel`, `StartTask`, or `QueueTask`. It can send a loopback HTTP request to Ollama when the agent is Ollama, the same read `molly:doctor` makes. The page does not print `ai.providers.typesafe.key` or any other credential.

The page uses the same local-only gate as the other Molly routes: `MOLLY_UI_ENABLED=true`, the `local` or `testing` environment, and a request from `localhost` or `127.0.0.1`. Anyone else gets 404 or 403.

## Start a task from the browser

The start, retry, and stop buttons on a task page queue a job instead of running in the request, so the application needs a queue worker:

```dotenv
QUEUE_CONNECTION=database
```

```bash
php artisan migrate
php artisan queue:work --tries=1 --timeout=3600
```

Refresh the task page to see the attempt appear. A queued request is not a completed run; the worker has to pick it up first.

If no run appears, check `php artisan queue:failed` and the worker output before starting again.

To finish the task after the worker picks it up:

- If Molly wrote the acceptance test, open [Needs You](#needs-you) to review and lock it. In the terminal, use `php artisan molly:lock-test TASK --approve`.
- After the required checks pass, open Needs You to review and approve the verified change. In the terminal, use `php artisan molly:approve TASK --approve`.
- Open the run on `/molly/runs/{run}` to read its verification receipts and test output. Starting a task in the browser does not start the queue worker or complete the run.

### Queue requirements

Web and MCP starts work with the database, Redis, Beanstalkd, and SQS drivers. The reservation time (or the SQS visibility timeout) must be longer than 3600 seconds, Molly's job timeout; `3700` is the documented value for `retry_after`. The sync, deferred, null, and failover drivers are rejected with `QUEUE_DRIVER_UNSUPPORTED`, and a `retry_after` of 3600 or less with `QUEUE_RETRY_AFTER_TOO_SHORT`. Both messages name the queue connection.

With SQLite and more than one worker on PHP 8.4 or later, set `transaction_mode` to `IMMEDIATE` and `busy_timeout` to `10000` on the connection. Two workers on a SQLite queue need PHP 8.4 or later: Laravel ignores `transaction_mode` on PHP 8.3, and the workers fail each other with `database is locked`. On PHP 8.3, `molly:worker start` refuses a second worker in the workspace with `WORKER_CONCURRENCY_UNSUPPORTED` and starts nothing. Use one worker there, or a MySQL or PostgreSQL queue database. Molly does not change your database settings.

Two processes can change the same task at the same time, such as a lock of its test and a comment on its issue. The second one waits for the first, and Molly keeps both changes. An application that sets `busy_timeout` to `0` or a very low value gets `database is locked` from such a write instead, and that one change is rolled back as a whole, so nothing that was saved before it is lost.

Starting a task from Artisan needs no worker.

## Ask for advice

The "Get next-step advice" button on a task page runs the same logic as `molly:advice`, shows the result, and saves it with the run. When Jev is enabled it shows the provider block too. [Task advice](task-advice.md) explains the fields.

## Next

- [Tasks](tasks.md)
- [Project graph](project-graph.md)
- [Troubleshooting](troubleshooting.md#the-web-interface-returns-404-or-no-run-appears)
