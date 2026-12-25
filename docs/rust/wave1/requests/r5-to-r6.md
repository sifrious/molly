# R5 to R6: refuse a run at exit 6 when its human gates do not hold

`crates/molly-core/src/main.rs` has no owner in the wave 1 table. R6 adds exit 5 to the same function, `run_task`, so this request goes to R6; the coordinator may hand it to whoever owns `main.rs`. `molly-gate` (branch `wave1/r5-human-gates`) builds and passes its tests without this change.

## Why

`contracts/wave0/exit-codes.md` gives exit 6 to R5: "a human gate is not satisfied, so the run refused to start", stdout `run-result.v1` `gate_refusal`. `molly-gate` has the check; `molly-core run` does not call it yet.

## The change

1. `crates/molly-core/Cargo.toml`: add `molly-gate = { path = "../molly-gate" }` under `[dependencies]`.
2. `crates/molly-core/src/main.rs` `run_task`: accept `--handoff <handoff.json>` in the `flags(...)` list, and before `molly_run::run(&options)`:

```rust
if let Some(handoff) = optional("--handoff") {
    let document: serde_json::Value = std::fs::read(handoff)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| Failure::Read(format!("{handoff}: not a readable hand-off")))?;
    // check_handoff reads the task file itself and refuses a hand-off whose `task` differs.
    match molly_gate::gate::check_handoff(&document, &options.task) {
        // Keep pass.to_json() for the run's evidence (gate.json): the log head it read lets a
        // later `molly-gate audit` show whether the log was rewritten after the run.
        Ok(_pass) => {}
        Err(refusal) => return Ok((refusal.to_json().to_string(), 6)),
    }
}
```

3. Exit code mapping: `6` must reach the process exit status unchanged, as `4` does today.

## Rules for the change

- The checks take no gate home: each resolves `~/.molly/gate` from the user database itself, and `GateHome::at` is private to `molly-gate`. Do not add a way to pass one: an agent that can start `molly-core` could point it at a log it wrote.
- No flag or variable may skip the check once `--handoff` is given.
- Without `--handoff`, a run behaves as today. Merry's dispatch (M2) passes `--handoff` for every parity run, so every run that can lead to a landed change is gated. If the coordinator prefers to gate every run, call `molly_gate::gate::check_before_run(&TaskFacts::read(&options.task)?, &options.task)` when `--handoff` is absent; the `molly-core` tests that run fixture tasks would then need locks written by a person, so that choice needs its own decision.
- Landing (`approve-and-land`, stage 14) calls `molly_gate::gate::check_approval` with the run id; that belongs to whoever lands the change, not to `run`.
