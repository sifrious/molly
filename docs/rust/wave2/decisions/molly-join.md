# Wave 2 decisions: Molly join

Branch `wave2/molly-join`, from `wave1/integration` (e9885162). Every choice below was made without stopping to ask. Where the notes disagreed, the option that fails closed and matches `contracts/wave0` won.

## Prior::from_state (item 8)

1. **A state root or entry that cannot be read stops the task.** `Prior::from_state` used to skip a state root it could not list, an entry it could not read, and any entry whose metadata failed (`is_dir()` is false on an error, so a dangling link was skipped). Each may hide attempts of this task, so each is now listed in `Prior.unreadable` and `Budget::refuse` stops the run with `task_attempts_exhausted`, naming the path. A state root that does not exist yet holds no attempts. Test: `a_state_root_or_entry_that_cannot_be_read_stops_the_task` (`crates/molly-run/tests/budget.rs`).
