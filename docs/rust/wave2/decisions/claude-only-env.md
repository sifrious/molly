# Wave 2 decisions: provider allow-list and env file

Branch `feat/claude-only-env`, from `wave2/molly-join` (0c1e11ec). Every choice below was made without stopping to ask. Where two options were open, the one that fails closed won. `contracts/wave0` is unchanged. The user page is [Choosing providers with `MOLLY_PROVIDERS`](../../provider-allow-list.md).

## The allow-list

1. **`MOLLY_PROVIDERS` narrows and never widens.** The ids are the ones `common.schema.json#/$defs/provider` and `ProviderKind` already use: `ollama`, `claude-code`, `anthropic-api`. `claude` is an alias for both Claude transports. Unset or empty is every provider, so a process without the setting builds what it built before. The workflow's `runtime.inference` and `runtime.providers` and molly-settings `usage.allow_metered` are still asked, and the inference refusal still comes first (`unset_builds_what_it_built_before`, `crates/molly-provider/src/build.rs`).
2. **The check is where adapters are made.** `build_providers_under` refuses an excluded provider before it constructs the adapter (`BuildError::Excluded`). No adapter means no `availability`, no `warm` and no `ask`, so the claim "nothing is sent to Ollama" does not depend on every caller remembering a check. `build_providers` and `build_providers_with` keep their signatures and read the settings of the process once (`Settings::of_process`). `ProviderConfig` is unchanged, because `molly-run` builds it with a struct literal.
3. **No fallback.** The build stops at the first excluded provider and returns nothing, even when a later provider in the list is allowed. A run that asked for Ollama never gets Claude in its place, and the reverse.
4. **Ids are exact.** `Claude` or `claud` is `providers_setting_invalid`. A typo that silently allowed every provider would fail open.
5. **The error does not repeat the bad id.** It gives the entry's position (`entry 2 of MOLLY_PROVIDERS`). A value pasted into the wrong line of the env file could be a key.
6. **A value of only commas is an error** (`MOLLY_PROVIDERS names no provider`), not the empty setting. Someone wrote a list and it allows nothing they named.

## The refusals

7. **`provider_excluded` is a code in the message, not a new contract value.** `contracts/wave0/exit-codes.json` is frozen at revision 9, and its exit 5 reasons have no slot for a new one. So:
   - Before the run starts, when every provider of the workflow is left out: `Failure::Read`, exit 1 (`read_error`: "refused, nothing ran"), the message on stderr. This is how a `local-only` workflow stops under `MOLLY_PROVIDERS=claude`.
   - During a run, when a route or a Tarpit stage reaches an excluded provider: `molly-run` already maps every `BuildError` but `MeteredNotAllowed` to `error_kind` `provider_refused`, which is exit 5 `route_refused`. The detail starts with `provider_excluded` and names `MOLLY_PROVIDERS` and where it was read.
8. **The pre-run check exists because the local loop has its own Ollama client.** A workflow without a `route.select` stage sends its requests through `molly_run::model`, not through `molly-provider`. `steps::unwired` allows that only for `local-only`, whose providers are exactly `ollama`. `molly-core run` therefore loads the workflow's providers and calls `molly_provider::check_run` before `run_wired`: seven lines in `crates/molly-core/src/main.rs`, after the hand-off gate. `molly-core` now depends on `molly-provider` outside its tests. `Cargo.lock` does not change.
9. **A workflow that cannot be loaded skips the provider check**, and the run then reports its own workflow error as before. The setting itself is still validated.
10. **`--ollama` is not refused under Claude only.** The flag has a default, so it is always present. Its URL is checked for loopback and then never contacted.
11. **A replay of a finished run is refused too** when every provider of its workflow is left out, although a replay sends nothing. Telling a replay from a start needs the run's state, which the check does not read.

## The env file

12. **Lookup: `MOLLY_ENV_FILE`, else `.env` in the Molly home** (`MOLLY_HOME`, else `~/.molly`). The Molly home is where `settings.json` already is, so this fits molly-settings better than a new `~/.config/molly`. Unlike `settings_home`, there is no fall back to the temp folder: a `.env` in a folder every account can write is not read.
13. **The workspace `.env` is never read.** The lookup never uses the current directory, the task, the workflow or the repository. A relative `MOLLY_ENV_FILE` is refused (`env_file_unreadable`) and a relative `MOLLY_HOME` has no env file, because either would be read from the current directory. Tests: `a_workspace_env_file_is_never_read` (`crates/molly-provider/src/settings.rs`) and `the_env_file_of_the_workspace_is_never_read` (`crates/molly-core/tests/provider_allow_list.rs`).
14. **Four names are read: `MOLLY_PROVIDERS`, `MOLLY_CLAUDE_BIN`, `MOLLY_OLLAMA_URL`, `ANTHROPIC_API_KEY`.** These are the settings `molly-provider` owns. The task allowed every `MOLLY_*` name. Other names (`MOLLY_HOME` and the rest) are read by other crates straight from the process environment, and making the file set them would need `std::env::set_var`, which is `unsafe` in edition 2024 and forbidden by the workspace lints. A line for any other name is skipped before its value is looked at.
15. **The file's values are not put into the process environment.** They are held in `Settings` as `Secret`. So the `claude` child, whose environment is an allow-list, cannot get a key from the file, and nothing a later `std::env::vars` reads contains one.
16. **The process environment wins, and an empty process variable counts as unset.** With `MOLLY_PROVIDERS=` in the process and `MOLLY_PROVIDERS=claude` in the file, the file applies. The other reading would let an empty variable from a supervisor widen a Claude-only file to every provider.
17. **A file that is named or present and cannot be used stops the run** (`env_file_unreadable`, `env_file_invalid`). Only a missing default file is "no file". Continuing with every provider after failing to read a file that may say `claude` would fail open.
18. **A small parser, no dependency.** `NAME=value`, `export `, `#` comments, single or double quotes without escapes, no `$VAR` expansion, no multi-line values, one line per name. A repeated setting name is an error, so no reader has to know whether first or last wins.
19. **Errors name a line or a position and never a value or a path.** Test: `a_value_from_the_file_never_appears_in_output_or_errors`.

## Not done

- No end-to-end test runs the `molly-core` binary from a real hand-off under `MOLLY_PROVIDERS`. The routed refusal is tested at `build_providers_under` and at `SystemProviders::get` (`crates/molly-run/tests/provider_allow_list.rs`, which gets `provider_refused` with a `provider_excluded` detail). The step from `provider_refused` to the exit 5 stop `route_refused` is the existing `provider_stop` in `crates/molly-run/src/next.rs`.
- `molly_redaction::Redactor::of_process` collects values from the process environment. A key that comes only from the env file is not in it. The adapters never print the key, and the redactor's shape patterns still apply.
- `AnthropicApi::from_env` and `ClaudeCode::system` still read the process environment only. `build_providers` is the path that reads the file.
- The Laravel package does not read `MOLLY_PROVIDERS` or the env file.
- Tests of other crates that start `molly-core run` read `~/.molly/.env` of the machine they run on, as they already read `~/.molly/settings.json`. `crates/molly-core/tests/provider_allow_list.rs` sets `MOLLY_HOME` to an empty folder to avoid that.
