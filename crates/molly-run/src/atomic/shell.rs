//! The steps of an atomic task that touch the disk or another process: the RED verifier, the
//! digests of the protected files, the durable apply and the GREEN verification. Each step
//! writes the journal before and after its effect, so a process that dies in the middle leaves
//! an intent that the next one settles.
//!
//! The stage records of a workflow are redacted before they are journaled, so the bytes that the
//! bundle writes are the bytes whose digests the next records bind.

use molly_redaction::Redactor;
use serde_json::{Value, json};

use super::effect::{self, Effect};
use super::gate::{Gate, context_entry, lock_entry};
use super::green::{applied, apply_effect};
use super::workflow;
use crate::command::Command;
use crate::journal::Journal;
use crate::plan::Plan;
use crate::workspace::Workspace;
use crate::{Options, RunError, view};

/// Do what the gate asks for. `Refuse`, `Await` and `Open` ask for nothing here: the caller
/// concludes, waits or goes on with `next`.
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
        Gate::RedRecord => journal.append(red_record(plan, workspace, journal.entries())?)?,
        Gate::Freeze => {
            let entry = with_dispatch(plan, |dispatch| {
                let red_sha256 = recorded(workflow::red(journal.entries()), "RED")?;
                Ok(seal_redacted(
                    "contract_frozen",
                    &workflow::frozen_record(plan, dispatch, &red_sha256),
                ))
            })?;
            journal.append(entry)?;
        }
        Gate::Approve => {
            let entry = with_dispatch(plan, |dispatch| {
                let frozen_sha256 = recorded(workflow::frozen(journal.entries()), "frozen")?;
                let consent = plan.inputs.consent.as_ref();
                let mut entry = seal_redacted(
                    "approved",
                    &workflow::approval_record(dispatch, &frozen_sha256, consent),
                );
                entry["consent"] = Redactor::of_process().value(&workflow::consent_entry(consent));
                Ok(entry)
            })?;
            journal.append(entry)?;
        }
        Gate::Implement => {
            let approval_sha256 = recorded(workflow::approved(journal.entries()), "approval")?;
            journal.append(json!({
                "phase": "implementation_started",
                "approval_sha256": approval_sha256,
            }))?;
        }
        Gate::Refuse(_) | Gate::Await | Gate::Open => {}
    }
    Ok(())
}

/// The entry that records what RED proved: each pinned test with the digest of its bytes at the
/// verification revision, read from Git by this process, and the cases that the verifier reported.
fn red_record(plan: &Plan, workspace: &Workspace, entries: &[Value]) -> Result<Value, RunError> {
    with_dispatch(plan, |dispatch| {
        let red = Effect::Red {
            base: plan.base.clone(),
        };
        let receipt = effect::receipt(view::since_base(entries), &red)
            .ok_or_else(|| RunError::Io("RED record: the RED receipt is missing".to_owned()))?;
        let at_base = workspace.protected_at_base(&plan.inputs.task)?;
        let mut record =
            workflow::red_record(plan, dispatch, &receipt["result"]["verdict"], &at_base);
        let problems = workflow::red_problems(plan, dispatch, &record);
        if !problems.is_empty() {
            record["outcome"] = json!("NOT_RED");
        }
        let phase = if problems.is_empty() {
            "red_proven"
        } else {
            "red_not_proven"
        };
        let mut entry = seal_redacted(phase, &record);
        entry["problems"] = json!(problems);
        Ok(entry)
    })
}

/// The stage entry of a record, after the record went through the redactor.
fn seal_redacted(phase: &str, record: &Value) -> Value {
    workflow::sealed(phase, Redactor::of_process().value(record))
}

/// Call `step` with the `workflow` section of the task.
fn with_dispatch<T>(
    plan: &Plan,
    step: impl FnOnce(&crate::dispatch::Dispatch) -> Result<T, RunError>,
) -> Result<T, RunError> {
    let dispatch = plan.inputs.task.workflow.as_ref().ok_or_else(|| {
        RunError::Task("a workflow stage was asked for, and the task has no workflow".to_owned())
    })?;
    step(dispatch)
}

/// The digest of the record of a stage entry that has to be there.
fn recorded(entry: Option<&Value>, stage: &str) -> Result<String, RunError> {
    entry
        .and_then(|entry| entry["record_sha256"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| RunError::Io(format!("workflow: the {stage} record is missing")))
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
        // The same apply step as a run without a dispatch: the size limit of a file, the scope of
        // the task, the write paths of the stage profile, and the workspace's own refusals.
        None => {
            let profile = crate::run::writing_profile(&plan.inputs.workflow, journal.entries());
            let candidate = crate::run::apply(
                workspace,
                &plan.inputs.task,
                &profile,
                plan.inputs.workflow.max_file_bytes(),
                code,
            )?;
            (
                candidate.diff,
                candidate.refused.map(|blockers| blockers.join("; ")),
            )
        }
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
/// as the candidate has them right after it. The test lock is checked against these digests at
/// GREEN, so they come from the files that the candidate holds, not from the frozen base.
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
    let protected_sha256 = workspace.protected_in_candidate(&plan.inputs.task)?;
    journal.append(crate::entry::result(
        command,
        &json!({"diff": diff, "verdict": verdict, "protected_sha256": protected_sha256}),
    ))?;
    Ok(())
}
