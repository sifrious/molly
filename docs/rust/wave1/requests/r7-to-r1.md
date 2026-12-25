# R7 request to R1 (providers)

1. **Journal usage.** On the `model_request` result entry write, beside the reply, `result.attempt_usage`:

   ```json
   {"tier": "sonnet", "provider": "claude-code", "model": "claude-sonnet-5-5",
    "input_tokens": 1200, "output_tokens": 300, "cache_read_tokens": null,
    "cache_write_tokens": null, "cost_usd": null, "route_sha256": null}
   ```

   Strings are `common.schema.json`'s `tier` and `provider`. Counts the provider did not report are `null`, never 0. `cost_usd` only for `anthropic-api`. `model` is the model the provider says answered (a routed patch stage has no workflow model, so `attempt.v1`'s `model` comes from here). `molly_run::accounting::usages_from_journal` reads it; `with_usage` fills `cost_class` from `provider`.
2. **What R7 gives you** (all in `molly_run::workflow`): `Workflow::inference()`, `providers()`, `uses_ollama()`, `uses_claude()`, `lists_metered()`; `Workflow::patch_profile()` and `repair_profile()` (`Profile`: `model_source`, `tools`, `write_paths`, `token_cap: Option<TokenCap{prompt_tokens, completion_tokens}>`, `output_schema`); `Workflow::patch_model_from_route()`; `molly_settings::allow_metered(&settings)` for `metered_not_allowed`.
3. **Loopback rule.** `check_local_model_url` is yours and unchanged; call it only when `workflow.uses_ollama()`.
