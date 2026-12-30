# Molly

Molly makes a small change to a Laravel application and proves it with Pest before the task can be called done. You name the change, the files the model may edit, and the Pest test that must pass. Molly asks a local model for the change, applies it, runs the test, reviews the diff for needless complexity, and records the evidence. Pest and that review decide whether the work passed.

Molly runs from Artisan and has a local web page for the same records. You can use it without Bloom, the optional macOS app.

The same repository also holds Molly's Rust workspace in `crates/`, with the `molly-core` command for a standalone task loop and an independent verifier. See [Rust workspace](#rust-workspace).

## Install and run the demo

Molly needs PHP 8.3 or later with the DOM, PDO, and PDO SQLite extensions, a Laravel 12 or 13 application, Pest, Git, and a working database connection. Molly is a development dependency, so `composer install --no-dev` leaves it out of production. Molly is not on Packagist yet.

`v0.2.0` is not tagged. `composer require --dev sifrious/molly:^0.2` fails until that tag exists. Until then, install a checksummed candidate zip: one commit packaged for Composer, with its SHA-256 in `candidate.json`. The zip for the Bloom result in [Status](#status) is release candidate 18, commit `6bb6fb26`, version `0.2.0-RC18`. From a checkout of this repository:

```bash
bin/molly-candidate 6bb6fb26 0.2.0-RC18 --out ~/molly-acceptance/0.2.0-RC18
```

That command writes `sifrious-molly-6bb6fb26.zip` and `candidate.json`. The zip is 693,843 bytes. Its SHA-256 is `c80fe219af360fdc83ae2a032ef04f8221157a8068af878f6e496e864756f820`. Compare the file with the `sha256` field in `candidate.json` before you install it. [Install the candidate](docs/acceptance/README.md#install-the-candidate) describes the same files.

Add Molly's local files to `.gitignore`. `php artisan molly:project-init` adds both lines when they are missing, and it leaves a candidate that is already installed in place.

```gitignore
.molly/
/storage/molly/
```

From the Laravel application root:

1. Install Pest when `vendor/bin/pest` does not exist. New Laravel 12 and 13 applications ship PHPUnit. The first command drops that requirement without updating yet. The second installs Pest and lets Composer choose the PHPUnit version Pest needs. `--init` writes `tests/Pest.php`.

   ```bash
   composer remove --dev phpunit/phpunit --no-update
   composer require --dev pestphp/pest:^4.7 pestphp/pest-plugin-laravel:^4.1 -W
   ./vendor/bin/pest --init
   ```

2. Commit the application when `git rev-parse HEAD` fails. Molly records the commit each task starts from, and it never runs `git init` or commits for you. Without a commit, `molly:demo` stops with `WORKSPACE_NOT_GIT` and writes nothing.

   ```bash
   git init
   git add -A
   git commit -m "Start"
   ```

3. Point Composer at the directory that holds the zip, and require the version from `candidate.json`. Use your own directory and version when they differ from this example.

   ```bash
   composer config repositories.molly-candidate artifact ~/molly-acceptance/0.2.0-RC18
   composer require --dev sifrious/molly:0.2.0-RC18
   ```

4. Publish Molly's config and migrate. Migrate uses the application's database connection.

   ```bash
   php artisan vendor:publish --tag=molly-config
   php artisan migrate
   ```

5. On a Mac, choose how the writer and Pest are isolated. The Linux sandbox uses Landlock, which macOS does not have, so doctor reports `sandbox_unavailable` and `molly:start` refuses to run. Either run them in a Linux container of an image you build, with Landlock inside:

   ```bash
   docker build --build-arg PHP=8.4 --tag molly-verifier vendor/sifrious/molly/docker/verifier
   ```

   ```dotenv
   MOLLY_SANDBOX_CONTAINER=molly-verifier
   ```

   Each writer or Pest container allows 128 processes and 768 MiB of memory, with swap capped at the same 768 MiB. Docker has to share the folders of the application and the workspace; Colima shares your home folder. Or turn isolation off for a checkout you trust:

   ```dotenv
   MOLLY_SANDBOX_ALLOW_UNSAFE=true
   ```

   Run `php artisan config:clear`. The doctor command in the next step reports `sandbox_container` or `sandbox_unsafe_override` for that check. Without the container, the writer and Pest run with your user's permissions; Molly still refuses a change outside the files you allowed. Every run report says which isolation was active. On Linux, skip this step. [Getting started](docs/getting-started.md#macos-and-the-sandbox) explains both, and what Docker must share.

6. Install [Ollama](https://ollama.com) 0.34.4 and let Molly choose a model. `molly:preflight` measures this Mac and decides which approved model fits: `gpt-oss:120b-code` on a 96 GB Mac, `gpt-oss:20b` on a Mac with 16 GB or more, or no fit. It downloads nothing. When a run would refuse a model that is already installed, preflight says `memory_unavailable` and selects nothing. `molly:install-model` shows the download size, asks before it downloads, and checks that the model can do a Molly task. Replace `MODEL` with the name it prints. `molly:setup` writes `MOLLY_AGENT` and `MOLLY_LOCAL_MODEL` to `.env`. `molly:doctor` prints `Molly is ready.` when the database, Pest, the model, and the sandbox check out. Doctor reports `model_exceeds_memory` when the model plus `molly.memory.headroom_gb` is larger than the memory preflight measured, and a run refuses that model with `MODEL_MEMORY_INSUFFICIENT`. [Ollama](docs/ollama-quickstart.md) explains the choice.

   ```bash
   php artisan molly:preflight
   php artisan molly:install-model
   php artisan molly:setup --agent=ollama --model=MODEL
   php artisan config:clear
   php artisan molly:doctor
   ```

7. Scaffold the demo and start it. `molly:demo` writes `app/Greeting.php`, a failing Pest test at `tests/Feature/GreetingTest.php`, and a task named `demo-greeting`. It does not call the model. `molly:start` asks the model for the change, applies it, runs the test, and prints a run ID.

   ```bash
   php artisan molly:demo
   php artisan molly:start demo-greeting
   ```

8. Read the result before you keep it. Molly does not commit anything. If the run failed, `php artisan molly:retry demo-greeting` starts another attempt. A task may make three attempts.

   ```bash
   php artisan molly:show RUN_ID --verbose
   git diff
   vendor/bin/pest
   ```

After `v0.2.0` is tagged, install the release with these lines in place of step 3:

```bash
composer config repositories.molly vcs https://github.com/sifrious/molly
composer require --dev sifrious/molly:^0.2
```

## Your own task

`php artisan molly:create` asks what should change, which Pest test must pass, and which files Molly may edit. Creating a task saves it and does not call the model. Start it with `php artisan molly:start TASK`.

## Local journal and glossary

Molly maintains two small, human-readable Markdown artifacts per project, under `.molly/`:

* `.molly/JOURNAL.md` — a chronological build/run journal. Molly appends a dated entry for meaningful task/run lifecycle changes: task created or imported from GitHub, selected component snapshot / before state, loop/profile selected, execution target / Orb chosen, parallel branches started or joined, provider/model actually used, Pest todos/tests generated and their verification result, component/source changes detected, Tarpit/Laravel review findings and resolution, human approval decisions, PR/issue created or updated, and the final result / remaining unresolved work.
* `.molly/GLOSSARY.md` — a living, deduplicated, alphabetical glossary of project terms, contracts, packages, commands, states, and architecture concepts. Existing terms are updated rather than duplicated, and aliases are recorded explicitly when terminology changes.

Both files are local project state. `.molly/` is added to the project `.gitignore` by default, and Molly never stages or commits these files automatically. To version them, opt in explicitly:

```dotenv
journal.track_in_git = true
```

When tracking is enabled, Molly may remove only its own `.molly/` ignore rule and never rewrites unrelated `.gitignore` content. Different projects keep independent journals and glossaries even when they use the same Orb or local runtime.

Project-local configuration:

* `journal.enabled` — turn journal/glossary maintenance on or off (default: on).
* `journal.path` — journal path (default: `.molly/JOURNAL.md`).
* `journal.glossary_path` — glossary path (default: `.molly/GLOSSARY.md`).
* `journal.track_in_git` — track the files in Git (default: false).
* `journal.max_verbosity` — maximum journal verbosity.
* `journal.events` — which event categories write entries.
* `journal.ai_summaries` — allow AI-assisted summaries (default: off).
* `journal.retention` — retention/rotation policy for very large journals.

Entries are derived from structured task/run events, never raw model transcripts, and never include secrets, tokens, private credentials, or full provider payloads. Remote Orb runs return structured journal/glossary update events to the project host; Orbs never diverge the project journal, and replayed events do not create duplicate entries.

## Rust workspace

The Rust workspace needs Rust 1.85 or later. It builds on its own; the Laravel package in `src/` does not need it.

```bash
cargo build --workspace
```

| Crate | What it is |
| --- | --- |
| `molly-core` | The `molly-core` command, which puts the capabilities below behind one binary. When `MOLLY_RUST_CORE` names this binary, the Laravel package calls `molly-core call` for those capabilities and falls back to its own PHP code otherwise. |
| `molly-run` | The standalone task loop. One structured task runs end to end with no PHP: the task and workflow are frozen, a model proposes the new contents of the authorized files, and the independent verifier decides. The model is a local Ollama one unless a route chooses another. Runs are durable, so a run that is killed resumes, and `journal.jsonl` is the only record of a run. |
| `molly-verify` | The independent verifier. It is a separate authority from the task loop, calls no model, and checks the candidate diff against the frozen base: a non-empty diff, the write scope, protected files, and the project's own test commands. On macOS its commands run under `sandbox-exec`. |
| `molly-gate` | Human gates and the `molly-gate` command. A person locks a test after it fails for missing behavior (the RED baseline), approves a run's files by their exact digest, and records choices and project decisions. Each decision is a line in a hash-chained log at `~/.molly/gate/decisions.jsonl` that only a person's command at a terminal writes. `molly-gate check` refuses a run with exit 6 until its gates hold. |
| `molly-knowledge` | A library with a native SQLite knowledge store at `.molly/knowledge.sqlite`, three independently versioned graph namespaces (`framework`, `application`, and `work`), further graphs that a workspace registers under `<name>:<workspace_id>`, framework documentation pinned to the exact package version in `composer.lock`, and the versioned evidence pack `molly.evidence_pack.v2`. Framework documentation is kept per workspace, and retrieval checks the stored digests and reports stored content that no longer matches. `molly-core knowledge` writes it and says what it holds, `molly-core ask` reads it, and `molly-core run` puts every graph and the reusable structures they hold into the prompt. |
| `molly-route`, `molly-provider`, `molly-tarpit`, `molly-loop` | The router that picks a tier and a provider for an attempt, the model providers (Ollama, the Claude command and the metered API), the Tarpit review before and after a change, and the [loop records](docs/rust/loop.md). |
| `molly-bloom`, `molly-complexity`, `molly-mcp`, `molly-phpjson`, `molly-redaction`, `molly-seams`, `molly-settings` | Ports of Laravel-package capabilities: the Bloom task contract, complexity measurements, MCP server pieces, PHP-compatible JSON, secret redaction, the seam catalogue, and the settings store with the task and project journal export. |

`molly-core` takes these commands:

```text
molly-core call                                  Read one molly-core/1 request on stdin, print one result.
molly-core capabilities --json                   List the capabilities this binary serves.
molly-core clever line-count --profile <profile> <path|->
molly-core clever scan|owned-diff|welds|lonely-files|hotspots --enable [--json] [--root <dir>] [--report <file>]
molly-core verify --repo <dir> --base <sha> --candidate-base <sha> --task <task.json> --diff <file> --out <dir>
molly-core verify --red --repo <dir> --base <sha> --task <task.json> --out <dir>
molly-core run --task <task.json> --workflow <workflow.yaml> --evidence <dir> [--ollama <url>] [--consent <consent.json>] [--knowledge <sqlite>] [--workspace-id <id>]
molly-core show <run-id> [--state <dir>] [--evidence <dir>] [--json]
molly-core serve [--state <dir>] [--evidence <dir>] [--port <n, default 8790>] [--addr <loopback ip>]
molly-core mcp [--workspace <dir>] [--package-root <dir>] [--database <sqlite>] [--knowledge <sqlite>] [--tuitor-packs <dir>]
molly-core knowledge index application [--revision <sha> [--ref <name>] [--previous <sha>]] [--store <path>] [--workspace <dir>] [--workspace-id <id>]
molly-core knowledge status [--expect <sha>] [--store <path>] [--workspace <dir>] [--workspace-id <id>]
molly-core knowledge history [--limit <n>] [--files <n>] [--store <path>] [--workspace <dir>] [--workspace-id <id>]
molly-core knowledge pack --request <request.json> [--store <path>] [--json]
molly-core ask --request <ask.json> [--store <path>] [--workspace <dir>] [--package-root <dir>] [--json]
molly-core seams list [--workspace <dir>] [--package-root <dir>] --json
molly-core seams show [--seam <id> | <id>] [--workspace <dir>] [--package-root <dir>] --json
molly-core seams coverage [--seam <id>] [--family <id>] [--workspace <dir>] [--package-root <dir>] --json
molly-core settings [--json] [--agent <name>] [--model <name>] [--max-attempts <n>] [--timeout <s>] [--test-timeout <s>]
molly-core settings-set --patch <json> [--json]
molly-core journal [task] [--project] [--workspace <dir>] [--database <sqlite>] [--json]
molly-core demo [--workspace <dir>] [--target php|rust] [--json] [--render]
molly-core bloom-contract <task> --workspace-id <uuid> --branch <branch> --base-sha <sha> [--workspace <dir>] [--database <sqlite>] [--owner <owner>] [--name <name>] [--acceptance-test-id <uuid>] [--json]
molly-core swarf-handoff intake --input <handoff.json> [--workspace <dir>] [--before-screenshot <png>]... [--state <dir>] [--outbox <dir>] [--bundle <dir>] [--json]
molly-core swarf-handoff verify-return --input <handoff.json> --patch <patch.json> [--workspace <dir>] [--before-screenshot <png>]... [--after-screenshot <png>] [--state <dir>] [--outbox <dir>] [--bundle <dir>] [--json]
molly-core swarf-handoff interrupt|resume|cancel|retry --state <dir> --key <idempotency_key> [--outbox <dir>] [--bundle <dir>] [--json]
molly-core swarf-handoff verify-bundle --bundle <dir> [--state <dir>] [--json]
molly-core --version
```

`molly-core clever scan` runs the four Clever probes on a directory and writes the same report file as `php artisan clever:scan`. The single-probe commands match `clever:owned-diff`, `clever:welds`, `clever:lonely-files` and `clever:hotspots`. Pass `--enable` to measure: the production refusal is a decision of the Laravel host, so the binary measures only when told to. See [Clever probes in Rust](docs/rust/clever-probes.md) for the flags, the report, and the PHP parity checks.

`molly-core knowledge index application --revision <sha>` indexes the PHP and Rust files of exactly one commit into the knowledge store, whatever is changed or checked out. `knowledge status` prints which revision the store holds, and `knowledge history` which files the last indexes changed. See [Index your application's code](docs/knowledge-graph.md#index-your-applications-code).

`molly-core knowledge pack` and `molly-core ask` compile the read-only three-graph evidence pack; `ask` also checks a candidate answer's citations. An `ask` request with a `seams` object adds `seam_guidance`: the applicable seam packs for the project in `--workspace` with digest, precedence, compatibility and executable status, the native Laravel idiom cited from installed-version docs, advisory Tarpit and Clever evidence from the cited spans, and an optional draft handoff. It writes nothing and approves nothing. See [Seam guidance in Ask](docs/amp-engineering-skill.md#seam-guidance).

`molly-core mcp` serves the read-only Molly MCP tools over stdio, as newline-delimited JSON-RPC, with the names, input schemas and output of `php artisan mcp:start molly`. It lists `molly_guide`, `molly_knowledge`, `molly_connections`, `molly_lesson`, `molly_seam` and `molly_seam_read`, the resources `molly://seams/{package}/{seam}` and `molly://seam-runs/{revision}`, and the prompt `seam-instructions-prompt`. `molly_plan`, `molly_task` and `molly_verify` start or change runs and stay on the PHP server until MOLLY-RUST-11. `molly_seam` keeps PHP's destructive flag, and its `plan`, `write`, `advance`, `cancel`, `acknowledge` and `resume` operations fail closed with `SEAM_OPERATION_UNAVAILABLE`. `--workspace` names the Laravel application (default: the current directory), `--package-root` the Molly checkout that holds `resources/` (default: the checkout the binary was built from), `--database` the application's SQLite file for saved tasks and seam revisions (default: `DB_DATABASE`, then `database/database.sqlite`), `--knowledge` the knowledge store (default: `MOLLY_KNOWLEDGE_DATABASE`, then `.molly/knowledge.sqlite`), and `--tuitor-packs` Tuitor's packs folder. The Laravel major version for `molly_knowledge` comes from the workspace's `composer.lock`. `molly_connections` reads saved links only: without `stored=true`, a task that has linked Amp threads returns `AMP_PROBE_UNAVAILABLE` instead of probing Amp. `status`, `report` and `preview` compare a saved revision's candidate environment digest, which covers the PHP version, the SHA-256 of the PHP binary and the loaded PHP extensions, so the Rust server runs `php` from `PATH` once to read them. Without `php`, those operations fail closed. The server does not answer `completion/complete`, `server/discover`, `subscriptions/listen` or requests that carry the 2026-07-28 `_meta` members. The official `rmcp` SDK was evaluated and not used; the reasons are in the crate documentation of `crates/molly-mcp/src/server.rs`. The test `crates/molly-mcp/tests/php_parity_stdio.rs` sends one request list to both servers and compares every response line byte for byte, and it skips with a message when the PHP oracle (`vendor/bin/testbench`) is not installed.

`molly-core seams` reads the seam catalogue and the instruction packs and writes nothing. `seams list` prints what `php artisan molly:seam list --json` prints: every bundled and application pack, and the catalogue of 155 seam types. `seams show <id>` prints what `molly:seam inspect --seam=<id> --json` prints when `<id>` is a pack ID such as `laravel-framework/commands`, and what `molly:seam coverage --seam=<id> --json` prints for any ID without a slash, such as a catalogue `source_guide_id`. `seams coverage` prints the coverage projection, optionally filtered by `--seam` or `--family`. All three require `--json` and match the PHP output byte for byte, including the error document on stdout and the `CODE: message` line on stderr when a command fails. `--workspace` names the application that holds `composer.lock` and `resources/molly/seams` (default: the current directory), and `--package-root` the Molly checkout that holds `resources/seams` (default: the checkout the binary was built from). `seams coverage` exits 1 when its status is not `pass`. `crates/molly-core/tests/seams_cli.rs` runs the PHP command and the Rust command on the same inputs, and `crates/molly-seams/tests/php_corpus.rs` runs more than 300 valid and invalid packs, schemas, PHP sources and workspaces through `src/Seams` and through `molly-seams`. Both skip with a message when `vendor/bin/testbench` or `php` is missing. Limits: schema error messages come from the `jsonschema` crate and can differ from Opis, so those cases compare the accept or reject decision and the error code. The graph projection is ported for the no-revision path only; `molly:seam graph --revision`, `plan`, `write`, `advance` and the test adapters stay in PHP.

`molly-core knowledge pack` and `molly-core ask` compile the three-graph evidence pack from `.molly/knowledge.sqlite` through a private copy of the store, and `ask` checks a cited candidate answer with `molly.citation_check.v1`. Neither writes the store or the workspace or calls a model. [Ask parity](docs/rust/ask-parity.md) runs the three cited Laravel investigations through `ask` and the `molly_engineering_check` MCP tool on frozen Laravel 12 and 13 projects, compares the records PHP and Rust read from the same store, and lists which capabilities each runtime supports. PHP has no Ask compiler and reports `unsupported`.
`molly-core settings`, `settings-set` and `journal` do what `php artisan molly:settings`, `molly:settings-set` and `molly:journal` do, over the same files. `settings` and `settings-set` read and write `$MOLLY_HOME/settings.json` (or `~/.molly/settings.json`) in the format `SettingsStore` uses: the same validation, `SETTINGS_UNKNOWN_KEY` for a key that is not a setting, the file replaced through a private temporary file with mode 0600 in a home folder with mode 0700, and `SETTINGS_UNWRITABLE` for a read-only file. The `effective` values of `settings` layer the saved values under an application layer that takes `MOLLY_AGENT` and `MOLLY_LOCAL_MODEL` from the environment, as `config/molly.php` does, and `--agent`, `--model`, `--max-attempts`, `--timeout` and `--test-timeout` for one call. `journal <task>` writes `<workspace>/.molly/journal/<task-id>.md`, and `journal --project` writes `.molly/JOURNAL.md` and the managed section of `.molly/GLOSSARY.md`, with the file checks, the compare-and-swap replace, the `.molly/.gitignore` rule and the redaction (secrets are replaced before the Markdown is escaped) of `ExportTaskJournal`. It reads saved tasks, runs and lifecycle events from the application's SQLite database, which it opens read-only and never writes: `--database`, else `DB_DATABASE`, else `<workspace>/database/database.sqlite`. `--json` output, the files, exit codes and the last stderr line match PHP, and so does the human output of the three commands. Limits: dates print as UTC, as in an application whose `app.timezone` is its default; a workspace `.env` file that uses variable interpolation fails the export with `REDACTION_UNSUPPORTED` instead of being guessed at; a report section of the wrong type, such as `probes` holding a string, stops the export with the same `foreach() argument must be of type array|object` message PHP raises, and the wording of that message follows PHP 8.3 and later. `crates/molly-core/tests/settings_cli.rs` and `crates/molly-core/tests/journal_parity.rs` run the PHP command and the Rust command on the same fixture, with PHP writing for Rust to read and Rust writing for PHP to read, and compare the written files byte for byte and by mode. `crates/molly-core/tests/journal_golden.rs` compares Rust with the PHP output committed under `crates/molly-core/tests/fixtures/task_journal/`. The parity tests skip with a message when `vendor/bin/testbench` or `php` is missing.

`molly-core demo` and `molly-core bloom-contract` do what `php artisan molly:demo` and `molly:bloom-contract` do, for a committed Git checkout with no PHP or database. `demo` runs the same Git checks before writing anything, adds `.molly/` to `.gitignore`, writes `app/Greeting.php` and `tests/Feature/GreetingTest.php` byte for byte as `molly:demo` writes them (or, with `--target rust`, a `greeting/` Cargo crate with a protected integration test), and saves the `demo-greeting` task in `.molly/tasks/demo-greeting.json`. A second run keeps the files and the task. `bloom-contract` reads a task from the application's SQLite database when it holds the task, else from `.molly/tasks`, applies the `PROTECTED_TEST_MISSING` and `TEST_PROTECTED` guards, redacts the request, and writes `.molly/bloom-contract.json` with the bytes of `TaskContract::toJson()` and mode 0600. Limits: the contract accepts only a Pest test under `tests/`, so a `--target rust` task is refused with `CONTRACT_FIELD_INVALID`; `molly:start` does not see a task that `molly-core demo` saved. [The demo task and the Bloom contract in Rust](docs/rust/demo-and-bloom-contract.md) lists the options and the parity tests.

`molly-core swarf-handoff` gates a `sifrious.swarf-comment-handoff` v1 document and checks the patch Molly returns for it. `intake` refuses a handoff unless the grant, the confirmed scope, the before PNG of every pin and a clean Git checkout at `project.base_revision` all pass, and stores one run per `idempotency_key`. The state, outbox and bundle directories are never written through a symbolic link: a link at a sink root, at a directory inside it or at a file it writes stops the command before the first write. `verify-return` reads the changed paths from `diff_text`, refuses protected files and paths outside `allowed_files`, and requires the before and after PNGs and a sha256 evidence digest for each `PASS`. `interrupt`, `resume`, `retry` and `cancel` move a stored run, and `verified` and `cancelled` are final. `verify-bundle` checks a bundle's receipt, transcript, outbox event, screenshots and state record, and exits 1 when one fails. Limits: the receipt is an unkeyed sha256, and `verify-return` does not apply the diff or run the criteria. [The Swarf comment handoff](docs/rust/swarf-handoff.md) lists the gates, the refusal codes and the limits.

`molly-core run` reads the knowledge store first: `--knowledge`, else `MOLLY_KNOWLEDGE_STORE`, else `knowledge.sqlite` in the folder above `--state` (`.molly/knowledge.sqlite`, where `molly-core knowledge` writes it), else `$MOLLY_HOME/knowledge.sqlite` when `MOLLY_HOME` is set. `--knowledge` and `MOLLY_KNOWLEDGE_STORE` must name an existing file, or nothing runs. With a store, the run freezes one evidence pack from every graph of the workspace before the first model request, and the prompt lists the reusable structures those graphs found. A workflow that asks for graph retrieval is refused without a store and ends `NOT_RUN` without a model request when a graph is missing, stale or invalid. A lexical workflow without a store runs as before and records `"knowledge": {"store": "absent", ...}` on its `started` journal entry. See [What `molly-core run` reads](docs/knowledge-graph.md#what-molly-core-run-reads).

Without `--handoff`, `molly-core run` asks only a local Ollama on a loopback `http://` URL. With `--handoff` and `--routing`, the route can send a stage to Claude through the `claude` command. `MOLLY_PROVIDERS`, in the environment or in `.env` in Molly's home, limits which providers a run may contact: see [Providers](docs/providers.md). The same `--run-id` resumes a killed run or replays a finished one. Before the model is asked, it checks the machine: writable directories, the sandbox of the verifier, the programs of the commands and PHP, and for a PHP task `vendor/` against `composer.lock`, packages of a `path` repository that the tests load, built Vite assets and the database of the tests, and right before the first request, the model in Ollama. A check that fails ends the run with `NOT_RUN`, exit code 3, no model request, and a code such as `linked_package_missing` in the `preflight` list of the summary. [What a run checks before the model is asked](docs/rust/preflight.md) lists the checks, the codes and their limits. `molly-core show` prints one persisted run's stages, and `molly-core serve` is a local dashboard of persisted runs that listens on loopback only. It changes no run, and it can save custom loop steps, index a graph and ask a model about a step. [Molly first](docs/operating/molly-first.md) describes what the loop takes today, and [the Rust notes](docs/rust/README.md) index [the run journal](docs/rust/command-journal.md), [the dashboard](docs/rust/dashboard.md), and [how the verifier contains the commands of a task](docs/rust/verifier-isolation.md).

`molly-core verify --red` runs the task's commands on the unpatched base and exits 0 only when a protected test fails there. A workflow with a `verification.red` stage makes `molly-core run` an [atomic task](docs/rust/atomic-tasks.md): RED and an approved, locked test contract come before the first model request, and the protected files keep the locked digests through the apply and the GREEN verdict. The three standalone Rust fixtures in `crates/molly-run/fixtures/standalone` and `cargo test --offline -p molly-core --test standalone_coverage` show it end to end.

A task with a `workflow` section is a [single dispatch](docs/rust/workflow-dispatch.md) of Burdgen's `molly.atomic-workflow.v1`: one `molly-core run` proves RED on the original source, freezes the contract, and at a human boundary stops with `AWAITING_APPROVAL` (exit 3) without asking the model. The same run id with `--consent` resumes it to GREEN and writes `workflow/receipt.json`, which binds the RED record, the frozen contract, the approval and the verdict by their digests. A RED that does not prove every pinned test failing ends with `RED_NOT_PROVEN`, and a consent for another contract is refused with exit 2.

## Documentation

Start with [Getting started](docs/getting-started.md). Then:

- [Tasks](docs/tasks.md), [Verification](docs/verification.md), and [Troubleshooting](docs/troubleshooting.md)
- [Molly on its own](docs/standalone.md) and [Molly with Bloom](docs/bloom.md)
- [Tutorials](docs/tutorials.md), including [Pest todos from a GitHub issue](docs/github-todos.md), [a custom Laravel AI step](docs/customize-steps.md), and [two tasks at once, each in its own Git worktree](docs/execution-targets.md#run-tasks-on-two-local-orbs) (Molly calls each local worker an Orb)
- [Commands](docs/reference/commands.md), [Configuration](docs/reference/configuration.md), and [Providers](docs/providers.md), for a run that may ask only Claude or only local models
- [Editable instruction packs](docs/seams.md), for a controller or Artisan command test you can edit, the [coverage matrix](docs/seams.md#coverage-matrix) of every catalogue seam in PHP, Rust, Go and Java, and the [shared conformance cases](docs/seam-conformance.md) for controllers and commands with each language's recorded result
- [Tuitor lessons](docs/lessons.md), for the lesson that teaches a Tarpit check, a seam, or a finding
- [The Factory board](docs/web-interface.md#factory), a live page of every task and run by state that reads Molly's records, shows what a person approves by digest, and sends approvals and task commands to the actions that own them, and [the records it reads](docs/factory-contract.md)
- [Command log](docs/command-log.md), for a linked record of every task step and the sealed reports Molly sends to a needs-you hub

The full index is in the [documentation overview](docs/overview.md).

Maintainers routing a change through the local loop should start at [Molly first](docs/operating/molly-first.md). The Rust rebuild notes are indexed in [docs/rust](docs/rust/README.md).

## Status

Molly 0.2 is in prelaunch. The latest tag is `v0.1.3`, and these pages describe the current source, which you install from the candidate zip above until `v0.2.0` is published. From Artisan, that source can ask a local model for a small change, run the Pest test you named, and save the run. The Rust workspace on the same source adds the standalone `molly-core run` loop, the independent `molly-core verify` verifier, and the `molly-knowledge` SQLite store. The native Bloom checks (M04, the desktop app screens) passed 16 of 16 on release candidate 18, commit `6bb6fb26`. The Studio record is [pull request 130, comment 6161166682](https://github.com/sifrious/molly/pull/130#issuecomment-6161166682).

## Name and license

Molly is named for Molly Bloom in *Ulysses*, whose chapter begins and ends with yes. Molly's yes has to be earned: the Pest test has to pass. The seven review questions (Tarpit) and the before-and-after measurements (Clever) come from Mary Perry's Laracon US 2026 talk, [Cleverness Is A Loan](https://www.youtube.com/watch?v=vsxoaTgtyjw). Clever records numbers. It does not combine them into a score.

Molly is available under the [MIT license](LICENSE). See [SECURITY.md](SECURITY.md) for supported versions and private reporting.

## Contributing

This repository does not use GitHub Actions. `composer install` and `composer update` run `git config core.hooksPath .githooks`. The pre-commit hook validates `composer.json`, runs Pint on changed PHP files, checks documentation links, and runs Pest for staged test files. The pre-push hook then runs the jobs in `lefthook.yml`, including `cargo fmt`, `cargo clippy`, `cargo test --workspace`, and Pest on `tests/Unit` only. The full Pest suite is not a push gate. [Contributing](docs/contributing.md#run-the-checks) lists every job and the slower checks you run by hand.

See [AI ownership](docs/reference/ai-ownership.md) for what Molly keeps when it uses Laravel AI, and the checks to run when that package changes.

The standalone Rust task loop also has a [visual origin intake adapter](docs/visual-origin.md). The adapter checks a frozen sidecar against an existing task and trusted caller binding. Live dispatch integration remains unavailable.
