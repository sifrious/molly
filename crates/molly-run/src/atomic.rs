//! One atomic task, from intake to receipt, under one run id (MME-9517).
//!
//! A workflow with a `verification.red` stage asks more of a run than the loop of Milestone 1.
//! Before the first model request:
//!
//! 1. the context that the model gets is recorded (`context_selected`);
//! 2. the independent verifier runs the task's commands on the unpatched base
//!    (`molly-core verify --red`), and the run goes on only when the base builds and a protected
//!    test fails there (`red`);
//! 3. the protected files at the base are read by this process and by the verifier, compared
//!    with the contract that the task approves (`test_contract`), and locked (`test_locked`).
//!
//! Then the loop of [`next`](crate::next::next) runs as before, with three changes. A request
//! over `max_attempts`, lost requests included, ends the run (`budget_exhausted`). The code of an
//! attempt is applied once, between an `intent` and a `result` (`apply`), and a later process
//! reuses the recorded diff instead of applying it again. And a conclusion counts only when the
//! verified diff kept the lock: the verdict is about the locked base and this diff, the diff
//! changes authorized files only, and the protected files are still the locked ones after the
//! apply and at GREEN. The run never decides `PASS`; it can only take one away.
//!
//! A process that dies between two entries leaves the journal at one of four places that matter:
//! after RED and the lock, after a model request was sent, after the apply, and after the GREEN
//! verdict. [`gate`](gate::gate) settles what an earlier process began and never finished, and
//! everything that has a result is reused, so a resumed run asks, applies and verifies nothing
//! twice.
//!
//! A task with a `workflow` section (MME-9861) is an atomic task too, whatever its workflow file
//! says. [`workflow`] adds its stages: the RED record, the frozen contract, the approval at its
//! boundary, and the start of the implementation, all before the first model request.
//!
//! Everything here is decided from the plan and the journal, except [`shell`], which does the
//! steps. A workflow without `verification.red` and a task without `workflow` run exactly as
//! before.

pub mod effect;
pub mod gate;
pub mod green;
pub mod receipt;
pub(crate) mod shell;
pub mod workflow;

pub use effect::Effect;
pub use gate::{Gate, MAX_LOST, gate, lock_problems};
pub use green::{conclude, diff_paths, exhausted, guard};

use crate::plan::Plan;

/// Whether the plan runs one atomic task: its workflow has a `verification.red` stage, or its task
/// is a single dispatch with a `workflow` section.
#[must_use]
pub fn applies(plan: &Plan) -> bool {
    plan.inputs.workflow.requires_red() || plan.inputs.task.workflow.is_some()
}
