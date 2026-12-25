# Providers

Molly can ask a local model through Ollama, Claude through Claude Code, and Claude through the Anthropic API. `MOLLY_PROVIDERS` limits which of them it may contact. Without it, nothing is limited.

```dotenv
MOLLY_PROVIDERS=claude
```

`claude` stands for `claude-code` and `anthropic-api`. [Allowed providers](reference/configuration.md#allowed-providers) lists every value. The Laravel package and `molly-core` read the same variable with the same names and rules.

## Where to set it

The Laravel package reads the variable from the `.env` of its application. `molly-core` reads it from its own environment and loads no `.env` file, so set it in the shell or in the program that starts the run:

```bash
MOLLY_PROVIDERS=claude molly-core run --task task.json --workflow workflow.yaml \
  --handoff handoff.json --routing routing.json --evidence .molly/evidence
```

A `.env` in the repository a run changes has no effect. [A run leaves that file out](operating/molly-first.md#what-the-loop-supports-today).

An older `molly-core` ignores the variable. `molly-core capabilities --json` prints `"provider_allow_list": 1` when `run` obeys it.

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

Use the model names of your routing config. The run uses the `claude` command that is on `PATH`, or the one `MOLLY_CLAUDE_BIN` names, with its own sign-in.

The Laravel task loop writes only with Ollama or Amp, so `php artisan molly:start` refuses under `MOLLY_PROVIDERS=claude`.

## The Ask panel in Bloom

The Ask panel of a run reads the list of the selected app with `molly:providers --json` before each question. It offers only the providers the list allows. Without a list, Ollama stays the first choice.

Pick **Claude (Claude Code)** to ask with the subscription login of the `claude` command. The panel refuses a login that uses an API key or a cloud provider, because those bill each request. When it cannot read the list, for example because the app has an older Molly without `molly:providers`, it asks no model and shows the reason.

The panel is compiled into `Surfaces.bundle`. A bundle built before this change still asks Ollama without reading the list, so [build and register the plugin](bloom.md) again.

## Keep local models

Local models work as before when the list is not set, or when it names `ollama`. The Ask panel in Bloom also needs a Molly in the app that has `molly:providers`. `MOLLY_PROVIDERS=claude,ollama` allows both, and the workflow and the routing config choose. `MOLLY_PROVIDERS=ollama` refuses Claude.

## Metered requests

The list does not allow spending. A run asks the Anthropic API only when the workflow lists `anthropic-api`, the routing config selects it, and [`usage.allow_metered`](settings.md#what-is-in-it) is `true`. Otherwise it stops with `metered_not_allowed`.
