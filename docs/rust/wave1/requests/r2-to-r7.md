# R2 to R7: wire `route.select`

`crates/molly-route` is a library plus the binary `molly-route`. Nothing in `molly-run` or `molly-core` calls it yet.

1. `crates/molly-run/src/workflow.rs`: add the stage type `route.select` to `KNOWN_STAGES` (README "Workflow changes"). Its run step calls `molly_route::route(&molly_route::Request { handoff_bytes, config_bytes, baseline, attempts, routed_at: None })`, writes the returned document to `<evidence>/<run_id>/route-<attempt>.json`, and treats `decision.status == "refused"` as a stop with reason `route_refused` (exit 5, an ask). On `routed` it hands `decision.tier`, `provider` and `model` to the provider R1 built (`profile.model_source: route`).
2. `crates/molly-run/Cargo.toml`: `molly-route = { path = "../molly-route" }`. `molly-route` depends only on serde, serde_json and sha2.
3. `crates/molly-core/src/main.rs`: an optional `molly-core route` subcommand is a thin call to the same function. The `molly-route` binary already offers the same flags: `--handoff --routing --out [--baseline] [--history] [--routed-at]`.

Inputs the stage must supply: `baseline` from R4's `tarpit.baseline` receipt (`{status, receipt_sha256, accidental}`), and `attempts` from R6's ledger (`{number, previous: [{attempt, run_id, tier, outcome, fingerprint: {digest, inputs?}|null}]}`, the `route.json` `attempt` object).

## The caller resolves the pin

`molly-route` checks that `pinned_tier` in `handoff.json` has a tier, a `pinned_by`, a `decision_id` and a `reason`, and no other key. It cannot prove that a person made the pin. Before `route.select` hands a pinned hand-off to the router, it must resolve `pinned_tier.decision_id` against the human decision log (R5's decision lines) and stop the run with `route_refused` when no person's decision with that id and tier exists. No code path lets an agent or a model record that decision.

An Opus FAIL refuses the route whatever the hand-off pins. A person's answer to that ask comes back as a new hand-off with its own `handoff_id`.
