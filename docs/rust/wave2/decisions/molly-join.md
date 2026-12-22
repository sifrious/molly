# Wave 2 decisions: Molly join

Branch `wave2/molly-join`, from `wave1/integration` (e9885162). Every choice below was made without stopping to ask. Where the notes disagreed, the option that fails closed and matches `contracts/wave0` won.

## Prior::from_state (item 8)

1. **A state root or entry that cannot be read stops the task.** `Prior::from_state` used to skip a state root it could not list, an entry it could not read, and any entry whose metadata failed (`is_dir()` is false on an error, so a dangling link was skipped). Each may hide attempts of this task, so each is now listed in `Prior.unreadable` and `Budget::refuse` stops the run with `task_attempts_exhausted`, naming the path. A state root that does not exist yet holds no attempts. Test: `a_state_root_or_entry_that_cannot_be_read_stops_the_task` (`crates/molly-run/tests/budget.rs`).

## Test gate (support for items 1 and 7)

2. **`molly_gate::testing::TestGate`, behind the `testing` feature.** The public checks resolve the account's own gate home (R5 decision 19), so no other crate can point them at a prepared log, and the tests must never create `~/.molly`. The run loop's tests still need a hand-off that passes `check_handoff` and a pin that `resolve_pin` accepts. `TestGate::at(dir)` gives a gate home in a temp folder, the same checks over it (`check_handoff_in`, `resolve_pin_in`), and two writers that record as the crate's own test person: `lock` (through `prepare_lock`, so the RED run is real) and `choose`. `Person::for_tests` is compiled under `cfg(any(test, feature = "testing"))`. No release build has the module. `testing_is_only_a_dev_dependency` (`crates/molly-gate/tests/only_a_person_writes.rs`) fails when a crate turns the feature on outside `[dev-dependencies]` or names `molly_gate::testing` outside a `tests` folder. The compile_fail doctests run without the feature and still hold. Cargo unifies dev-dependency features while tests build, so a `molly-core` binary built by `cargo test` contains the module, but no code path of the binary calls it.
