# Visual task origin

`crates/molly-run/src/visual.rs` checks a frozen visual origin against an existing standalone task. `load_visual_task` first calls the existing `load_task` function. The adapter then checks the sidecar and returns a `VisualIntake` with the task, unchanged task bytes, and origin. `execution_status()` always returns `NOT_RUN`. `execution_blocker()` returns `visual_budget_not_bound`. `evidence_verified()` always returns `false` because intake reads no artifact bytes. No run starts during intake.

The sidecar contract is `sifrious.swarf-work-origin`, version 1. The schema and six shared fixtures live in `crates/molly-run/tests/fixtures/visual-origin/`. The fixtures use synthetic identities and digests. They do not prove that a real capture exists or that a UI change passes verification.

## Caller requirements

Pass a `visual::Binding` from the application's existing authorization record. The binding contains the frozen payload digest, actor, grant, tenant, project, repository, workspace and exact base revision. Never read those trusted values from the sidecar being checked. The caller must resolve and recheck the grant before dispatch.

The adapter requires the existing task ID to equal `intent_id`, the task description to equal `desired_result`, and the ordered task acceptance descriptions to equal the sidecar criteria. Allowed and protected file sets must match. Every selected pin must have confirmed source within an allowed file at the same base revision. Unique criterion IDs, pin IDs and comment revision IDs preserve each origin independently.

The canonical payload digest excludes `payload_sha256`. Object keys sort recursively, arrays keep their order, and JSON uses compact UTF-8 encoding. Floating point numbers, unknown fields, duplicate object fields and sidecars larger than 262144 bytes are refused. The digest binds a frozen submission. A digest does not grant permission.

## Supported intake

Only `implement` with `source-sufficient` evidence passes this adapter. Available source evidence is required. Capture entries, when present, must match the pin's capture digest. The adapter reads no artifact bytes and does not trust an `available` flag as proof of asset access. Before dispatch, the existing caller must resolve authorized evidence handles and verify artifact bytes against their digests.

`investigate` is not a write request. `investigate-then-implement` is refused until a separate approved, frozen investigation result can bind the write task. `pixels-required` is refused because this adapter has no pixel consumer. Unresolved and whole-screen source selections cannot authorize a write.

The sidecar requires local execution, no metering and no fallback. The adapter validates finite budget values and returns those limits as data. The current task contract cannot bind all sidecar limits. Execution remains blocked until the existing execution owner binds and enforces the complete budget. Calling `molly-core run` directly does not load this sidecar or enforce its budget. No live dispatch integration ships with this adapter.

The ordinary task loader, workspace isolation, protected-test approval, independent verifier and run journal keep their current behavior. This adapter adds no provider, network operation, queue or writable lifecycle.

## Verification

Run the portable intake tests without inference:

```bash
cargo test --offline --locked -p molly-run --test visual_origin
```

`crates/molly-run/tests/visual_origin.rs` checks shared fixture digests, multi-pin and comment revision identity, trusted bindings, exact task scope, stale and tampered input, unsupported modes, source availability and policy refusals. The tests do not establish live browser, model or runner acceptance.
