# Commands

Every `molly:` and `clever:` command in this reference takes `--json` for structured output. The exception is `molly:check`, which the parallel check runner calls with an input and an output file and which you should not call yourself. Molly writes each JSON document to stdout byte for byte, including when an AI agent runs Artisan in an app with `laravel/pao`; see [Output changes in an AI agent session](../troubleshooting.md#output-changes-in-an-ai-agent-session). Add `--no-interaction` in scripts. `TASK` is a task nickname or UUID; `RUN_ID` is a run UUID.

For a first run, read [Getting started](../getting-started.md) instead of this page.

## Tasks

| Command | What it does |
| --- | --- |
| `molly:create [PROMPT]` | Saves a pending task. Does not call the model. |
| `molly:story [STORY] --test=… [--file=…]` | Asks the configured model for numbered acceptance criteria and the files the implementation will change, saves them on a new test-authoring task, and prints the next three commands. Run them as printed. |
| `molly:start TASK [--orb=ORB]` | Runs a pending task in the terminal. Exits `0` only when the run completes. Ctrl-C or `SIGTERM` stops the run at its next step, saves it as `stopped`, and exits `130` or `143`. With an [Orb option](#orbs), the run executes on that Orb. |
| `molly:retry TASK [--orb=ORB]` | Starts another attempt for a failed or stopped task, and recovers a task a killed process left `running`. Handles Ctrl-C and `SIGTERM` like `molly:start`, and takes the same Orb options. |
| `molly:queue TASK [--retry] [--orb=ORB]` | Queues a start, or a retry with `--retry`, for a queue worker and returns. With an Orb option, the job goes to that Orb's queue. The queue needs the settings in [Queue requirements](../web-interface.md#queue-requirements); other settings fail with `QUEUE_DRIVER_UNSUPPORTED` or `QUEUE_RETRY_AFTER_TOO_SHORT`. `queued` means requested, not running or passed. While a start or retry of the task is still queued or running, Molly adds no second job and reports `already_queued`. |
| `molly:stop TASK` | Stops a pending task, or asks a running one to stop at its next step. A start or retry queued on an Orb loses its place there. |
| `molly:tasks [--limit=20]` | Lists saved tasks, newest first. |
| `molly:task TASK` | Shows one task, its display status, recorded pull request, and attempts. |
| `molly:show RUN_ID [--verbose]` | Shows a saved run's evidence. Ends [a killed `molly:run`](../tasks.md#a-killed-mollyrun) first. |
| `molly:receipt RUN_ID` | Shows the run's verification receipts from `.molly/receipts/`, with the run facts each receipt's digest covers, such as the model identity and the Orb. |
| `molly:inspect [TARGET]` | Follows links between a task, its runs, and conversations. |
| `molly:name TASK NAME` | Gives a task a nickname. |
| `molly:advice TASK` | Says which action is allowed next. Never performs it. |
| `molly:run PROMPT --test=… --file=…` | Makes one change without saving a reusable task. |
| `molly:demo` | Writes the greeting demo files and saves `demo-greeting`. |

### Options for `create`, `run`, and `import`

| Option | Accepted by | Meaning |
| --- | --- | --- |
| `--test=PATH` | `create`, `run`, `import` | The required Pest test under `tests/`. Protected unless `--allow-test-edits` is set. |
| `--file=PATH` | `create`, `run`, `import` | A file the agent may change. Repeat for several. |
| `--workspace=PATH` | `create`, `run`, `import` | Another checkout to work in. Defaults to the application. A relative path, such as `../orbs/greeting`, resolves against the directory you run the command in, and the task saves the real path. |
| `--allow-test-edits` | `create`, `import` | Let this task write the required test. Use it for a test-authoring task only. |
| `--name=NAME` | `create`, `import` | A nickname. |
| `--ticket=ID` | `create`, `import`, `story` | The Linear ticket of the task, such as `MME-123`. When the task passes verification, Molly tells the hub. See [Ticket passes](../tasks.md#ticket-passes). |
| `--todos` | `import` | Write one Pest todo per item under the issue's "Acceptance criteria" heading to the new test file. Needs `--allow-test-edits`. |

`molly:run` always protects the required test and saves no nickname. To let a run write its test, or to name it, save it with `molly:create` and start it with `molly:start`.

Paths must be under `app/`, `routes/`, `resources/`, or `tests/`.

## Screens

| Command | What it does |
| --- | --- |
| `molly:screens-install` | Installs the pinned Playwright and Chromium under `~/.molly/screen-runner/`. Run it once per machine. |
| `molly:screens [--workspace=PATH] [--state=KEY] [--viewport=KEY] [--repeat] [--fresh] [--list] [--workers=4] [--port=47100]` | Builds each state in `molly-screens.json` in a private SQLite file, visits every GET route it can reach, and writes the pictures and `.molly/screens/catalog.json`. `--repeat` photographs each page twice and records whether the images match. `--list` lists routes and views without a browser. When the source, plan and renderer are the same as the last run, it does nothing unless you pass `--fresh`. See [Screens](../screens.md). |

## Setup

| Command | What it does |
| --- | --- |
| `molly:doctor [--workspace=PATH]` | Checks the database, Pest, Git, whether the workspace is a Git repository with a commit (`git_repository` or `workspace_not_git`, or `git_missing` with the status `unknown` when Git is not on `PATH`), the sandbox, parallel checks, the agent, whether an installed Ollama model fits in the memory `molly:preflight` measures (`model_fits_memory`, `model_loaded`, `model_exceeds_memory`, or `model_memory_unknown`), Clever, and the Jev gate. A check it cannot measure has the status `unknown` and does not fail doctor. A `--workspace` that is not an existing directory fails with `WORKSPACE_INVALID` before any check runs. |
| `molly:preflight [--destination=PATH] [--snapshot=FILE] [--show-paths]` | Measures this Mac: architecture, Rosetta translation, macOS version, memory and memory pressure, Metal, the installed Ollama runtime and models, and free space on the volume that holds the models. Facts it cannot read are listed as unknown. Then it decides which approved Ollama model fits: `recommended_fit`, `minimum_fit`, `already_installed`, `no_fit`, `memory_unavailable`, `unsupported`, or `unknown`. It downloads nothing. It exits `0` whatever the decision, and `1` with `PREFLIGHT_FAILED` or `SNAPSHOT_INVALID` when it cannot produce a snapshot or a saved snapshot fails its digest check. With `--json`, the snapshot has a `decision` object keyed to its `snapshot_sha256`. `--snapshot=FILE` decides from a saved `--json` document instead of measuring. In a color terminal, preflight hides local file system paths (the Ollama binary, the models directory, the volume and its device) and `--show-paths` prints them. Plain, piped, and `--json` output always include them. Doctor and each Ollama model request reuse its memory and model measurements; see [Memory](configuration.md#memory) and [The fit decision](../ollama-quickstart.md#the-fit-decision). |
| `molly:install-model [MODEL] [--destination=PATH] [--approve]` | Installs an approved Ollama model that fits this Mac, the one preflight selects unless you name another. Before a download it lists the model, the size, the destination, the volume and its mount point, and the free space, each in full, and then asks. Without a terminal or with `--json`, it stops with `DOWNLOAD_AUTHORIZATION_REQUIRED` and prints the command to run again: the same command with the model named, `--destination` as a full path, and `--approve`. It measures again right before the download, verifies the Ollama version and the model digest, and runs a readiness check. Exits `0` only when the status is `ready`. See [Install a model](../ollama-quickstart.md#install-a-model). |
| `molly:setup --agent=ollama --model=NAME` | Saves a local Ollama model. |
| `molly:setup --agent=amp [--no-login]` | Saves Amp as the agent and connects its MCP client. |
| `molly:settings` | Shows global settings from `~/.molly/settings.json`. With `--json`, `effective` shows what a run in this application would use. See [Which value a run uses](../settings.md#which-value-a-run-uses). |
| `molly:settings-set --patch=JSON` | Merges a JSON patch into global settings. |
| `molly:providers` | Shows the model providers `MOLLY_PROVIDERS` allows in this application, and contacts none of them. With `--json`, `limited` is `false` when there is no list, and `allowed` names the providers. An invalid list exits `1` with `PROVIDERS_INVALID`. See [Providers](../providers.md). |
| `molly:usage [--cached]` | Shows each coding agent and model provider: plan, quota, reset time, recent usage, cost class (`local`, `subscription`, or `metered`), availability, and freshness, with a local-first suggestion of which one gets the next task. Saves the snapshot under `~/.molly/usage/`; `--cached` shows the last snapshot without measuring. Reads only and never sends a paid request. See [Usage and subscriptions](../settings.md#usage-and-subscriptions). |
| `molly:project-init [PATH]` | Adds Molly to an existing Laravel project: Composer, `.molly/` and `/storage/molly/` in `.gitignore`, config, migrations, graphs. The project must be in a Git repository whose HEAD commit contains its files; otherwise it fails with `WORKSPACE_NOT_GIT` or `WORKSPACE_REVISION_MISSING` before writing anything. |
| `molly:project-new [PATH]` | Creates a new Laravel project, commits it with the Git identity already configured, installs Molly, and registers it with source `new`. |
| `molly:projects` | Lists projects in the shared registry Bloom also reads. |
| `molly:host-observe KIND` | Records a Bloom observation for `molly:verify`. `project`, `task`, `restart`, and `diagnostics` write a file only when that fact is present. |
| `molly:host-scenario ACTION [SCENARIO]` | Stages or restores the installed Bloom plugin for an incompatible API or a missing bundle. |
| `molly:status [--workspace=PATH]` | Shows readiness, running and pending tasks with lease expiry, the Molly worker, and effective settings. It includes the doctor report, so it runs the database write probe and rolls that row back. |

The [readiness page](../web-interface.md#readiness) runs the same checks as `molly:doctor` for one workspace. It does not insert the plan row, so Run history stays `unknown` with the code `database_write_not_probed`. Refreshing that page does not install a model or start a task. Run `molly:doctor` when you need the write probe.

`project-init` and `project-new` take `--no-composer`, `--no-migrate`, and `--no-graphs` to skip steps. Molly writes `.molly/project.json` and adds the project to the registry only after every step succeeds. If the Laravel graph cannot be built, the command exits 1 and the project is not listed. If `composer config` or `composer require` fails, for example with `COMPOSER_REQUIRE_FAILED` on a GitHub authentication error, `project-init` puts `composer.json` and `composer.lock` back exactly as they were, so no `repositories` entry is left behind. A relative `PATH` resolves against the directory you run the command in, and the JSON `path` and the `next` commands use the absolute path. `project-new` commits the application it just created, using the `user.name` and `user.email` Git already has for this process (`GIT_AUTHOR_NAME` and `GIT_AUTHOR_EMAIL` when those are set). It does not invent an identity. Outside any repository it runs `git init`, `git add`, and `git commit` in the new project. Inside an existing repository, such as `backend/` in a monorepo, it commits there and does not run `git init`. It then installs Molly and registers the project with source `new`, and `pending-new.json` is removed. When the running package is a candidate zip (`extra.molly-candidate.commit` and `version` in its `composer.json`), that package is required into the new app. Otherwise Composer requires `sifrious/molly:^0.2@stable` from GitHub. If Git has no identity, the commit fails, or the repository ignores the target, `project-new` exits 0 with `"status": "needs_commit"` and `"project": null`, explains why in `reason`, and lists the commands to run in `next`. The path is recorded in `MOLLY_HOME/pending-new.json` and Molly is not installed. The following `project-init` consumes that record and writes source `new`. `project-init` on a path that is not in that file writes source `existing`. A path the repository ignores names that repository in `reason` and does not suggest `git init`.

An interrupted `project-init`, even one stopped with `kill -9`, leaves no `.molly/project.json` and no registry entry, and running it again finishes the install. It runs `composer require` again unless `vendor/composer/installed.json` lists `sifrious/molly` and the autoload map includes it, keeps an existing `.gitignore` line, `config/molly.php`, and `repositories` entry, and adds the path to `projects.json` once. `project.json`, `projects.json`, and `config/molly.php` are written to a temporary file and renamed into place, so an interrupted write never leaves half of one. An interrupted `project-new` leaves a partial directory; the next run fails with `PROJECT_PATH_NOT_EMPTY` and the path, and `--force` deletes it and starts again. See [An install was interrupted](../troubleshooting.md#an-install-was-interrupted).

## Queue worker

Queued starts from the web interface and MCP need a queue worker. `molly:worker` runs one for you:

| Command | What it does |
| --- | --- |
| `molly:worker start [--workspace=PATH] [--timeout=10]` | Settles tasks a previous worker left running, then starts `php artisan queue:work` on the default connection and queue as its own process group. Refuses when Molly's worker is already running. |
| `molly:worker status [--workspace=PATH]` | Reports `state` (`running`, `stopped`, or `stale`), pid, process group, uptime, queue, and log path. |
| `molly:worker stop [--workspace=PATH] [--timeout=30]` | Sends `SIGTERM` to the worker's process group, then `SIGKILL` after the timeout. |
| `molly:worker restart [--workspace=PATH] [--timeout=30]` | Stops the worker, settles tasks it left running, then starts a new one. |

Each action takes `--orb=ORB` to manage that Orb's worker instead. An Orb's worker runs `queue:work` on the Orb's own queue, `molly-orb-ORB_ID`, so it runs only tasks queued on that Orb, one at a time. Its record and log are `.molly/worker/orb-ORB_ID.json` and `.molly/worker/orb-ORB_ID.log`. `start` and `restart` refuse a revoked Orb with `ORB_REVOKED`. On PHP 8.3 with a database queue on SQLite, they refuse to start a worker while another Molly worker runs in the workspace, with `WORKER_CONCURRENCY_UNSUPPORTED`, because Laravel ignores SQLite `transaction_mode` below PHP 8.4. Nothing starts and no record is written. See [Queue requirements](../web-interface.md#queue-requirements).

Molly starts the worker with `setsid` where it exists, as on Linux. Without `setsid`, as on macOS, shell job control puts the worker in its own process group. When neither is available, `start` fails with `WORKER_START_FAILED` and starts nothing, because `stop` could not reach the worker's children. The launch runs in `bash` where it exists, and in `/bin/sh` otherwise, and closes the descriptors the worker would otherwise inherit from the command, so a piped `molly:worker start` returns at once. When `/bin/sh` is dash and `bash` is missing, descriptors above 9 stay open in the worker, because dash cannot name them. The worker is recorded in `.molly/worker/worker.json` and writes to `.molly/worker/worker.log`. Only your user can read them: the directory has mode `0700` and both files `0600`. A record is `stale` when its process has exited (`process_gone`) or its pid now belongs to a different command or process group (`pid_reused`). Molly reads the process's command from `/proc` on Linux and from `ps` with the `en_US.UTF-8` locale elsewhere, so a worker whose command has spaces or non-ASCII characters is still recognized when Molly runs without a locale, as it does under Bloom. Molly never signals a stale pid; `start` replaces a stale record, and `stop` removes it. Only one `molly:worker` command runs at a time per workspace. Another one waits up to `--timeout` seconds for `.molly/worker/worker.lock` (10 for `start`, 30 for `stop` and `restart`) and then fails with `WORKER_BUSY`. If Molly cannot write `worker.json` or `worker.log`, `start` fails with `WORKER_START_FAILED` and leaves no worker running. The command never prompts. See [Configuration](configuration.md#database-and-queue) for `molly.worker.php_binary`.

Before `start` and `restart` launch the queue worker, they run a recovery check over every task marked `running` in the database. This is how the records become consistent after a worker was killed or the host restarted. The check recovers a task whose lease expired, and a task claimed by a process on this host whose task lock it can take at once, because a live run holds that lock. It never waits for a lock and leaves every other running task alone. Each recovered task becomes `failed`, or `stopped` when a stop was requested, and so does each run it left `running`; [Recovery after a crash](../tasks.md#recovery-after-a-crash) describes the records. One check looks at no more than 50 tasks per pass, oldest first. With `--json`, `start` and `restart` report `recovery` with `status` (`checked` or `failed`), `recovered` (each task's `task_id`, `reference`, `status`, and `reason`), and `limit_reached`. When the check cannot read the database, `status` is `failed`, `error` starts with `WORKER_RECOVERY_FAILED`, and the worker starts anyway, because it also runs your application's own jobs. The check does not run when you start `queue:work` yourself. A crashed task is then recovered when you run `molly:retry TASK`.

With `--json`, `molly:status` returns `workspace`, `checked_at`, `readiness` (the `molly:doctor` report), `tasks` (`scope`, `running`, and `pending`, each task with `worker_id`, `claimed_at`, `heartbeat_at`, `lease_expires_at`, and `lease_expired`), `worker` (the `molly:worker status` report), `graphs` (the [graph freshness](../knowledge-graph.md#stale-graphs) report for the workspace), and `config` (`molly` settings without credentials or prompts, and the `queue` connection, driver, queue, and `retry_after`). Without `--workspace` it lists tasks from every workspace. It exits `0` whenever it can read that state, even when a check failed, and `1` when it cannot.

## Orbs

A local Orb is a registered worker on this machine with its own ID, runtime, model, repository, and approved worktree root. [Execution targets](../execution-targets.md#local-orbs) explains placement, the checks, and the evidence, and [Run tasks on two local Orbs](../execution-targets.md#run-tasks-on-two-local-orbs) walks through two at once.

| Command | What it does |
| --- | --- |
| `molly:orb-register NAME --model=MODEL --worktree-root=PATH [--runtime=ollama] [--repository=PATH]` | Registers an Orb with a new UUID and checks its runtime. `--runtime` is `ollama` or `amp`; an Amp Orb takes no `--model`. `--repository` defaults to the application. Refuses with `ORB_NAME_INVALID`, `ORB_NAME_TAKEN`, `ORB_RUNTIME_INVALID`, `ORB_MODEL_INVALID`, `ORB_REPOSITORY_INVALID`, `ORB_WORKTREE_ROOT_REQUIRED`, or `ORB_WORKTREE_ROOT_INVALID` and saves nothing. |
| `molly:orbs [--check]` | Lists every Orb with its ID, availability (`available`, `busy`, `unhealthy`, or `revoked`), health, runtime and model, capabilities, repository, worktree root, current task, and queue worker. `--check` asks each active Orb's runtime for its health first and records a heartbeat. |
| `molly:orb-revoke ORB [--reason=TEXT]` | Revokes an Orb. It keeps its ID and history and takes no new task. A task whose start or retry is queued on it keeps its status and loses its place; a running task stops at its next step. |

`molly:start`, `molly:retry`, and `molly:queue` take the same Orb options:

| Option | Meaning |
| --- | --- |
| `--orb=ORB` | Run on this Orb, by name or ID. |
| `--orb-runtime=RUNTIME` | Run on the first idle, healthy Orb by name with this runtime, `ollama` or `amp`. |
| `--orb-model=MODEL` | Run on the first idle, healthy Orb by name with this model. |

The task must live in a linked Git worktree of the Orb's repository under its worktree root. A refused placement exits `1` with an `ORB_` code and changes nothing; [What Molly checks](../execution-targets.md#what-molly-checks) lists the codes.

## Agents and MCP

| Command | What it does |
| --- | --- |
| `molly:chat [--json]` | Opens Amp with Molly's MCP server attached. |
| `mcp:start molly` | Runs the stdio MCP server for another client. |
| `molly:link-thread TASK T-…` | Saves a link between a task and an Amp thread. |
| `molly:connections TASK [--stored]` | Reads saved thread links, and Amp's connection state unless `--stored`. |

## After a run

| Command | What it does |
| --- | --- |
| `molly:approve TASK --approve` | Records that a person approved the verified change. |
| `molly:lock-test TASK --approve [--file=PATH] [--reason=TEXT]` | Runs a written Pest test once, then locks it, records the RED baseline, and starts the implementation scope. Refuses with `AUTHORED_TEST_BROKEN` and locks nothing when the test cannot run, naming the cause, the affected tests, and the next command. Without `--file`, the scope is the files `molly:story` derived; `--file` replaces them. Prints the files the implementation may change. Run it again to record a new baseline after fixing the test. |
| `molly:pr-body TASK [--close]` | Prints a pull request description after approval. `--close` adds closing language for an imported issue. |
| `molly:comment TASK --approve [--close]` | Posts or updates one GitHub issue comment. |
| `molly:pr-opened TASK --url URL --approve` | Records a pull request a person opened. |
| `molly:merged TASK --sha SHA --approve` | Records a merge a person made. |
| `molly:handoff TASK --from UUID --to UUID --approve` | Saves a handoff envelope for a child Bloom workspace to `.molly/handoffs/HANDOFF_ID.json` and prints it with that path. With `--json`, prints only the envelope. |
| `molly:bloom-contract TASK --workspace-id=… --branch=… --base-sha=…` | Exports the task contract for a Bloom workspace. |
| `molly:review-commit [REF] [--staged]` | Checks a PHP diff for whitespace problems and, with Jev on, asks for a review. |
| `molly:ticket-passes` | Sends every [ticket pass](../tasks.md#ticket-passes) the hub has not accepted yet, and prints how many it sent, how many the hub refused, and how many still wait. Exits `1` when the hub did not take a pass. Says so and exits `0` when the hub is not set up. |

Molly never opens, comments on, or merges anything without `--approve`, and it never opens or merges a pull request at all. Without `--approve`, these commands refuse and change nothing:

| Command | Refused with |
| --- | --- |
| `molly:approve` | `APPROVAL_UNCONFIRMED` |
| `molly:lock-test` | `TEST_LOCK_UNCONFIRMED` |
| `molly:pr-opened` | `PR_RECORD_UNCONFIRMED` |
| `molly:merged` | `MERGE_RECORD_UNCONFIRMED` |
| `molly:handoff` | `HANDOFF_UNCONFIRMED` |
| `molly:comment` | `GITHUB_WRITEBACK_UNAPPROVED` |

These commands are the only way to record a human decision: the MCP tool refuses the same operations with `HUMAN_APPROVAL_REQUIRED` and returns the command to run. See [Human decisions](../agents.md#human-decisions).

## Planning

```bash
php artisan molly:plan 'DESCRIPTION'
php artisan molly:plan 'DESCRIPTION' --skip-review
php artisan molly:plan --resume=PLAN_ID
php artisan molly:plan --resume=PLAN_ID --step=outcome --answer='…' --json --no-interaction
```

Steps are `outcome`, `state`, `laravel`, `boundaries`, and `verification`.

## GitHub issues

```bash
php artisan molly:import https://github.com/OWNER/REPO/issues/123 \
  --name=issue-123 --test=tests/Feature/ExampleTest.php --file=app/Example.php
```

Needs a logged-in `gh`. Saves a pending task and writes nothing to GitHub.

```bash
php artisan molly:import https://github.com/OWNER/REPO/issues/123 \
  --name=issue-123 --test=tests/Feature/ExampleTest.php --file=app/Example.php \
  --allow-test-edits --todos
```

With `--todos`, Molly also writes the test file with one `->todo()` per acceptance criterion and saves a test-authoring task. It refuses an existing test file with `TODOS_TEST_EXISTS` and an issue without criteria with `ISSUE_CRITERIA_MISSING`. See [Acceptance criteria to Pest todos](../github-todos.md).

## Laravel knowledge

| Command | What it does |
| --- | --- |
| `molly:knowledge:index [laravel\|nativephp\|tarpit] [--laravel-version=N]` | Builds one namespace of the knowledge graph. |
| `molly:knowledge:query CONCEPT [--namespace=…] [--nativephp-version=…] [--depth=2] [--limit=20] [--relation=…] [--workspace=PATH]` | Reads a neighborhood. Depth 0 to 3, limit 1 to 40. Refuses with `GRAPH_STALE` when the graph was built for another exact package version. |
| `molly:knowledge:pack PROMPT [--file=…] [--test=…]` | Shows the context an implementation run would receive. |
| `molly:graphs-bootstrap [PATH]` | Builds the version-pinned graphs for a project, then lists its routes and views as the `screens:workspace` unit. It also photographs them when the project has `molly-screens.json` and `molly:screens-install` has run. |
| `molly:graphs-retry UNIT [PATH]` | Retries one failed bootstrap unit from `.molly/graphs/manifest.json`. An unknown unit exits 1 with `UNIT_UNKNOWN` and lists the valid units. |

NativePHP queries need `--namespace=nativephp` with `--nativephp-version=desktop-2` or `mobile-4`. Tarpit queries need `--namespace=tarpit`.

Laravel and NativePHP query results include a `freshness` object; see [Stale graphs](../knowledge-graph.md#stale-graphs).

`molly-core` indexes the code of the application into the same store and prints JSON. See [Index your application's code](../knowledge-graph.md#index-your-applications-code).

| Command | What it does |
| --- | --- |
| `molly-core knowledge index application --revision SHA [--ref NAME] [--previous SHA]` | Indexes exactly the files of a commit, never the files on disk. Does nothing when the store already holds that commit. `--previous` names the commit to compare with in the history; the default is the revision indexed last. |
| `molly-core knowledge index application` | Indexes the files on disk, also uncommitted ones, and records that they came from the working tree. |
| `molly-core knowledge index framework-docs [--package NAME] [--docs DIR]` | Indexes up to 24 Markdown files of `DIR`, or of `docs/`, as documentation of one locked package. |
| `molly-core knowledge index work [--state DIR] [--evidence DIR]` | Indexes the saved runs of `molly-core run`. |
| `molly-core knowledge status [--expect SHA]` | Prints the revision, ref, indexer version, time and counts of each graph. With `--expect`, `application.current` says whether the index is exactly that commit. |
| `molly-core knowledge history [--limit N] [--files N]` | Prints which files the last application indexes added, changed and removed: 10 indexes and 200 files of each unless you give other numbers. |

All of them take `--store PATH`, `--workspace DIR` and `--workspace-id ID`. The store is `MOLLY_KNOWLEDGE_STORE` or `.molly/knowledge.sqlite` below the working directory unless you give one, or `knowledge.sqlite` beside the folder of `--state`. The workspace is the working directory, and the id is the name of the workspace directory. Write an option and its value as two words, such as `--limit 5`. They exit 0, 1 with `"ok": false` and an `error`, or 2 for a wrong option.

## Project graph

| Command | What it does |
| --- | --- |
| `molly:project:index [--workspace=PATH]` | Rebuilds the graph from saved tasks and runs. |
| `molly:project:query CONCEPT [--depth=2] [--limit=20] [--relation=…] [--workspace=PATH]` | Reads a neighborhood around a task, test, file, run, or blocker. The result includes `freshness`. |

## Journals and decisions

| Command | What it does |
| --- | --- |
| `molly:journal TASK [--project]` | Writes `.molly/journal/TASK_UUID.md`; `--project` also writes the workspace journal and glossary. |
| `molly:journal --project [--workspace=PATH]` | Writes `.molly/JOURNAL.md` and `.molly/GLOSSARY.md` from the saved tasks. No other command writes them. |
| `molly:glossary [PATH] [--workspace=PATH]` | Lists the Molly terms that `molly:journal --project` writes to `.molly/GLOSSARY.md`. Each term has `id`, `term`, `definition`, `origin`, `provenance`, and `links`. Links resolve from the workspace; see [Journals](../journal.md#the-project-journal-and-glossary). Reads only; `exported` says whether the file exists yet. Definitions you add outside the managed section are not included. |
| `molly:decide --title=… --body=… [--task=TASK]` | Writes a decision record under `docs/decisions/`. |
| `molly:commands [--ticket=ID] [--session=RUN] [--item=TASK] [--unseal] [--verify] [--prune] [--workspace=PATH]` | Lists the [command log](../command-log.md) in order. `--unseal` opens sealed payloads with the needs-you health private key, `--verify` checks the links between records and exits 1 when one is broken, and `--prune` deletes the files past `command_log.retention_days`. Reads only, except `--prune`. |
| `molly:hub-report [--dry-run] [--workspace=PATH]` | Sends a sealed summary of the command log to the needs-you hub now. `--dry-run` prints what would be sent and sealed, and sends nothing. See [Hub reports](../command-log.md#hub-reports). |

## Clever

```bash
php artisan clever:scan
php artisan clever:owned-diff
php artisan clever:welds
php artisan clever:lonely-files
php artisan clever:hotspots
```

Each probe writes its section of `storage/molly/complexity/report.json` (or the path in `molly-complexity.report.path`). They are measurements, not a score, and they register only where Clever is enabled.

## Acceptance verification

`molly:verify` runs the M04 Bloom checks. It does not run the other 149 acceptance checks, and a finished M04 run does not close MME-5885.

M04.8 compares `.molly/GLOSSARY.md` with Molly's terms, so write that file first with `molly:journal --project`. Without the file, M04.8 is `EVIDENCE_INCOMPLETE` (`GLOSSARY_NOT_OBSERVED`). `molly:verify` does not write it.

```bash
php artisan molly:journal --project
php artisan molly:verify
php artisan molly:verify --permissionless
php artisan molly:verify --check-permissions
php artisan molly:verify --retry-native-ui
php artisan molly:verify --permissionless --project=/path/to/app --task=<id> --run=<id> --candidate=<sha> --evidence=<dir> --json --no-interaction
```

`molly:verify` inspects Screen Recording and Accessibility for the PHP process and the app that launched it. On a Mac, a missing permission is requested through the public API and the matching System Settings pane is opened when macOS does not report the permission granted. Molly cannot grant either permission. The JSON field `permission_granted_by_cli` is true only when macOS reports a permission granted after that request. If the inspection throws, times out, or returns nothing readable, the permission state is `unknown`. Molly does not treat unknown as granted or denied, and the other checks still run. An observed grant stays `granted`. A machine with no Screen Recording or Accessibility permission reports `unsupported`, and checks that do not need that permission still run.

A run that stops before Pest, including `LOCAL_PROVIDER_INVALID` before a model call, still stores `report.verification` with status `not_run` and the reason code. It also stores `report.diff` and `report.receipt` with that task id and run id. `molly:show --json` returns those fields. M04.5 passes when the run status and that verifier record are both present. M04.11 passes when the conversation, diff, and receipt use those ids. A stored id that does not match stays `PRODUCT_FAIL`.

`--permissionless` does not request either permission, does not open Settings, and does not drive the Bloom UI even when the permission is granted. You do not need `--check-permissions` first. Checks that can be compared through services, storage, or a host log still run. A check whose remaining proof is the visible Bloom UI is `EVIDENCE_INCOMPLETE` with reason `NATIVE_OBSERVATION_DISABLED`. That is the mode skipping the observation. An observed missing permission on the default command is `BLOCKED_VERIFIER_PERMISSION`. A failed programmatic check, such as settings that do not match the run effective model, is still `PRODUCT_FAIL`.

`molly:verify` proves the installed `sifrious/molly` commit before it runs M04. The proven commit is `extra.molly-candidate.commit` when the package came from a candidate zip, or a clean `git HEAD` when the install is a checkout. `--candidate` has to be that commit. A different SHA is `CANDIDATE_MISMATCH` and the command exits 4 without running checks. A dirty checkout, or an install with neither an injected commit nor a git HEAD, is `CANDIDATE_UNVERIFIED` and the command exits 3 without running checks. The result includes `package_identity`: version, Composer reference, install path, whether that path is a symlink, the zip sha1 when Composer stored one (`dist_shasum_sha1`), the sha256 of this app's `composer.lock`, and the sha256 of `MOLLY_CANDIDATE_ARTIFACT` when that file exists.

`environment` records `MOLLY_HOME`, the database connection and database name, the queue connection, and the PHP binary, along with the operating system, parent process, bundle id, and machine. `--retry-native-ui` compares the operating system, PHP binary, parent process, bundle id, and machine.

`--task` and `--run` select the task and the run. One task in the project is used as that task. More than one task, and no `--task`, leaves the task checks `EVIDENCE_INCOMPLETE` with `TASK_NOT_SELECTED`. The same rule applies to runs (`RUN_NOT_SELECTED`). Molly does not pick the newest task or the oldest run.

When Bloom is already running, `molly:verify` and `molly_verify` read the same host facts. They do not launch Bloom. The process list is `ps -ax -o pid=,command=`. If more than one Bloom app is running, set `BLOOM_APP` to that app's path or bundle id. Molly does not take the first matching line. M04.1 passes when that process is the intended Bloom and `lsof` shows `MollySurfaces` loaded in its pid, or a supplied registration line says Molly registered surfaces for `sifrious.molly`. `plugin.json` and `enabled.json` on disk are not enough. If the plugin id is wrong, M04.1 is `PRODUCT_FAIL`. If the files are right and the load was not observed, M04.1 is `EVIDENCE_INCOMPLETE` (`PLUGIN_LOAD_NOT_OBSERVED`). M04.7 queries the selected task id and passes only when that query returns nodes and every node has source provenance. A node whose label is the word Task does not satisfy the check. M04.10 passes when `.molly/worker/worker.json` is a running `php artisan queue:work` process and Bloom is running. A stopped or stale worker does not pass. The task `worker_id`, which is the start process `hostname:pid`, is not that worker. M04.13 and M04.15 stay `EVIDENCE_INCOMPLETE` unless `host-incompat.log` or `host-broken.log` is a JSON record with `process.pid`, `host`, `plugin`, `candidate`, and `observed_at`, and the candidate is this run's commit. M04.13 then needs `loaded` false or an `api_version` other than 1. M04.15 needs `missing_bundle` or `missing_provider` true. M04.13 and M04.15 also pass when that recorded pid is absent from the process list and the Bloom process Molly sees is the same `.app` with `MollySurfaces` loaded. The `.app` path may contain a space, as in `Bloom Dev.app`. A pid that is still running, a future timestamp, or a different app stays `HOST_DIAGNOSTIC_NOT_OBSERVED`. A log that does not say that, including one that contains the word stable, stays incomplete. It is not a product failure. M04.16 stays incomplete unless `.molly/restart-state.json` has that provenance and two observations, one `plugin` and one `cli`, with different pids and timestamps. The task id has to match, and the Bloom pid Molly sees has to be the pid from the later observation. A pid change by itself is not a restart. When those observations disagree on the task id, M04.16 is `PRODUCT_FAIL`. M04.2, M04.3, and M04.12 still need the visible Bloom UI. A project listed by `molly:projects` does not prove the native project dialog. A JSON file that says a check passed is not evidence. If the Bloom process was not observed, M04.1 stays `BLOCKED_PREREQUISITE`. A missing Accessibility or Screen Recording permission does not change a product failure. If permission inspection did not run, the permission state stays `unknown`.

`molly:host-observe` is the writer for those host files. The Bloom plugin runs it after it shows a new or existing project, after the task list shows a task, and when the home screen opens. A shell without `MOLLY_HOST_READER=plugin` is a CLI read. The command re-reads the project list, the task list, the running Bloom process, and the installed plugin files. It does not write a record for a fact it did not read.

`project` writes `acceptance-native/M04.2.json` or `M04.3.json` in that project, and only when the reader is the plugin and `molly:projects` lists the directory as `new` or `existing`. New Project records the new app. `molly:verify` reads `M04.2.json` in the project it was given, and, when that file is absent, in a project listed with source `new`. `task` writes `acceptance-native/M04.12.json` for a task `molly:tasks` actually returns, and only for the plugin reader. It also stores that read in `.molly/restart-state.json` with source `plugin`. Each check file names a source artifact in the same directory. The artifact has to repeat `candidate_sha` and `actual`. A check file whose artifact does not is `COMPILED_HOST_NOT_OBSERVED`. `--permissionless` does not read these files, so the same record stays `NATIVE_OBSERVATION_DISABLED` in that mode.

`diagnostics` writes `host-incompat.log` when Bloom is running, `MollySurfaces` is not loaded in that process, and the installed `plugin.json` `apiVersion` is not 1. It writes `host-broken.log` when that plugin's `Surfaces.bundle` binary or `MollySurfaceProvider` entry is missing. A loaded plugin at apiVersion 1 with both files present writes neither log. `restart` appends one `plugin` or `cli` read of a listed task, with that Bloom pid and the time. The place in the `reads` list says which read came first, not the time. M04.16 passes when those two reads name the same task, use different pids, and the later pid is the Bloom process `molly:verify` sees. Two plugin reads, or one read, stay `RESTART_PERSISTENCE_NOT_OBSERVED`.

`molly:host-scenario` changes the installed plugin under `BLOOM_PLUGINS_DIR` (or `~/Library/Application Support/Bloom/Plugins`) and can put it back. It does not write the host logs. `molly:host-observe diagnostics` does that after the files are actually staged.

```bash
php artisan molly:host-scenario stage incompat --json
php artisan molly:host-scenario stage broken --json
php artisan molly:host-scenario restore --json
```

`stage incompat` copies `plugin.json`, `Surfaces.bundle`, and `enabled.json` to `host-scenario-backup` under the Molly home (`MOLLY_HOME`, or `~/.molly`), sets the installed `apiVersion` to 2, and sets `surfacesBundle` to `Incompatible.bundle`. Bloom 1599f05f reads every `plugin.json` under `Plugins/`, skips `apiVersion` other than 1, and keeps the first manifest per id. On launch it rewrites `enabled.json` to the plugins it discovered, so an incompat launch leaves `["bloom.hello"]`. The backup stays outside `Plugins/`. Quit Bloom and open it again so the apiVersion 2 manifest is skipped, then run `molly:host-observe diagnostics` in the project. That writes `host-incompat.log`. The `MollySurfaces` binary stays in place. `diagnostics` writes `host-broken.log` only when `enabled.json` still lists `sifrious.molly`. If Bloom has removed that id, the command skips M04.15 with `PLUGIN_NOT_ENABLED` and does not write the log. A project, task, or restart record is skipped with `PLUGIN_NOT_ENABLED` or `PLUGIN_NOT_LOADED` unless the plugin is enabled and `MollySurfaces` is loaded. Another `plugin.json` under `Plugins/` with id `sifrious.molly` fails the stage with `SCENARIO_DUPLICATE_PLUGIN` before the install changes. `stage` also fails with `PLUGIN_NOT_ENABLED` when `enabled.json` does not list `sifrious.molly`. `stage broken` makes the same backup, then removes `Surfaces.bundle/Contents/MacOS/MollySurfaces`. Diagnostics can run while Bloom is still open. `restore` copies the plugin files and `enabled.json` back, and deletes the backup only after `plugin.json` is apiVersion 1, the binary is present, and `enabled.json` lists `sifrious.molly`. A backup left at `Plugins/sifrious.molly.scenario-backup` is restored from there. A second `stage` while a backup exists fails with `SCENARIO_ALREADY_STAGED` and does not touch the install. `restore` with no backup prints `not_staged` and exits 0. Quit Bloom and open it again after restore so it loads the plugin. `--plugins` selects another plugins directory. A missing `plugin.json`, an install that is not apiVersion 1, or a binary that is already missing fails before anything is changed.

`--project` selects the Laravel app whose projects, tasks, runs, settings, and host records are compared. Omit it and those comparisons stay `EVIDENCE_INCOMPLETE`.

`--check-permissions` reports the current permission state and does not run the checks. `--retry-native-ui` reruns only checks whose saved outcome is `BLOCKED_VERIFIER_PERMISSION`, and only when the candidate SHA and verifier environment still match the saved run. A mismatch leaves the saved evidence in place.

Each check outcome is one of `PASS`, `PRODUCT_FAIL`, `HARNESS_FAIL`, `BLOCKED_VERIFIER_PERMISSION`, `BLOCKED_PREREQUISITE`, `EVIDENCE_INCOMPLETE`, `NOT_RUN`, or `APPROVED_NA`. The M04 summary counts those separately. Two permission blocks and two passes do not make M04 a product failure, and `release_complete` stays false until every check in the run passed. `--json` is the document to read. The prose is not.

| Exit | Meaning |
| --- | --- |
| 0 | The requested checks finished with no product or harness failure and no incomplete evidence. |
| 1 | At least one check is `PRODUCT_FAIL`. |
| 2 | The verifier failed, for example a retry whose permission inspection did not run. The previous check results stay in place. |
| 3 | A prerequisite is missing, evidence is incomplete, native observation was skipped, or a permission blocks a check outside `--permissionless` mode. |
| 4 | The invocation is invalid, or `--retry-native-ui` refused to reuse the saved evidence. |

`--no-interaction` does not grant a permission and does not skip a macOS dialog. Use `--permissionless` for that. Evidence is written under `storage/molly/acceptance` unless you pass `--evidence`.

## Terminal output

In a color terminal, `molly:demo`, `molly:doctor`, `molly:setup`, `molly:glossary`, and `molly:preflight` draw with a small set of components built on Laravel Prompts: a `MOLLY` wordmark with a gradient and a tagline, section dividers, status rows (`✓` passed, `!` not verified, `✗` failed), key-value panels, tables that wrap at word boundaries, callouts, numbered steps, and a closing summary line. Tables never truncate a cell and no word is split. The layout fits 40 columns and up, and keeps the same measure on wide terminals. Steps show what is done and what comes next. They show no percentage.

Molly draws the components only when stdout is a color terminal. Every other run prints the output the command printed before the components existed, byte for byte: a pipe or a file, `--json`, `--no-ansi`, `NO_COLOR`, `TERM=dumb`, and `MOLLY_TUI=plain`. `tests/Feature/TuiCommandsTest.php` checks these runs against recorded output. The status glyphs differ by shape, so the rows read the same without color.

The components live in `src/Console/Tui`. A command asks for them with the `UsesTui` trait and gets nothing back when the terminal is not a color terminal.

## Exit codes

`0` means the command did what you asked; `1` means Molly reported a failure. A read command exits `0` even when the run it shows failed, so scripts should read the returned `status`, `ready`, or `retry_allowed` field as well. `molly:start` and `molly:retry` exit `0` only when the new run completed. `molly:verify` uses the exit codes in [Acceptance verification](#acceptance-verification). Read its JSON either way.

## Errors

A failed command prints its error on stderr, so stdout carries only the report. With `--json`, stdout still carries the JSON document with the error in it, and stderr gets one line in the form `CODE: message`. An unknown option or a missing argument fails with `ARGUMENTS_INVALID` in the same way, for the `molly:` and `clever:` commands. An error that has no Molly code is printed as `COMMAND_FAILED: message`.

`molly:create`, `molly:run`, `molly:import`, and `molly:story` check their own inputs before anything else. A missing prompt fails with `PROMPT_REQUIRED`, a missing story with `STORY_REQUIRED`, a missing `--test` with `TEST_REQUIRED`, a test file that does not exist with `PROTECTED_TEST_MISSING`, and a directory that is not a Laravel application with `WORKSPACE_INVALID`. A Laravel application has an `artisan` file and a `composer.json` that is valid JSON and requires `laravel/framework` in `require` or `require-dev`; a Git repository with only tests fails this check. `molly:run` reports these before it refuses a host without a sandbox, and `molly:import` reports them before it asks GitHub for the issue.

Some errors ask you to choose a value: `TEST_PROTECTED` and `SCOPE_REQUIRED` (files the task may change), `TEST_PATH_INVALID` (the Pest test), and `COMMIT_REF_INVALID` (a commit to review). On a terminal without `--json`, `molly:create`, `molly:run`, `molly:import`, `molly:story`, `molly:lock-test`, and `molly:review-commit` offer the choices with a prompt and continue with your answer. With `--json` or `--no-interaction`, the message lists the choices and ends with `Run: COMMAND`, and the JSON document adds `choices`, a list of `{value, label}` objects, and `rerun`, the command with the first choice filled in. MCP tools and `GUIDE_SOURCE_NOT_FOUND` list the choices in the message.

After a test-authoring run, `molly:start`, `molly:retry`, and `molly:task` print the authored test check and the next command. With `--json`, the run report holds the check in `report.authored_test`, `molly:task` adds `authored_test`, and all three add `next`, an object with `command` and `reason`. `molly:lock-test` fails with `AUTHORED_TEST_BROKEN` when the test cannot run; its JSON document adds `authored_test` and `next`. See [Troubleshooting](../troubleshooting.md#the-authored-test-cannot-run).

`molly:story` fails with `SCOPE_EMPTY` when the model names no file the implementation may change, and saves no task. `molly:lock-test` fails with `SCOPE_REQUIRED` when the task has no derived files and no `--file` was given; the message includes a command to run. See [Troubleshooting](../troubleshooting.md#the-story-has-no-implementation-files).

`molly:check INPUT OUTPUT` is internal to the parallel check runner. It takes no `--json` flag; it reads its input file and writes its result to the output file. Do not call it.

## Related

- [Tasks](../tasks.md)
- [Configuration](configuration.md)
- [Troubleshooting](../troubleshooting.md)

## Seam instructions and verification

`molly:seam OPERATION` exposes the shared instruction-pack workflow. Operations are `list`, `inspect`, `compare`, `validate`, `plan`, `preview`, `write`, `advance`, `status`, `report`, `cancel`, `resume`, `acknowledge`, `graph` and `coverage`. Use `--json` for structured results. `--workspace` defaults to the application root.

Pack operations take `--seam=PACKAGE/SEAM`. Validation and planning take `--contract=JSON_FILE`; planning also takes a completed `--plan=ID`. Revision operations take `--revision=ID`. Writing and advancing require the reviewed `--digest=SHA256`. Advance takes `--step=ID` and `--key=REQUEST_KEY`, and optionally `--actor=author|implementer|verifier|coordinator`. Without `--wait`, it returns a queued run ID. Reuse a request key after a lost response; use a new key for a failed step's retry.

`graph` is read-only. It takes `--workspace` and an optional `--revision=ID`, and prints the [seam graph](../seams.md#seam-graph). Without `--json` it prints a short summary.

`coverage` is read-only. It prints the [coverage matrix](../seams.md#coverage-matrix): cell counts by language and disposition, the five coverage checks and the work queues. `--seam=MME-6433` takes a catalogue ID and `--family=routing-validation-auth` a family ID; either adds the matching cells. `--json` returns the same result as the `molly_seam_read` tool with the same arguments. It exits `1` when a check fails.

`molly:seam-explore` shows the same graph as screens you can read: the catalogue overview, one seam with `--seam=MME-6433`, and, with `--revision=ID`, the revision, its contract, its steps and its Tarpit review. In a color terminal it asks which section to show and moves between them with the arrow keys until you choose `quit`. Piped, non-interactive and `NO_COLOR` runs print every section once without color. `--section=NAME` prints one section, `--width=COLUMNS` sets the measure (38 to 96 columns), and `--json` prints the view the screens are drawn from. It changes nothing; see [Seam explorer](../seams.md#seam-explorer).

Acknowledgement requires `--candidate-digest`, `--evidence-digest` and `--recipient`, in addition to revision and digest. Human test locking still uses `molly:lock-test TASK --approve`. MCP cannot approve it. See [Editable seam instructions](../seams.md) for the executable example and resource templates.

## Tuitor lessons

| Command | What it does |
| --- | --- |
| `molly:lesson [SUBJECT] [--json]` | Names the Tuitor lesson for a Tarpit check from `A` to `G` or a catalogue seam ID such as `MME-6461`, and checks it against the local Tuitor packs. Without a subject it lists every entry. |
| `molly:lesson --revision=ID --finding=KEY [--workspace=PATH] [--json]` | Names the lessons for one saved Tarpit finding: its code and the seam its revision implements. |

The command reads only pack folder names and file hashes, sends nothing, and exits 0 when Tuitor is not installed. See [Tuitor lessons](../lessons.md).
