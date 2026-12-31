# Providers

Molly can ask a local model through Ollama, Claude through Claude Code, and Claude through the Anthropic API. `MOLLY_PROVIDERS` limits which of them it may contact. Without it, nothing is limited.

```dotenv
MOLLY_PROVIDERS=claude
```

`claude` stands for `claude-code` and `anthropic-api`. [Allowed providers](reference/configuration.md#allowed-providers) lists every value. The Laravel package and `molly-core` read the same variable with the same names and rules.

## Where to set it

The Laravel package reads the variable from the `.env` of its application.

`molly-core` reads it from its own environment first. Set it in the shell or in the program that starts the run:

```bash
MOLLY_PROVIDERS=claude molly-core run --task task.json --workflow workflow.yaml \
  --handoff handoff.json --routing routing.json --evidence .molly/evidence
```

When its environment does not set the variable, `molly-core` reads it from [the Molly env file](#the-molly-env-file), which is `~/.molly/.env`. One line there limits every `molly-core` your account starts:

```dotenv
MOLLY_PROVIDERS=claude
```

Only the Rust binaries read that file. The Laravel package does not.

A `.env` in the repository a run changes has no effect, and neither does one in the folder you start `molly-core` in. [A run leaves that file out](operating/molly-first.md#what-the-loop-supports-today).

An older `molly-core` ignores the variable. `molly-core capabilities --json` prints `"provider_allow_list": 1` when `run` obeys it. A `molly-core` built before the env file reads the variable and ignores the file, and no key of `capabilities --json` tells the two apart.

## The Molly env file

`molly-core run` and `molly-core serve` read three settings from a file in dotenv format:

| Line | What it sets |
| --- | --- |
| `MOLLY_PROVIDERS` | The providers Molly may contact. |
| `MOLLY_CLAUDE_BIN` | The path of the `claude` command, for a `claude` that is not on `PATH`. |
| `MOLLY_OLLAMA_URL` | The loopback address of Ollama where no `--ollama` option is given. `molly-core run` always has that option, with the default `http://127.0.0.1:11434`, so this line does not change a run. |

```dotenv
MOLLY_PROVIDERS=claude
MOLLY_CLAUDE_BIN=/Users/someone/.local/bin/claude
```

Molly reads one file:

1. The file `MOLLY_ENV_FILE` names. The path must be absolute.
2. Otherwise `.env` in Molly's home: `$MOLLY_HOME/.env`, or `~/.molly/.env` when `MOLLY_HOME` is not set. This is the folder of [`settings.json`](settings.md).

A variable in the environment of `molly-core` wins over the same line of the file. A variable that is set to nothing counts as not set, so the line of the file still applies. To allow every provider for one run under a file that says `claude`, start it with `MOLLY_PROVIDERS=all`.

Molly keeps only these three lines. It skips every other line, and puts nothing from the file into its own environment or into that of the `claude` command. Molly reads `MOLLY_HOME` and `MOLLY_ENV_FILE` from the environment only, so the file cannot name another file. It reads `ANTHROPIC_API_KEY` from the environment only as well. Molly removes the secrets of its environment from what it prints and saves, and it would not know a key that is only in a file.

The format:

- One `NAME=value` on a line. `export ` before the name is allowed.
- A line that starts with `#` is a comment, and an unquoted value ends at ` #`.
- A value in single or double quotes loses the quotes and nothing else. There are no escapes.
- `$NAME` is not expanded, and a value cannot continue on the next line.

Molly reads the file again for each run and for each request to `molly-core serve`, so an edit applies without a restart.

A file that Molly cannot use never counts as no file. `molly-core run` exits 1 before it contacts a provider, and `molly-core serve` lists no local model and asks no model:

| Problem | Result |
| --- | --- |
| `.env` in Molly's home does not exist | No file. Every provider is allowed, as before. |
| `.env` in Molly's home exists and cannot be read, is not UTF-8 text, or is larger than 64 KB | `env_file_unreadable` |
| `MOLLY_ENV_FILE` names a file that does not exist or cannot be read | `env_file_unreadable` |
| `MOLLY_ENV_FILE` is a relative path | `env_file_unreadable`. Molly would read it from the working directory. |
| A line has no `=`, has a name that is not a variable name, has a quote that does not close, or repeats one of the three settings | `env_file_invalid`, with the line number |
| `MOLLY_PROVIDERS` in the file is not a list of providers | `providers_invalid`. The message says that the value is a line of the file. |

```text
env_file_invalid: line 2 of the Molly env file has no `=`. Each line is NAME=value, a comment that starts with #, or empty. Molly contacts no provider until the file is valid.
```

The messages name a line number and never a path or a value of another line.

Molly reads `.env` in its home only when `MOLLY_HOME`, `HOME` or `USERPROFILE` gives an absolute folder. A relative `MOLLY_HOME` would put the file in the working directory. With none of the three set, Molly's home is in the temporary folder, which other accounts may write to. In both cases Molly reads no env file unless `MOLLY_ENV_FILE` names one.

Molly does not check the permissions of the file.

## Limit the output of Ollama

`options.num_predict` is the most tokens one Ollama answer may have. The thinking of a reasoning model counts against it before the answer does, so `molly-core run` sizes the limit of a patch or repair request from the stage model:

| The stage model | `num_predict` of the first request |
| --- | --- |
| A reasoning model: its entry in Ollama's `GET /api/tags` list names the `thinking` capability | `-1`, no limit |
| A model whose entry names its capabilities, without `thinking` | 16384 |
| A model whose entry names no capabilities, or an endpoint that gives no list | None is sent, so the default of Ollama or of the Modelfile applies. `nemotron-3.5-super:120b-a12b-nvfp4` and `inkling-2-mini:26b-a5b-nvfp4` are known reasoning models and get `-1`. |

Set `MOLLY_OLLAMA_NUM_PREDICT` in the environment of `molly-core` to choose the limit yourself:

```shell
MOLLY_OLLAMA_NUM_PREDICT=8192 molly-core run --task task.json --workflow workflow.yaml --evidence evidence
```

- A whole number above zero is the limit of the first request, for every model.
- `off` or `-1` sends no `num_predict`.
- Any other value counts as not set, and the model decides as in the table.
- Molly reads this variable from the environment only. A line in the env file above does not set it.
- A routed request and a Tarpit review send no `num_predict` without the variable. With it they send the smaller of the variable and the stage's own output limit (`token_cap.completion_tokens`).
- A warm-up still asks for 1 token. A pinned `bounded_edit` object starts from its own limit: `max_output_tokens`, 128 through 1024, or 4096 when the task sets none.

### An answer that is cut off

Ollama reports `done_reason: "length"` for an answer that reached the limit. `molly-core run` does not use such an answer. It sends the same prompt again with twice the limit, at most two times. A request that sent no `num_predict` is sent once more with `-1`. A request with `-1` is not sent again, because the context window cut the answer and the next one would end the same way.

The reply in the journal keeps every cut answer in `cut_replies`, with its `response`, its `thinking`, its counters and the `num_predict` it was asked under. `prompts.jsonl` in the run directory gets each cut answer when it arrives, redacted like every line of that file.

A reply that is still cut after the last request has `output_truncated: true`. The run ends `NOT_RUN` with the blocker `model_output_truncated`, exit code 3, and applies none of the text, also when the code block in it is complete. Raise `num_ctx` in the Modelfile, shorten the task, or set a larger `MOLLY_OLLAMA_NUM_PREDICT`.

A routed request that its provider cut off keeps `done_reason: "length"` in its reply. Molly does not send it again, because its limit is the workflow's `token_cap`.

## What a run refuses

Before the first request or warm-up, `molly-core run` works out who it would ask: the reviewer of each Tarpit stage, the model of a patch stage without a route, and the provider the route would choose. When the list leaves one out, the run exits 1, prints nothing on stdout, and names the stage, the provider, and the model:

```text
provider_not_allowed:ollama: stage implement asks ollama for model qwen3-coder:30b, and MOLLY_PROVIDERS allows only claude-code, anthropic-api. Molly does not switch to another provider.
```

The run checks a routed request and a Tarpit review again when it sends them. A provider refused there stops the run with `route_refused` and exit 5. A value that is not a list of providers stops the run with `providers_invalid` before it starts.

The run works out the route with a clean Tarpit baseline, because the real baseline needs a model. A change that the real baseline would send to Claude can therefore be refused when the clean one would send it to the local model. Allow `ollama`, or set `local.enabled` to `false` in the routing config.

## Run with Claude only

The list limits a run. It does not turn a local workflow into a Claude workflow. With `MOLLY_PROVIDERS=claude`:

- The workflow sets `runtime.inference` to `claude` and lists `claude-code` in `runtime.providers`.
- Each Tarpit stage names a Claude model from `models` in the routing config.
- The patch stage takes its model from the route, so the run needs `--handoff` and `--routing`.
- The routing config may keep `models.local`. A route to it is refused.

```yaml
schema_version: workflow.v1
version: 1
name: claude-only
runtime: { execution: native-rust, inference: claude, providers: [claude-code], durable: false }
workspace: { isolation: required, protect_tests: true, freeze_base_revision: true }
retrieval: { strategy: lexical, max_context_tokens: 4096, require_provenance: true }
stages:
  - { id: inspect, uses: graph.retrieve }
  - id: baseline
    uses: tarpit.baseline
    model: claude-sonnet-5-5
    profile: { model_source: stage, tools: [], write_paths: [], token_cap: null, output_schema: tarpit.review.v1 }
  - id: route
    uses: route.select
    profile: { model_source: none, tools: [], write_paths: [], token_cap: null, output_schema: none }
  - id: implement
    uses: agent.patch
    max_attempts: 1
    retry_to: route
    profile: { model_source: route, tools: [], write_paths: [authorized_files], token_cap: null, output_schema: molly.multi_patch.v1 }
  - { id: verify, uses: verification.independent }
  - id: repair
    uses: agent.repair
    when: verification.failed
    retry_to: verify
    max_attempts: 2
    profile: { model_source: route, tools: [], write_paths: [authorized_files], token_cap: null, output_schema: molly.multi_patch.v1 }
  - id: critique
    uses: tarpit.delta
    model: claude-sonnet-5-5
    retry_to: route
    profile: { model_source: stage, tools: [], write_paths: [], token_cap: null, output_schema: tarpit.review.v1 }
  - { id: conclude, uses: evidence.finalize, requires: verification.passed }
supervision: { mode: exception_only, report: [blocked, budget_exhausted, completed] }
```

Use the model names of your routing config. The run uses the `claude` command that is on `PATH`, or the one `MOLLY_CLAUDE_BIN` names, with its own sign-in. `MOLLY_CLAUDE_BIN` can be a variable or a line of [the Molly env file](#the-molly-env-file).

The Laravel task loop writes only with Ollama or Amp, so `php artisan molly:start` refuses under `MOLLY_PROVIDERS=claude`.

## The Ask panel in Bloom

The Ask panel of a run reads the list of the selected app with `molly:providers --json` before each question. It offers only the providers the list allows. Without a list, Ollama stays the first choice.

Pick **Claude (Claude Code)** to ask with the subscription login of the `claude` command. The panel refuses a login that uses an API key or a cloud provider, because those bill each request. When it cannot read the list, for example because the app has an older Molly without `molly:providers`, it asks no model and shows the reason.

The panel is compiled into `Surfaces.bundle`. A bundle built before this change still asks Ollama without reading the list, so [build and register the plugin](bloom.md) again.

## Keep local models

Local models work as before when the list is not set in the environment or in the Molly env file, or when it names `ollama`. The Ask panel in Bloom also needs a Molly in the app that has `molly:providers`. `MOLLY_PROVIDERS=claude,ollama` allows both, and the workflow and the routing config choose. `MOLLY_PROVIDERS=ollama` refuses Claude.

## Metered requests

The list does not allow spending. A run asks the Anthropic API only when the workflow lists `anthropic-api`, the routing config selects it, and [`usage.allow_metered`](settings.md#what-is-in-it) is `true`. Otherwise it stops with `metered_not_allowed`.
