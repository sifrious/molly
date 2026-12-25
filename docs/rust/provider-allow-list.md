# Choosing providers with `MOLLY_PROVIDERS`

`MOLLY_PROVIDERS` names the model providers a `molly-core run` may use. Set it to `claude` and Molly builds only Claude adapters and sends nothing to Ollama. Leave it unset and every provider works as before.

```bash
MOLLY_PROVIDERS=claude molly-core run --task task.json --workflow workflow.yaml \
    --evidence .molly/evidence --handoff handoff.json --routing routing-config.json
```

To keep the choice in a file, put the same line in `~/.molly/.env`:

```dotenv
MOLLY_PROVIDERS=claude
```

`.env.example` at the top of the repository has the three setups: Claude only, local only, and everything.

## Accepted values

The value is a list of provider ids separated by commas. Spaces around an id and a trailing comma are ignored.

| Id | Provider |
| --- | --- |
| `ollama` | A local model on a loopback Ollama |
| `claude-code` | The Claude Code subscription, through the `claude` program |
| `anthropic-api` | The metered Messages API |
| `claude` | Both Claude transports: `claude-code` and `anthropic-api` |

| Value | Result |
| --- | --- |
| unset or empty | Every provider. Nothing changes. |
| `claude` | Claude only. No Ollama adapter is built. |
| `ollama` | Local only. No Claude adapter is built. |
| `ollama,claude-code` | Ollama and the subscription. The metered API is left out. |

An id that is not in the first table stops the run with `providers_setting_invalid`. The message gives the position of the entry and does not repeat it. A value with commas and no id is the same error.

## What the list does

The list only narrows. A provider still has to be allowed by the workflow's `runtime.inference` and listed in its `runtime.providers`, and `anthropic-api` still needs `"usage": {"allow_metered": true}` in `settings.json`. Naming a provider in `MOLLY_PROVIDERS` turns nothing on.

A provider the list leaves out is never built. There is no adapter for it, so Molly makes no availability check, no warm-up and no request to it. Molly does not use another provider in its place.

Models are not set here. Each stage names its model in the workflow file, and each tier names its model in the routing config (`models.local`, `models.haiku`, `models.sonnet`, `models.opus`). When a run, stage or tier needs a model that only an excluded provider serves, the run stops with `provider_excluded`:

```text
provider_excluded: MOLLY_PROVIDERS in the process environment leaves out provider `ollama` and allows claude-code, anthropic-api. Nothing was sent to `ollama`.
```

The message says where the setting was read: the process environment or the Molly env file.

| When | How the run stops |
| --- | --- |
| Every provider of the workflow is left out. A `local-only` workflow under `MOLLY_PROVIDERS=claude` is the common case. | Before the run starts: exit 1, the message on stderr, no state written. |
| A route chooses a tier whose provider is left out, such as the `local` tier under `MOLLY_PROVIDERS=claude`. | Exit 5, `stop.reason` `route_refused`. The detail starts with `provider_excluded`. |
| A Tarpit stage reviews with a provider that is left out. A workflow that lists Ollama reviews with Ollama. | Exit 5, `stop.reason` `route_refused`, with the same detail. |

For a Claude-only setup, use a workflow with `inference: claude`. A `mixed` workflow starts, and stops when its route or a Tarpit stage reaches Ollama.

## The env file

Molly reads four names from a file in dotenv format: `MOLLY_PROVIDERS`, `MOLLY_CLAUDE_BIN`, `MOLLY_OLLAMA_URL` and `ANTHROPIC_API_KEY`.

Molly looks for the file in this order and reads the first one:

1. The absolute path in `MOLLY_ENV_FILE`.
2. `.env` in the Molly home: `$MOLLY_HOME/.env`, else `~/.molly/.env`. This is the folder of `settings.json`.

A variable in the process environment wins over the same name in the file. A process variable that is set to an empty value counts as unset, so the file's value applies.

Molly never reads the `.env` of the project it works on. It does not look in the current directory, the repository or the workspace. A relative `MOLLY_ENV_FILE` is refused with `env_file_unreadable`, because it would be read from the current directory. A relative `MOLLY_HOME` has no env file.

The format:

```dotenv
# A comment.
MOLLY_PROVIDERS=claude
export MOLLY_CLAUDE_BIN="/opt/claude/bin/claude"
ANTHROPIC_API_KEY=            # blank means not set
```

- One `NAME=value` per line. `export ` before the name is allowed.
- A value in single or double quotes loses the quotes and nothing else. There are no escapes.
- An unquoted value ends at ` #`.
- `$VAR` is not expanded, and a value cannot span lines.
- A line for any other name is skipped and its value is not kept. This includes `MOLLY_HOME` and `MOLLY_ENV_FILE`, which Molly reads from the process environment only.

| Problem | Result |
| --- | --- |
| `MOLLY_ENV_FILE` names a file that is missing or cannot be read | `env_file_unreadable`, exit 1 |
| `.env` in the Molly home is missing | No file. Nothing changes. |
| `.env` in the Molly home exists and cannot be read, or is over 64 KB | `env_file_unreadable`, exit 1 |
| A line has no `=`, has a bad name, has a quote that does not close, or repeats one of the four names | `env_file_invalid`, exit 1, with the line number |

No error repeats a value or a path. Values are held as `Secret`, which prints `[redacted]`.

## Limits

- The setting applies to `molly-core run`. The Laravel package does not read `MOLLY_PROVIDERS` or this file. It chooses its agent with `MOLLY_AGENT` in the application.
- `MOLLY_OLLAMA_URL` applies where no `--ollama` flag is given. `molly-core run` always has one, and its default is `http://127.0.0.1:11434`, so this line does not change a `molly-core run` today.
- Replaying a finished run is refused when the list leaves out every provider of its workflow, even though a replay sends nothing.
- An `ANTHROPIC_API_KEY` from the file is not in the process environment, so the redactor that removes environment values from run output does not know it. The adapter sends the key only in the `x-api-key` header and never prints it.
- The file's permissions are not checked. Keep it readable by your account only when it holds a key.

## Next

- [Wave 2 decisions: provider allow-list](wave2/decisions/claude-only-env.md)
- [Molly first](../operating/molly-first.md)
