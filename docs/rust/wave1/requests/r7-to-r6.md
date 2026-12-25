# R7 note for R6 (budgets, `retry_to`, `when`) and R3 (multi-file)

Not changes to files you own; what you can call.

- `Stage.retry_to` and `Stage.when` are still `Option<String>` as parsed today. `load_workflow` checks `retry_to` names a stage. `Workflow::stage_by_id(id)` finds it. New stage ids you may meet: `route.select`, `tarpit.baseline`, `tarpit.delta` (in `KNOWN_STAGES`).
- `Workflow::max_attempts()` is unchanged (patch plus repair attempts).
- R3: `Profile::may_write(path, authorized_files)` and `Profile::writable(authorized_files)` give the paths a stage's reply may change (intersection of `write_paths` and the task's authorized files); `OutputSchema::MultiPatch` is `molly.multi_patch.v1`. Protected files are still yours to refuse.
- R6: when the loop applies a tier-zero patch, call `pack::tier_zero::apply(edits, &workflow.patch_profile(), &task.authorized_files, &task.protected, read, Limits::default())` before a model request when the route tier is `local` and a `molly.tier_zero.v1` file exists; on `Ok` record `accounting::tier_zero_usage(attempt, route_sha256)`; on `Err(Declined)` journal `Declined::code()` and send the model request as usual. Needs `pub mod pack;` (r7-to-lead.md).
- Token caps: `Profile.token_cap` is per attempt; the provider refuses a request over it with `ProviderError::TokenCap` and the run stops `token_cap_reached` (exit 5).
