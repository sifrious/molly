# R1 to R7: wiring molly-provider

`crates/molly-provider` is built and tested on branch `wave1/r1-provider`. It needs nothing from you to pass its tests. To use it in a run:

1. `crates/molly-run/Cargo.toml`: add `molly-provider = { path = "../molly-provider" }`. (Add `molly-provider = { path = "crates/molly-provider" }` to `[workspace.dependencies]` if you prefer the workspace form; R1 did not touch the root file beyond the members line.)
2. `workflow.rs`: parse `runtime.inference` with `molly_provider::Inference::parse` and `runtime.providers` with `ProviderKind::parse`, then call `molly_provider::build_providers(inference, listed, &ProviderConfig { ollama_url, allow_metered })`. `local-only` still builds only Ollama and still refuses a non-loopback `--ollama`.
3. `model.rs` (R1's file, left alone until you wire): replace `warm` and `ask` with calls to the `Provider` trait. The Ollama request bytes are the same as `model.rs` sends today (`crates/molly-provider/src/ollama.rs` tests assert the body). The journal keys stay `response`, `prompt_tokens`, `completion_tokens`, `total_duration_ns`, `request_ms`.
4. `accounting.rs`: write `AttemptUsage::to_json()` (`tier`, `provider`, `usage`, `route_sha256`) into each attempt, using `AttemptUsage::answered` or `unanswered`. `prompt_tokens` and `completion_tokens` stay equal to `usage.input_tokens` and `usage.output_tokens`.
5. Error mapping: `Unavailable`, `Timeout`, `RateLimited` give outcome `model_unavailable`; `Invalid` gives `invalid_output`; `Interrupted` gives `interrupted`; `TokenCap` and `RateLimited` without a fallback give exit 5 (`token_cap_reached`, `usage_window_exhausted`) as `contracts/wave0/exit-codes.md` says.
6. `Ollama::with_output_cap(true)` sends `num_predict` from the stage's `token_cap.completion_tokens`. It is off by default so existing runs keep their request bytes. Turn it on for profiled stages if you want the cap enforced.
7. Claude's `input_tokens` excludes cache tokens: cache reads and writes are reported separately (`cache_read_tokens`, `cache_write_tokens`), so `prompt_tokens` in accounting is the uncached input only. Add the cache counts if a total is wanted.
8. `AttemptUsage::to_journal_json()` is the flat `result.attempt_usage` object (`tier`, `provider`, `model`, the four counts, `cost_usd`, `route_sha256`).
9. Fakes (`FakeHttp`, `FakeRunner`, `FakeProvider`) need `features = ["testing"]` on the dependency.
10. A `claude-code` stage may name only `Read`, `Grep` and `Glob`; other tool names give `ProviderError::Unsupported`.
11. For R2, R4, R6 and R7: `FakeProvider`, `FakeHttp` and `FakeRunner` exist only with `features = ["testing"]` on the `molly-provider` dependency (dev-dependencies are enough).
12. A `claude-code` stage that names tools needs `ClaudeCode::with_workspace(dir)`: Read, Grep and Glob are limited to that directory. Without it the request is `Unsupported`.
