//! The steps of an atomic task that touch the disk or another process: the RED verifier, the
//! digests of the protected files, the durable apply and the GREEN verification. Each step
//! writes the journal before and after its effect, so a process that dies in the middle leaves
//! an intent that the next one settles.

use serde_json::json;

use super::effect::{self, Effect};
use super::gate::{Gate, context_entry, lock_entry};
use super::green::{applied, apply_effect};
use crate::command::Command;
use crate::journal::Journal;
use crate::plan::Plan;
use crate::workspace::Workspace;
use crate::{Options, RunError, view};

/// Do what the gate asks for. `Refuse` and `Open` ask for nothing here: the caller concludes or
/// goes on with `next`.
///
/// # Errors
///
/// Returns [`RunError`] when the journal cannot be written or Git cannot read the base.
pub(crate) fn step(
    options: &Options,
    plan: &Plan,
    workspace: &Workspace,
    journal: &mut Journal,
    gate: Gate,
) -> Result<(), RunError> {
    match gate {
        Gate::Context => journal.append(context_entry(plan))?,
        Gate::Settle(entry) => journal.append(entry)?,
        Gate::Red(effect) => {
            journal.append(effect::intent(&effect))?;
            let verdict = workspace.red(options);
            journal.append(effect::result(&effect, &json!({ "verdict": verdict })))?;
        }
        Gate::Lock => {
            let at_base = workspace.protected_at_base(&plan.inputs.task)?;
            let red = Effect::Red {
                base: plan.base.clone(),
            };
            let since = view::since_base(journal.entries());
            let entry = effect::receipt(since, &red)
                .map(|receipt| lock_entry(plan, receipt, &at_base))
                .ok_or_else(|| RunError::Io("test lock: the RED receipt is missing".to_owned()))?;
            journal.append(entry)?;
        }
        Gate::Refuse(_) | Gate::Open => {}
    }
    Ok(())
}

/// Apply `code` once for its attempt, and give the diff. An apply that an earlier process
/// recorded is not done again: its diff is the answer.
///
/// # Errors
///
/// Returns [`RunError`] when the journal or the candidate cannot be written.
pub(crate) fn apply(
    plan: &Plan,
    workspace: &Workspace,
    journal: &mut Journal,
    code: &str,
) -> Result<String, RunError> {
    let effect = apply_effect(plan, journal.entries(), code);
    if let Some(diff) = applied(journal.entries(), &effect) {
        return Ok(diff);
    }
    let file = plan
        .inputs
        .task
        .authorized_files
        .first()
        .ok_or_else(|| RunError::Task("the task names no authorized file".to_owned()))?;
    journal.append(effect::intent(&effect))?;
    let (diff, refused) = match workspace.link_on_the_way(file) {
        Some(link) => (
            String::new(),
            Some(format!(
                "{file} leads through the link {link} in the candidate, so writing it could change another file"
            )),
        ),
        None => (workspace.apply(file, code)?, None),
    };
    let protected_sha256 = workspace.protected_in_candidate(&plan.inputs.task)?;
    journal.append(effect::result(
        &effect,
        &json!({
            "effect_id": effect.id(&plan.run_id),
            "file": file,
            "diff": diff,
            "diff_sha256": molly_verify::sha256_hex(diff.as_bytes()),
            "protected_sha256": protected_sha256,
            "refused": refused,
        }),
    ))?;
    Ok(diff)
}

/// Have the independent verifier judge `diff`, and record its verdict with the protected files
/// as they are at the base right after it.
///
/// # Errors
///
/// Returns [`RunError`] when the journal cannot be written or Git cannot read the base.
pub(crate) fn verify(
    options: &Options,
    plan: &Plan,
    workspace: &Workspace,
    journal: &mut Journal,
    command: &Command,
    diff: &str,
) -> Result<(), RunError> {
    journal.append(crate::entry::intent(command))?;
    let verdict = workspace.verify(options, command, diff)?;
    let protected_sha256 = workspace.protected_at_base(&plan.inputs.task)?;
    journal.append(crate::entry::result(
        command,
        &json!({"diff": diff, "verdict": verdict, "protected_sha256": protected_sha256}),
    ))?;
    Ok(())
}
