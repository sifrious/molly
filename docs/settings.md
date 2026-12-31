# Settings

Molly keeps settings in two places. `config/molly.php` belongs to one application and is documented in the [configuration reference](reference/configuration.md). The settings all projects on your machine share are in `~/.molly/settings.json`, or in `$MOLLY_HOME/settings.json` when you set `MOLLY_HOME`.

## Read and change the settings of your machine

```bash
php artisan molly:settings
php artisan molly:settings-set --patch='{"loop":{"max_iterations":5}}'
```

`molly:settings` prints the defaults with the values you saved on top. `molly:settings-set` merges a JSON patch into the saved file. Bloom's Settings screen reads and writes the same file.

`molly-core settings` and `molly-core settings-set --patch='{"loop":{"max_iterations":5}}'` read and write the same file without PHP and print the same JSON with `--json`. Because `molly-core` has no `config/molly.php`, `settings` takes the application layer from `MOLLY_AGENT` and `MOLLY_LOCAL_MODEL`, and from the options `--agent`, `--model`, `--max-attempts`, `--timeout` and `--test-timeout`. An option wins over the environment, and a value you leave out stays unset, as `null` does in `config/molly.php`.

## What is in it

| Area | Key | Default |
| --- | --- | --- |
| Runtime | `runtime.agent` | `ollama` |
| Runtime | `runtime.model` | `null`; the local model name for Ollama |
| Loop | `loop.max_iterations` | `3` attempts per task |
| Loop | `loop.timeout_seconds` | `180` per model request |
| Loop | `loop.test_timeout_seconds` | `120` for Pest |
| Usage | `usage.allow_metered` | `false`; metered API keys are never suggested |
| Usage | `usage.claude_code_dir` | `null`; Molly reads `$CLAUDE_CONFIG_DIR` or `~/.claude` |
| Usage | `usage.local_min_free_gb` | `8`; below this much free memory, local Ollama reads as busy |

`molly:settings-set` refuses a key that is not in this table, such as a mistyped `loop.max_iteratons`, with `SETTINGS_UNKNOWN_KEY`, and saves nothing. A file an older Molly saved can hold keys that are no longer settings. Molly ignores them, and the next save leaves them out.

## Which value a run uses

The runtime and loop settings can be set in more than one place. A run takes each one from the first place that sets it:

1. The Orb the task runs on, for the agent and the model.
2. The task's own overrides.
3. The application: `config/molly.php`, with `MOLLY_AGENT` and `MOLLY_LOCAL_MODEL` from its `.env`.
4. The settings of your machine.
5. The default.

So `MOLLY_AGENT` or `MOLLY_LOCAL_MODEL` in an application overrides the agent or model you saved in Bloom's settings. To see the result for an application, run `php artisan molly:settings --json` in it: `settings` holds the defaults with what you saved on top, and `effective` is what a run would use.

`config/molly.php` holds `null` for these five settings, which leaves them to your machine. A copy published by an older Molly holds values such as `'timeout' => 180`. They apply to that application until you change them to `null`.

Model calls through Prism can also choose a provider and model for a step, a group or a workflow. The order is step, then group, then workflow, then the run settings above, which use `MOLLY_LOCAL_MODEL` and `MOLLY_PROVIDER` as defaults. See [Model and provider through Prism](reference/configuration.md#model-and-provider-through-prism).

`MOLLY_PROVIDERS` in an application limits which providers that application may contact, whichever place the agent comes from. Molly refuses a run whose agent is not on the list and does not pick another. See [Providers](providers.md) and [Allowed providers](reference/configuration.md#allowed-providers).

`molly-core` can also read `MOLLY_PROVIDERS` from `.env` in the folder of `settings.json`. The Laravel package does not read that file. See [The Molly env file](providers.md#the-molly-env-file).

A model belongs to Ollama. When the agent is `amp`, the run has no model, whatever is saved. `molly.command_log` stays in the application's configuration, because it says where an application reports and no run behaves differently because of it.

## Usage and subscriptions

Bloom's Settings screen links to **Usage and subscriptions**, which shows `php artisan molly:usage --json`. For each coding agent or model provider it lists:

- the plan, and whether it costs nothing (`local`), is already paid for (`subscription`), or bills per request (`metered`),
- how much is used and remaining, in the provider's unit, and when the quota resets,
- recent usage over the last five hours and seven days, where a local source records it,
- whether it is `available`, `busy`, `exhausted`, `unavailable`, `not_configured`, or `disabled_by_policy`,
- where each number came from, when Molly read it, and whether that reading is `live`, `recent`, or `stale`.

Then it suggests which provider gets the next task. The policy is local first: a free local Ollama model when the Mac has room, then a subscription, and metered APIs only when you turn on `usage.allow_metered`. Unreachable, exhausted, unconfigured, and disabled providers are never suggested. A provider that `MOLLY_PROVIDERS` leaves out reads as `disabled_by_policy`.

| Provider | What Molly reads | Credentials |
| --- | --- | --- |
| Ollama | Installed and loaded models from the loopback API, memory from `vm_stat` and `sysctl` | None |
| Claude Code | Token usage in local logs under `~/.claude/projects`. The plan tier and remaining quota are not in those logs, so Molly estimates the reset from five-hour session blocks and reads a logged usage-limit message as exhausted. Logs are read as a stream: unreadable folders and lines longer than 64 KB are skipped and counted, and a large 7-day log is summed without keeping one row per request. | None |
| Cursor | Nothing yet; shown as not configured | Not yet supported |
| Anthropic, OpenAI, and xAI APIs | Only whether `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, or `XAI_API_KEY` is set. The key itself is never read into a record, and no balance request is sent. | Your own key, in Molly's environment |

Each measurement is saved to `~/.molly/usage/latest.json` and appended to `~/.molly/usage/history.jsonl`. The command output names that file as `usage/latest.json`, relative to `MOLLY_HOME`. `molly:usage --cached` shows the last snapshot without measuring again. If the snapshot is missing or invalid, the command exits with `USAGE_SNAPSHOT_UNAVAILABLE` and does not measure or update history. Records, snapshots and error notes never hold keys, message text, or absolute local paths.

## Runs remember their settings

When a run starts, Molly resolves its settings once, saves them in the run's `effective_config`, and gives the same values to every step: the writer, the reviewer, the parallel checks, and Pest. Changing a setting afterward does not change that run or an earlier one. `php artisan molly:inspect --run=RUN_ID` shows the values that applied.

In a run saved by an older Molly, `effective_config` can name a model the run did not use. `report.model` names the one it did.

## Next

- [Configuration reference](reference/configuration.md)
- [Inspecting tasks and runs](inspection.md)
