# Configuration

Molly's settings live in `config/molly.php` and `config/molly-complexity.php`, published with:

```bash
php artisan vendor:publish --tag=molly-config
```

The defaults suit a local development project. After changing `.env` or either file:

```bash
php artisan config:clear
php artisan molly:doctor
```

Restart queue workers after configuration changes.

## The settings you are most likely to change

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.agent` | `null` (`ollama`) | `ollama` or `amp`. Environment: `MOLLY_AGENT`. |
| `molly.model` | `null` | The default model name for the configured provider. For Ollama, the exact installed local model. Environment: `MOLLY_LOCAL_MODEL`. See [Model and provider through Prism](#model-and-provider-through-prism). |
| `molly.provider` | `ollama` | The default Prism provider. Environment: `MOLLY_PROVIDER`. |
| `molly.providers` | `null` (no limit) | The providers Molly may contact, as a comma-separated list. Environment: `MOLLY_PROVIDERS`. See [Allowed providers](#allowed-providers). |
| `molly.timeout` | `null` (`180`) | Seconds allowed for each model request. A request that runs longer fails with `PROVIDER_TIMEOUT`. |
| `molly.memory.headroom_gb` | `11` | Gigabytes (10^9 bytes) that must stay free beyond an Ollama model's size, both when the fit decision checks total memory and before Molly lets Ollama load the model. See [Memory](#memory). |
| `molly.test_timeout` | `null` (`120`) | Seconds allowed for the required Pest test. |
| `molly.max_attempts` | `null` (`3`) | Code-changing attempts in the current task scope, from 1 to 10; excludes seam verification requests. |
| `molly.repair.per_failure` | `3` | Failed code-changing runs in the current scope with the same failure fingerprint before Molly refuses another attempt with `REPAIR_BUDGET_EXHAUSTED`, from 1 to 10. `molly.max_attempts` still caps the total. |
| `molly.agent_bus.lease_seconds` | `120` | Seconds a claim lasts without renewal, from 30 to 3600. A running task renews its lease at every run step for the longer of this value and the model or Pest timeout plus 30 seconds, so a live run keeps its claim and a crashed one expires. |
| `molly.parallel_checks` | `true` | Run Pest and Tarpit at the same time. Set `false` without POSIX process groups. |
| `molly.max_files` | `8` | Writable files per task. The protected test is not counted. |
| `molly.max_file_bytes` | `65536` | Largest selected file or replacement. |
| `molly.sandbox.allow_unsafe` | `false` | Run without Landlock isolation. Environment: `MOLLY_SANDBOX_ALLOW_UNSAFE`. See [macOS and the sandbox](../getting-started.md#macos-and-the-sandbox). |
| `molly.sandbox.container` | `null` | The Docker image in which the writer and Pest run, with Landlock inside. Each container has a limit of 128 processes and 768 MiB of memory, with no extra swap allowance. Empty means no container. It wins over `allow_unsafe`. Molly never pulls or builds it. Environment: `MOLLY_SANDBOX_CONTAINER`. See [macOS and the sandbox](../getting-started.md#a-linux-container). |
| `molly.ui.enabled` | `false` | Enable the local web interface. Environment: `MOLLY_UI_ENABLED`. |
| `molly.gate.home` | `null` | The folder of the molly-gate decisions log the Factory reads to show an approval made in a terminal. Null reads `~/.molly/gate` of the account, as molly-gate does. No environment variable sets it, and the Factory never writes there. |
| `molly.ui.prefix` | `molly` | Route prefix for the web interface. |
| `molly.runs.paths` | `.molly/runs` under the base path | The folders where `molly-core run --state` keeps its runs, separated by commas. A path may start with `~` and contain `*`. The status bar and `/molly/status` read them. Loop Studio saves its custom steps in the first one without a `*`, or in the folder named by `MOLLY_STATE_DIR` when it is set, because a run reads the steps in its own `--state` folder. Environment: `MOLLY_RUN_PATHS`. |
| `molly.tickets.snapshot` | `docs/rust/ticket-graph.snapshot.json` | The Linear snapshot the ticket pages read, under the base path. Environment: `MOLLY_TICKET_SNAPSHOT`. |
| `molly.tickets.curated` | `scripts/linear/ticket-graph.json` | The curated order, milestones and acceptance criteria for the ticket pages. Environment: `MOLLY_TICKET_CURATED`. |
| `molly.tickets.project` | `null` | The Linear project snapshot the upcoming page reads. When it is `null`, Molly reads `MOLLY_HOME/linear/project.json`. Environment: `MOLLY_LINEAR_PROJECT`. |
| `molly.tickets.pull_request_url` | `https://github.com/sifrious/molly/pull/` | Prefix for pull request links on a ticket page. Environment: `MOLLY_TICKET_PULL_REQUEST_URL`. |

`null` in `molly.agent`, `molly.model`, `molly.timeout`, `molly.test_timeout`, or `molly.max_attempts` uses the setting saved for your machine, and without one the value in parentheses. A value here wins over the machine's. See [Which value a run uses](../settings.md#which-value-a-run-uses).

A task prompt may be up to 8,192 bytes. Raising the size limits does not add directories to the allowed list.

## Verification

Each verifier has a policy and a failure action:

| Setting | Default |
| --- | --- |
| `molly.verification.pest` | `required` |
| `molly.verification.tarpit` | `required` |
| `molly.verification.parallel_join` | `required` |
| `molly.verification.false_green` | `required` |
| `molly.verification_actions.pest` | `retry` |
| `molly.verification_actions.tarpit` | `retry` |
| `molly.verification_actions.parallel_join` | `retry` |
| `molly.verification_actions.false_green` | `fail` |

`retry` lets `molly:retry` make another attempt while attempts remain. `fail` ends the task. Pest and Tarpit stay required in every shipped configuration.

False-green detection is off until you enable it:

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.false_green.enabled` | `false` | Run the mutation probe after Pest passes. Environment: `MOLLY_FALSE_GREEN`. When off, runs record `false_green` as `NOT_RUN` and advisory, whatever `molly.verification.false_green` says. |
| `molly.false_green.max_mutations` | `2` | Files to stub, one at a time. |
| `molly.false_green.timeout_seconds` | `30` | Budget for each probe run. |

[Verification](../verification.md) explains what each verifier checks.

## Model and provider through Prism

Molly sends structured generation, review, story and readiness calls through [Prism](https://github.com/prism-php/prism). Both defaults are read from `config/molly.php`:

- `MOLLY_LOCAL_MODEL` sets `molly.model`, the global default model. The existing name is kept, so `.env` files written by `molly:setup` and `molly-core` continue to work.
- `MOLLY_PROVIDER` sets `molly.provider`, the Prism provider. When it is not set, Molly uses local Ollama.

```dotenv
MOLLY_PROVIDER=ollama
MOLLY_LOCAL_MODEL=your-installed-model
```

Molly can use any local or cloud model on any step or group. A step, a group and a workflow can each name a `provider` and `model` pair, and the first one that names a model wins:

1. The step.
2. The group that contains the step.
3. The workflow.
4. The run settings: the Orb, the task's overrides, the application with `MOLLY_LOCAL_MODEL`, the machine settings, and then the default. With no override, this is `MOLLY_PROVIDER` and `MOLLY_LOCAL_MODEL`.

An override that names a model but no provider uses `MOLLY_PROVIDER`. `ResolveModelTarget` resolves the pair, and `LocalOllama::promptFor()` sends it through Prism. Step and group agents (MME-10168) and the shared workflow config (MME-10164) can pass their settings to this call; the existing generation and review actions use the run settings until they do.

A cloud provider, such as `anthropic`, uses its own key and URL from Prism's configuration. Molly never switches to a cloud provider on its own. Ollama still has to be a local model on a loopback URL, and every provider must be allowed by `MOLLY_PROVIDERS` when that list is set. The Rust runner and Amp are unchanged.

```dotenv
# Only needed when a cloud provider is explicitly selected.
# ANTHROPIC_API_KEY=
# GEMINI_API_KEY=
# OPENAI_API_KEY=
```

## Allowed providers

`MOLLY_PROVIDERS` lists the providers Molly may contact, separated by commas:

```dotenv
MOLLY_PROVIDERS=claude,ollama
```

| Value | Allows |
| --- | --- |
| `claude-code` | Claude Code, through `molly-core` |
| `anthropic` | The Anthropic API, through Prism, `molly-core` or the question form of a run |
| `gemini` | The Gemini API, through Prism |
| `ollama` | The local Ollama API and its command-line tool |
| `amp` | The Amp command-line tool |
| `typesafe` | [Jev](#jev) requests to TypeSafe |
| `claude` | `claude-code` and `anthropic` |
| `all` | Every provider |

When the variable is not set or is empty, Molly limits nothing. Values are case-sensitive, and spaces around them are ignored.

The Laravel package reads the list from the configuration of its application. `molly-core` reads it from its own environment, and otherwise from a line of `~/.molly/.env`. See [The Molly env file](../providers.md#the-molly-env-file).

Molly checks the list before it sends a request or starts a process for a provider. It refuses a provider that is not on the list with `PROVIDER_NOT_ALLOWED` and never switches to another one. For Ollama that covers model prompts, downloads, version and model lists, and `ollama --version`. `molly:preflight` reports those facts as `unknown` with the reason.

The PHP loop writes only with `ollama` or `amp`. With `MOLLY_PROVIDERS=claude`, `molly:start` and `molly:run` refuse before they change a file. Use `molly-core run` with a Claude workflow instead.

An unknown value or an empty item, as in `claude,,ollama`, fails with `PROVIDERS_INVALID`, and Molly contacts no provider until you correct it. `molly:doctor` reports either problem as a failed check.

The question form of a run page and of `molly-core serve` follows the list too. A loopback endpoint counts as `ollama`, whatever serves it. A hosted endpoint is known by its key: `ANTHROPIC_API_KEY` counts as `anthropic` and `TYPESAFE_API_KEY` as `typesafe`. Any other hosted endpoint works only without a list. The Ask panel of the Bloom plugin reads the list with `molly:providers --json`. See [The Ask panel in Bloom](../providers.md#the-ask-panel-in-bloom).

The list does not grant permission to spend. A run that uses a metered API also needs [`usage.allow_metered`](../settings.md#what-is-in-it). The question form does not check that setting, as before. After a change, run `php artisan config:clear` and restart the queue worker. See [Providers](../providers.md) for the workflows of each provider.

## Ollama

Molly uses Laravel AI's Ollama provider, configured in `config/ai.php`:

| Setting | Default | Purpose |
| --- | --- | --- |
| `ai.providers.ollama.driver` | `ollama` | Leave as is. |
| `ai.providers.ollama.url` | `http://localhost:11434` | Must be a loopback HTTP URL. Environment: `OLLAMA_URL`. |

The model name must match `ollama list` and must not look like a hosted model.

### Memory

Before each model request from `molly:story`, `molly:start`, and the Tarpit review, Molly compares the configured model with the memory that `molly:preflight` measures, using the same probe. The model's size is the size Ollama reports in `/api/tags`, the number `ollama list` shows. Available memory is the free, inactive, and speculative pages from `vm_stat`.

- When Ollama already holds the model, according to `/api/ps`, the request goes ahead. Loading it again needs no more memory.
- When the model's size plus `molly.memory.headroom_gb` is more than the available memory, Molly refuses with `MODEL_MEMORY_INSUFFICIENT` and never asks Ollama to load the model. `molly:doctor` reports the same comparison as `model_exceeds_memory`.
- When the available memory, the model's size, or the list of loaded models is unknown, Molly does not refuse. Doctor reports `model_memory_unknown` with the status `unknown`, which does not fail doctor.

`molly.memory.headroom_gb` takes a number of gigabytes, 0 or more; 11 is the default, which covers 8 GB for macOS and other applications, 2 GB for Bloom, and 1 GB for Molly. Any other value fails with `MEMORY_HEADROOM_INVALID`, and doctor reports `memory_headroom_invalid`.

The fit decision in `molly:preflight` uses the same rule with total memory in place of available memory: a model fits with headroom when its size plus `molly.memory.headroom_gb` is no more than the Mac's total memory. `Sifrious\Molly\ModelFit\InstallationHeadroom` holds the rule for both. A download must also leave 15% of the destination volume free; that fraction is fixed. See [The fit decision](../ollama-quickstart.md#the-fit-decision).

Molly measures memory on macOS only, so on other systems the check is always unknown. Memory held by another model that Ollama has loaded counts as used. A run never pulls, deletes, unloads, or switches a model to make room; choose a smaller installed model with `php artisan molly:setup` or free memory yourself. `molly:install-model` is the only command that asks Ollama to download a model, and only after you authorize it.

### Local model records

The approved catalogue ships with Molly in `resources/models/catalogue.v1.json` and is not a setting. Molly keeps machine-level model records under `MOLLY_HOME/models`:

| File | Contents |
| --- | --- |
| `readiness.json` | The last readiness check of each model: digest, runtime version, both steps, latency, and memory. A passed record for the approved digest and the pinned runtime makes the fit decision `already_installed`. |
| `install-journal.json` | The last install state of each model, such as `downloading`, `interrupted`, `failed`, `installed`, `ready`, or `not_ready`, with the code of a failure. |
| `install.lock` | Held while `molly:install-model` runs, so a second install stops with `INSTALL_IN_PROGRESS`. |

Molly writes each JSON file to a temporary file and renames it into place. When `MOLLY_HOME` is not writable, the install fails with `MODEL_RECORDS_UNWRITABLE`.

## Amp

Amp has no Molly settings beyond `molly.agent`. The Amp CLI keeps its login and model. `amp` must be on the `PATH` of the process running Molly.

## Jev

Jev is off unless `MOLLY_JEV_ENABLED=true`. When it is off, Molly makes no classification request and records `jev_disabled` wherever advice could have appeared.

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.jev.enabled` | `false` | The single gate. Environment: `MOLLY_JEV_ENABLED`. Anything other than a true value keeps it closed. |
| `molly.jev.model` | `jev-latest` | The TypeSafe model passed through Laravel AI. |
| `molly.jev.confidence_threshold` | `0.8` | Answers below this become `low_confidence` and Molly keeps its own guidance. |
| `molly.jev.timeout` | `30` | Seconds per request, from 1 to 120. |
| `molly.jev.instructions` | the task-advice question | The question asked for failed-task advice. |

The credential belongs to Laravel AI: `ai.providers.typesafe.key`, from `TYPESAFE_API_KEY`. Molly has no TypeSafe client of its own. To use a custom base URL for Jev, set `ai.providers.typesafe.url` in your application config. The bundled Laravel AI config does not map a URL environment variable for this provider. Molly's `TYPESAFE_BASE_URL` entry for Ask provider discovery does not set the Jev SDK URL.

### Laravel AI version

Molly declares `laravel/ai ^1.0`. In a Molly checkout, run `composer show --locked laravel/ai` to see the version recorded in its lockfile. Your consuming application resolves its own version. Laravel AI v1.0.0 (tag commit `101c7ea33cd8569d82570f753fbf38e48b7d3d95`, released 2026-09-23) contains commit `f0a5d4f3c5bddda7c8975eb79e92d62811197484` from Laravel AI pull request #1049, the classification API that Molly previously pinned by commit. No development branch or inline alias is needed.

If your application still pins the old commit or a `0.11.99` alias, replace it with the stable constraint:

```bash
composer require 'laravel/ai:^1.0' --with-all-dependencies
php artisan config:clear
php artisan molly:doctor
```

If you published `config/ai.php` under 0.11, merge the `typesafe` provider from `vendor/laravel/ai/config/ai.php` into your file and keep your other providers. A published file replaces the package's provider list, so the gate reports `jev_unconfigured` until the `typesafe` entry exists. The key comes from `TYPESAFE_API_KEY`; Molly never stores a second credential. If a published Molly config still has the old `typesafe.enabled` setting, replace it with `MOLLY_JEV_ENABLED` rather than keeping two switches.

See [Compatibility](../compatibility.md) for recorded release evidence. For an enabled example, follow [Jev in the loop](../tutorials.md#jev-in-the-loop). Run `php artisan molly:doctor` after changing the configuration to check whether Jev is ready. See [AI ownership](ai-ownership.md) for the boundary between Laravel AI and Molly's own policy.

### Jev states

One class decides whether a request may classify, and every transport reports the same result:

| Gate | Laravel AI | Result |
| --- | --- | --- |
| Off (default) | Any | No request. Status `disabled`, reason `jev_disabled`. |
| On, without `typesafe` in `MOLLY_PROVIDERS` | Any | No request. Status `disabled`, reason `provider_not_allowed`, or `providers_invalid` when Molly cannot read the list. |
| On | No classification API | No request. Status `unavailable`, reason `capability_missing`. Advice falls back, `molly:review-commit` exits `1`, plan suggestions are refused. Never reported as success. |
| On | Present, key missing or policy invalid | No request. Status `needs_review`, reason `invalid_config`. |
| On | Present and configured | A request to TypeSafe. Status `evaluated` with the choice, confidence, and probabilities recorded. |
| On | The request throws | Status `needs_review`, reason `provider_error`. No payload is kept. |
| On | The answer is malformed | Status `needs_review`, reason `invalid_answer`. |
| On | Confidence below the threshold | Status `needs_review`, reason `low_confidence`, confidence recorded. Exactly at the threshold passes. |
| Any | A deterministic check failed | That failure stands regardless of Jev. |

`molly:doctor` reports the gate as `jev_disabled`, `jev_capability_missing`, `jev_unconfigured`, `provider_not_allowed`, `providers_invalid`, or `jev_ready`. Jev never changes the provider, model, or execution target on its own, and a Jev answer is advice: it cannot start, retry, or complete a task.

## Knowledge and previews

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.knowledge.database` | `.molly/knowledge.sqlite` | The local graph file. Environment: `MOLLY_KNOWLEDGE_DATABASE`. |
| `molly.preview.command` | `null` | A local renderer for component previews, with `{input}`, `{output}`, `{url}`, and `{viewport}` placeholders. Environment: `MOLLY_PREVIEW_COMMAND`. |
| `molly.preview.url` | `null` | Passed to the renderer as `{url}`. Environment: `MOLLY_PREVIEW_URL`. |
| `molly.preview.viewport` | `1280x720` | Recorded with each preview. Environment: `MOLLY_PREVIEW_VIEWPORT`. |

## Tuitor lessons

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.tuitor.packs` | `$TUITOR_HOME/packs`, else `~/.tuitor/packs` | The Tuitor packs folder `molly:lesson` checks lessons against. Environment: `MOLLY_TUITOR_PACKS`. A missing folder makes every lesson `unavailable`; it is not an error. See [Tuitor lessons](../lessons.md#where-molly-looks-for-tuitor). |

## Clever measurements

`config/molly-complexity.php` controls the bundled measurements:

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly-complexity.enabled` | by environment | On in `local` and `testing` unless set `false`; off in production; opt in elsewhere. Environment: `MOLLY_COMPLEXITY_ENABLED`. |
| `molly-complexity.root` | the application | Root for the standalone `clever:*` commands. |
| `molly-complexity.report.path` | `storage/molly/complexity/report.json` | Where the standalone commands write. |
| `molly-complexity.probes` | the four bundled probes | Measurements to run. An empty list cannot complete a task. |
| `molly-complexity.owned_diff.paths` | `app`, `bootstrap`, `config`, `database`, `routes`, `resources/js` | Paths counted as your code. |
| `molly-complexity.owned_diff.extensions` | php, js, ts, jsx, tsx, vue, css, json | File types counted. |
| `molly-complexity.welds.paths` | `app` | Paths scanned for constructor and static calls. |
| `molly-complexity.welds.facades` | `[]` | Extra facade class names to recognize. |
| `molly-complexity.welds.max_sites` | `200` | Sites listed per probe. |
| `molly-complexity.lonely.min_lines` | `30` | Smallest file listed as single-author. |
| `molly-complexity.lonely.limit` | `10` | Files listed. |
| `molly-complexity.churn.since` | `24 months ago` | Git history window for hotspots. |
| `molly-complexity.churn.limit` | `20` | Hotspots listed. |
| `molly-complexity.exclude` | `[]` | Directory names to skip. |

## Database and queue

Molly uses the application's database and queue. It has no connection settings of its own. Starts from the web interface or MCP need the database, Redis, Beanstalkd, or SQS driver with a reservation or visibility timeout above 3600 seconds; [Web interface](../web-interface.md#queue-requirements) has the details. Artisan starts need no worker.

`php artisan molly:worker start` runs one `php artisan queue:work {connection} --queue={queue}` process for you, using the default queue connection and that connection's `queue` value. Molly jobs are dispatched to the same place, so the worker and the jobs always agree.

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.worker.php_binary` | `null` | The PHP binary used to run the worker. `null` uses the binary running the Artisan command. A bare name such as `php` is looked up on `PATH`. When the name is not on `PATH`, or the path is not an executable file, `molly:worker start` fails with `WORKER_PHP_MISSING`, names the `PATH` it searched, exits `1`, and starts nothing. Environment: `MOLLY_WORKER_PHP_BINARY`. |

The worker's record, `.molly/worker/worker.json`, holds its pid, process group, command line, queue, and start time. Its output goes to `.molly/worker/worker.log`. Molly signals the recorded process only while it is alive, still leads the recorded process group, and still runs the recorded command line. Stopping sends `SIGTERM` to the process group and `SIGKILL` after `--timeout` seconds (30 by default). `queue:work` finishes its current job before it exits on `SIGTERM`, so a `SIGKILL` can interrupt a running task; the task's agent-bus lease then expires and the task can be recovered.

## Rust core (optional)

Molly is a PHP package and needs nothing else. `molly-core` is an optional Rust binary that serves some measurements faster. It is off unless `MOLLY_RUST_CORE` names the binary.

```bash
cargo install --path crates/molly-core   # from a clone of this repository
MOLLY_RUST_CORE="$HOME/.cargo/bin/molly-core"
```

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.rust_core.binary` | `null` | Path to `molly-core`, or a bare name found on `PATH`. `null` keeps every capability in PHP. Environment: `MOLLY_RUST_CORE`. |
| `molly.rust_core.timeout` | `10` | Seconds Molly waits for one call. |

Today the binary serves one capability, `clever.line-count`, which the Clever probes use. Molly asks the binary what it serves with `molly-core capabilities --json`, then sends one request per call to `molly-core call` on stdin and reads one result from stdout. The `molly-core/1` request, result and capability schemas are in `resources/contracts/molly-core/`.

When the binary is missing, is not executable, does not speak `molly-core/1`, does not serve the capability, times out, exits non-zero, or prints anything the result schema rejects, Molly runs its PHP code for that call and the answer is the same. `LineClassifier::countWithEngine()` returns which engine counted and, after a fallback, the reason: `rust_core_binary_missing`, `rust_core_too_old`, `rust_core_timeout`, `rust_core_failed` or `rust_core_malformed`. Output Molly cannot validate is never read as a count.

`molly:doctor` lists a Rust core check. It passes when the core is off or ready, and reports `unknown` with the reason when an opted-in binary cannot answer, since Molly still works through PHP. Each Clever count starts one process, so turn the core on to try it, not yet to speed up large scans.

## Ticket passes to the hub

When a task with a Linear ticket passes verification, Molly tells the needs-you hub once. See [Ticket passes](../tasks.md#ticket-passes).

| Setting | Default | Purpose |
| --- | --- | --- |
| `molly.hub.settings` | `~/.config/needs-you/molly` | A file of `key = value` lines, as `NEEDS_YOU_CONFIG=~/.config/needs-you/molly needs-you setup` writes it. Molly reads `url` and `token` and ignores the other keys. Environment: `MOLLY_HUB_SETTINGS`. |
| `molly.hub.url` | `null` | The hub address, such as `https://hub.example.com`. Wins over `url` in the file. Environment: `MOLLY_HUB_URL`. |
| `molly.hub.token` | `null` | A machine token with the `tickets:pass` ability. Wins over `token` in the file. Environment: `MOLLY_HUB_TOKEN`. |
| `molly.hub.timeout` | `3` | Seconds Molly waits for the hub to connect and to answer. |
| `molly.hub.retry_seconds` | `300` | Seconds after a pass the hub did not take before the next event tries the waiting passes again. |

Passes are off unless both an address and a token are set. Molly reads `MOLLY_HUB_URL` and `MOLLY_HUB_TOKEN`, not `NEEDS_YOU_URL` and `NEEDS_YOU_TOKEN`, because an agent session can carry the token of another machine in those. The test suite sets `MOLLY_HUB_SETTINGS` to a missing file and empties the other two in `phpunit.xml`, so a test run never reads your settings or reaches a hub.

## Environment variables

| Variable | Meaning |
| --- | --- |
| `MOLLY_AGENT` | `ollama` or `amp` |
| `MOLLY_LOCAL_MODEL` | Global default model name. For Ollama, an installed local model |
| `MOLLY_PROVIDER` | Default Prism provider. Not set means `ollama` |
| `MOLLY_PROVIDERS` | The providers Molly may contact. Not set means no limit. See [Allowed providers](#allowed-providers) |
| `OLLAMA_URL` | Local Ollama endpoint |
| `OLLAMA_MODELS` | The models directory `molly:preflight` and `molly:install-model` measure when `--destination` is not given |
| `MOLLY_SANDBOX_ALLOW_UNSAFE` | Run without the Linux sandbox |
| `MOLLY_SANDBOX_CONTAINER` | The Docker image in which the writer and Pest run |
| `MOLLY_UI_ENABLED` | Enable the web interface |
| `MOLLY_TICKET_SNAPSHOT` | The Linear snapshot for the ticket pages |
| `MOLLY_TICKET_CURATED` | The curated ticket order for the ticket pages |
| `MOLLY_RUN_PATHS` | The folders with the Rust loop's runs, for the status bar and page |
| `MOLLY_VERIFY_ALLOW_UNISOLATED` | With `1`, `molly-core verify` and `molly-core run` run the commands of a task without the sandbox of macOS, and the verdict says `limited`. For development only; see [the opt-out](../rust/verifier-isolation.md#the-opt-out) |
| `MOLLY_VERIFY_MAX_PROCESSES` | Maximum processes in one macOS verifier sandbox. Default `256`. A positive integer; invalid values stop verification before a command runs. |
| `MOLLY_VERIFY_MAX_MEMORY_MB` | Maximum aggregate resident memory in MiB for one macOS verifier sandbox. Default `8192`. The watchdog polls every 250 ms. |
| `MOLLY_VERIFY_MAX_CPU_SECONDS` | `RLIMIT_CPU` seconds for each process in a macOS verifier sandbox. Default `600`. |
| `MOLLY_VERIFY_MAX_FILE_MB` | `RLIMIT_FSIZE` in MiB for each process and file in a macOS verifier sandbox. Default `1024`. |
| `MOLLY_LINEAR_PROJECT` | The Linear project snapshot for the upcoming page |
| `MOLLY_TICKET_PULL_REQUEST_URL` | Prefix for pull request links on a ticket page |
| `MOLLY_HUB_SETTINGS`, `MOLLY_HUB_URL`, `MOLLY_HUB_TOKEN` | The hub that [ticket passes](#ticket-passes-to-the-hub) go to |
| `MOLLY_FALSE_GREEN` | Enable false-green detection |
| `MOLLY_JEV_ENABLED` | Enable Jev |
| `MOLLY_TUI` | Set to `plain` (or `off`, `0`, `false`) to print plain terminal output even in a color terminal. See [Terminal output](commands.md#terminal-output) |
| `TYPESAFE_API_KEY` | Laravel AI's TypeSafe credential |
| `MOLLY_KNOWLEDGE_DATABASE` | Graph file path |
| `MOLLY_TUITOR_PACKS` | The Tuitor packs folder for `molly:lesson`. Empty counts as not set |
| `TUITOR_HOME` | Tuitor's own home folder. `molly:lesson` reads its `packs` folder when `MOLLY_TUITOR_PACKS` is not set. Empty counts as not set |
| `MOLLY_COMPLEXITY_ENABLED` | Force Clever on or off |
| `MOLLY_PREVIEW_COMMAND`, `MOLLY_PREVIEW_URL`, `MOLLY_PREVIEW_VIEWPORT` | Component previews |
| `MOLLY_WORKER_PHP_BINARY` | PHP binary for `molly:worker` |
| `MOLLY_RUST_CORE` | Path to the optional `molly-core` binary. Unset keeps everything in PHP |
| `MOLLY_COMMAND_LOG`, `MOLLY_COMMAND_LOG_RETENTION_DAYS` | Turn the [command log](../command-log.md) off, or change how many days it keeps |
| `MOLLY_TICKET` | The ticket ID saved with each lifecycle event that names none |
| `MOLLY_HUB_REPORTS`, `MOLLY_HUB_REPORTER` | Turn hub reports off, or change the reporter name |
| `NEEDS_YOU_CONFIG` | The needs-you config with the hub address, token and health keys. Defaults to `~/.config/needs-you/config`. `NEEDS_YOU_URL`, `NEEDS_YOU_TOKEN`, `NEEDS_YOU_HEALTH_PUBLIC_KEY` and `NEEDS_YOU_HEALTH_PRIVATE_KEY_FILE` win over it |
| `MOLLY_HOME` | Where global settings, conversations, the graph cache, local model records, and the decisions from the Needs you inbox live. Defaults to `~/.molly`. |
| `MOLLY_ENV_FILE` | The absolute path of the env file `molly-core` reads in place of `.env` in `MOLLY_HOME`. The Laravel package does not read either file. See [The Molly env file](../providers.md#the-molly-env-file) |
| `APP_ENV`, `QUEUE_CONNECTION` | The application's environment and queue |

PHP task timeouts, PHP file-size limits, the model memory headroom, the attempt limit, parallel checks, and the route prefix are set in the published PHP files, not through environment variables. The four `MOLLY_VERIFY_MAX_*` variables apply only to commands run by the Rust verifier on macOS.

## Next

- [Settings](../settings.md) for the global file
- [Commands](commands.md)
- [Troubleshooting](../troubleshooting.md)

## Seam instruction packs

Publish `config/molly-seams.php` with `vendor:publish --tag=molly-seam-config`. These keys have no new environment variables.

| Key | Default and purpose | Consumer |
| --- | --- | --- |
| `molly-seams.path` | `resources/molly/seams`, complete application packs relative to the workspace | `src/Seams/InstructionPacks.php` |
| `molly-seams.max_file_bytes` | 262144, maximum instruction file size | `src/Seams/PackFiles.php` |
| `molly-seams.max_pack_bytes` | 2097152, maximum total pack size | `src/Seams/InstructionPacks.php` |
| `molly-seams.handlers` | Empty name-to-class map of trusted `StepHandler` implementations | `src/Seams/SeamSteps.php` |
| `molly-seams.step_timeout` | 300 seconds, verification budget divided between bounded Pest invocations | `src/Actions/ExecuteSeamStep.php` |
| `molly-seams.max_step_attempts` | 3 distinct saved requests per step per revision (1–10); same-key replay is free | `src/Actions/RequestSeamStep.php` |

Seam policies use the existing `molly.verification.seam_<step>` keys, defaulting to required, and `molly.verification_actions.seam_<step>` failure actions. `src/Actions/DecideRunCompletion.php` resolves them when the revision is created. Ordinary pack edits cannot alter the frozen policy. The persistent queue and sandbox requirements remain in effect. See [Editable seam instructions](../seams.md).

## Standalone Go verification

`crates/molly-verify/src/go.rs` reads `GOMODCACHE`, or derives the module cache from the first `GOPATH` entry and then the user home. The verifier mounts that cache read-only. Verification commands get scratch-local `GOCACHE` and `GOPATH`, `GOENV=off`, `GOFLAGS=-buildvcs=false`, `GOPROXY=off`, `GOSUMDB=off`, `GOTOOLCHAIN=local`, and `GOWORK` set to the task workspace file or `off`. These values control Go commands only.

`MOLLY_VERIFY_SANDBOX_EXEC` selects the sandbox executable in `crates/molly-verify/src/contain.rs`. The default is `/usr/bin/sandbox-exec` on macOS and `/usr/bin/bwrap` on Linux. A replacement must pass the containment self-test.
