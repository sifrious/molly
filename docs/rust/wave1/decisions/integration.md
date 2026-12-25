# Wave 1 integration decisions

Branch `wave1/integration`, from `wave1/base` (33c63690). Every merge and fix stays on this Mac; nothing is pushed and `main` is unchanged. Where a choice was open, the integration took the option that fails closed and matches `contracts/wave0`.

## Merges

1. **Order.** `wave0/0a-contracts`, then R1, R2, R5, R7, R8, R3, R6 (`7d0b44ca`) and R4. R4 had been merged before R6 was committed. The branch was rebuilt from the R3 merge so the history follows the plan's order: R6, then R4, then the Tarpit fix. A diff of the old tip and the new one showed only R6's content and the fixes made for it.
2. **One conflict.** `crates/molly-run/src/run.rs` (R3 and R6). Both sides are kept: R6's `Budget::of_task` and `next_with`, and R3's multi-file `Candidate`, whose diff is passed to `next_with`.

## Fixes the merges needed

3. **molly-route reads route 1.1 and routing-config 1.1** (contracts revision 3). `Baseline` gains `handoff_sha256` and `files`; `Request` gains `current_files`. When the caller passes `current_files`, a baseline without both fields, or with files that are not the authorized files at their current content, is stale and refused as `missing_field`, as README rule 1 says. When it does not, the 1.0 checks apply. `local.tier_zero` applies the three new limits with their defaults. `model_id` takes one bracketed variant. The contract tests compare every paired fixture byte for byte, real hashes included.
4. **molly-gate refuses a failed decisions log with `DECISION_LOG_INVALID`** (exit codes 1.1). A log outside the repository or one that fails its checks gives that code. An I/O failure keeps the code of the gate that asked.
5. **molly-mcp tests follow molly-mcp-tools 1.1.** Merry's subset equals `VERIFY_READ_OPERATIONS`; the stricter limits are in `enforced_input_schema`.
6. **R3's case folding wins over a base test.** The base test expected a file in `src/Target/` to be written. R3 decision 9b refuses it as `left_out_path`, because a Mac folds case. The test is renamed and now expects exit 1 and the refusal in the journal.
7. **The fingerprint parity test expects the real digest** (`376c22e6…`), which revision 3 put in the fixture.

## Owner rules added at integration

8. **A pin never lowers the route of a change in a sensitive area** (owner decision 2026-12-21). R2 did not implement this. `crates/molly-route/src/rules.rs`: when the change is sensitive and `pinned` matched first, a later matching rule with a higher tier wins, and its reason names the pin. `rules_matched` keeps its order. Test `a_pin_never_lowers_a_change_in_a_sensitive_area`. README rule 4 records it (contracts revision 4).
9. **A pin resolves against the decisions log.** `molly_gate::gate::resolve_pin(pin, repo)` accepts a pin only when the log holds a `choice` record with its `decision_id`, whose `choice` is the pinned tier and whose `by.name` is `pinned_by`. Read only. Test `a_pin_resolves_only_to_a_persons_choice_of_that_tier`. The run loop does not call it yet (item 19).
10. **The routing threshold is four or more files, or a sensitive area.** The routing-config defaults already say this (`opus.min_authorized_files` 4). The contract fixtures cover 3 files to Sonnet, 4 and 5 to Opus, and a sensitive change to Opus (`fixtures/route/minimal.json`, `parity.json`, `five-files.json`, `full.json`). molly-route's contract tests produce each one byte for byte.

## Wiring

11. **`Workflow::require_supported` runs at setup.** `crates/molly-run/src/setup.rs` reads the workflow with `load_workflow_v1` and refuses, before any request, a workflow the loop cannot run (`RunError::Workflow`, exit 1). `LoopCaps::integrated()` equals `LoopCaps::today()`: the five original stage types, `local-only`, no routed model, no profiles. `route.select`, `tarpit.baseline`, `tarpit.delta`, `claude`, `mixed` and any profile are refused by name. A `workflow.v1` file the old loader took and `load_workflow_v1` refuses (a `model` on a deterministic stage, for example) is now refused; the fixtures under `crates/molly-run/fixtures` all load.
12. **`when` values have one source.** `next.rs` uses `workflow::WHEN_VALUES`. That list has `none`, which the loader accepts and the loop treats as never holding.
13. **Per-file checks in `run.rs` `apply`.** In order: `reply::edits_within` with `workflow.max_file_bytes()` (a larger file is `file_too_large`); R3's scope refusals (`protected_path`, `path_escape` and the rest, so the reply hears the most exact reason); then `Profile::may_write` for each file, with the profile of the stage being applied (`repair` takes the repair profile, any other stage the patch profile). A file it refuses is `not_writable: <path>`. The whole reply is refused, unwritten, as R3 does. While profiles are refused at setup, `may_write` is the authorized-files check, so it adds no refusal today; it is in place for when profiles are wired.
14. **R3's `</file>` trim guard** is in `prompt.rs` `new_contents`: it returns the files envelope unchanged.
15. **Workflow budget limits.** `run.rs` builds `Budget::of_task(..).with_limits(..)` from `workflow.budget_limits()`.
16. **One live run per task** (R6 decision 24). R6 reads the ledger once at the start, so two runs of one task started together would not see each other. `run.rs` takes a second lease, `state/.task-leases/<sha256 of id NUL repo NUL revision>/lease.json`, for the life of the run, checks it in the loop and releases it at the end. Another run's live lease refuses with exit 4, like the run lease. The same run id takes its own task lease over (`Lease::acquire_for_task`), because the run lease it already holds proves the earlier holder is gone; a resumed run waits for one lease, not two. `Prior::from_state` skips the folder: it has no journal.
17. **The `--handoff` gate.** `molly-core run --handoff <file>` calls `molly_gate::gate::check_handoff` before the run. A refusal prints the `gate_refusal` document and exits 6, with no request and no state written. An unreadable hand-off is exit 1. `molly-gate` is now a dependency of `molly-core`. Without `--handoff` a run behaves as before.
18. **Tarpit reviews go through molly-provider.** `crates/molly-tarpit/src/provider.rs`, R4's copy of the contract trait, is replaced by `pub use molly_provider as provider`, so Tarpit and the run share one trait and one set of fakes. Test `provider_passthrough.rs` sends a review through the Ollama adapter over `FakeHttp`.

## Not done

19. **The route step.** No run calls molly-route. `route.select` stays refused at setup (item 11), so no workflow can reach a route it cannot follow. To wire it: a `route.rs` step in molly-run that builds the request with `current_files`, calls `resolve_pin` when the hand-off has a pin, writes `route-<attempt>.json`, stops `route_refused` on a refusal, and picks the provider from the route through molly-provider; then set `LoopCaps::route`.
20. **Provider selection.** The loop still calls Ollama through `model.rs`. Claude providers are not built, and `claude` and `mixed` stay refused.
21. **Escalation** (`retry_to` a `route.select` stage, R6 decision 8). Depends on item 19.
22. **approve-and-land.** `check_approval` returns the decisions it checked, not the approval record. Landing needs that record (its `files`, `file_modes` and snapshot head) for `worktree::landing_commit`, then `git update-ref <branch> <commit> <parent>`. A `molly-gate land` command reading the record from the log, with tests on a temp gate home and a temp repository, is more than a small change.
23. **Tarpit in the loop.** The stage types are known to `workflow.v1` and refused by the loop (tests in `crates/molly-run/tests/integration_wiring.rs`). Still to do when they are wired: pass every authorized file to `baseline()`; feed `route_input` the receipt sha256 from `write_route_input()`; treat `review_failed` and `missing` as stops; keep the `DirCache` under Molly's state root, never in the workspace.
24. **attempt.v1 records.** `accounting::with_usage` makes them and its tests validate them against the schema, but the run does not write them yet. The run's `run-result.v1` output is validated against the schema in `crates/molly-core/tests/run_result_contract.rs` (a pass, a budget stop, a gate refusal). Route output is checked byte for byte against the contract fixtures in molly-route.
25. **Tier zero writes provider `ollama`.** Contracts revision 4 allows provider `none` for a tier-zero attempt. Molly still writes `ollama` with model `tier-zero`, which stays valid.
26. **R1 cost.** `estimated_cost_usd` and routing-config `prices` are read by molly-provider but not totalled by the run.

## Contracts revision 4

27. Revision 4 folds in R4's and R7's contract issues, Merry's M4, M6 (item 5) and V1 issues, and the pin rule. The files and the CHANGELOG entry are in `contracts/wave0/README.md`. `php contracts/wave0/validate.php` checks every fixture. Revision 3's real fingerprint digests and validate.php's fingerprint and pairing checks were already in place and still pass.
