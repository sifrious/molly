//! The loop of a run: ask [`next`] what to do, do it, and write it to the journal.

use std::path::Path;
use std::time::Instant;

use molly_redaction::Redactor;
use serde_json::json;

use crate::accounting::{attempts, summary};
use crate::atomic::{Gate, gate, guard, shell};
use crate::bundle::bundle;
use crate::command::Command;
use crate::durable::{Lease, elapsed_ms, now_ms};
use crate::found::find;
use crate::journal::Journal;
use crate::knowledge::ThreeGraphConfig;
use crate::next::{Action, next};
use crate::plan::Plan;
use crate::replay::{replay, summary_from};
use crate::{
    Options, RunError, Summary, check_local_model_url, entry, io, model, runid, setup, tracker,
    view,
};

/// Run a task end to end, durably. A run with an existing state directory resumes:
/// work that has a receipt is reused, an expired lease is reclaimed, and a run that
/// already concluded returns its result without doing anything.
///
/// # Errors
///
/// Returns [`RunError`] when the task, workflow or workspace cannot be set up, or
/// [`RunError::Lease`] when another live process holds the run or this process loses
/// its lease. Model and verification problems are not errors; they end in a verdict.
pub fn run(options: &Options) -> Result<Summary, RunError> {
    run_with_knowledge(options, None)
}

/// Run a task end to end with optional native three-graph knowledge retrieval (MME-9525).
///
/// When `knowledge` is `None`, behaves identically to [`run`] unless the resumed journal
/// already contains a committed `evidence_pack_frozen` entry (in which case the frozen pack
/// is loaded and verified fail-closed without querying any external store).
///
/// # Errors
///
/// Returns [`RunError`] when setup, lease acquisition/renewal, or frozen pack verification fails.
pub fn run_with_knowledge(
    options: &Options,
    knowledge: Option<&ThreeGraphConfig>,
) -> Result<Summary, RunError> {
    let started = Instant::now();
    let options = &setup::absolute(options)?;
    check_local_model_url(&options.ollama_url)?;
    let inputs = setup::read_inputs(options)?;
    let found = find(options, &inputs.task.id)?;
    if let Some(conclusion) = view::conclusion(&found.entries) {
        return replay(
            options,
            &found.run_id,
            &found.dir,
            &found.entries,
            &conclusion,
        );
    }
    found.check_resumable(&inputs)?;
    let (lease, previous) = Lease::acquire(&found.dir, &found.run_id, options.lease_ttl_ms)?;
    let mut journal = Journal::open(&found.dir, &found.run_id, &lease)?;
    journal.append(setup::leased(&lease, &previous))?;
    let (plan, workspace) = match setup::prepare_with_knowledge(
        options,
        knowledge,
        &found,
        inputs,
        lease.epoch,
        Some(&lease),
        &mut journal,
    ) {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = lease.release();
            return Err(error);
        }
    };
    let atomic = plan.inputs.workflow.requires_red();
    let mut applied: Option<String> = None;
    while view::conclusion(journal.entries()).is_none() {
        lease.check()?;
        let action = if atomic {
            match gate(&plan, journal.entries()) {
                Gate::Open => guard(
                    &plan,
                    journal.entries(),
                    next(&plan, journal.entries(), applied.take().as_deref()),
                ),
                Gate::Refuse(conclusion) => Action::Conclude(conclusion),
                step => {
                    shell::step(options, &plan, &workspace, &mut journal, step)?;
                    continue;
                }
            }
        } else {
            next(&plan, journal.entries(), applied.take().as_deref())
        };
        match action {
            Action::Warm => {
                journal.append(model::warm(&options.ollama_url, &plan.inputs.workflow))?;
            }
            Action::Settle {
                command,
                lost_epoch,
            } => {
                journal.append(entry::interrupted(&command, lost_epoch))?;
            }
            Action::Ask { command, prompt } => {
                journal.append(entry::intent(&command))?;
                record_prompt(&found.dir, &command, &prompt);
                post(options, &plan, &mut journal, &lease)?;
                let reply = model::ask(&options.ollama_url, &plan.inputs.workflow, &prompt);
                record_model_reply(&found.dir, &command, &reply);
                journal.append(entry::result(&command, &reply))?;
            }
            Action::Apply { code } if atomic => {
                applied = Some(shell::apply(&plan, &workspace, &mut journal, &code)?);
            }
            Action::Apply { code } => {
                applied = Some(workspace.apply(&plan.inputs.task.authorized_files[0], &code)?);
            }
            Action::Verify { command, diff } if atomic => {
                shell::verify(options, &plan, &workspace, &mut journal, &command, &diff)?;
                post(options, &plan, &mut journal, &lease)?;
            }
            Action::Verify { command, diff } => {
                journal.append(entry::intent(&command))?;
                let verdict = workspace.verify(options, &command, &diff)?;
                journal.append(entry::result(
                    &command,
                    &json!({"diff": diff, "verdict": verdict}),
                ))?;
                post(options, &plan, &mut journal, &lease)?;
            }
            Action::Conclude(conclusion) => {
                journal.append(entry::intent(&Command::Conclude))?;
                let wall_ms = elapsed_ms(started);
                let evidence = runid::create_contained(
                    &options.evidence_root,
                    &plan.run_id,
                    !found.entries.is_empty(),
                )?;
                // The bundle has to be complete before the journal says that the run is
                // concluded.
                for (path, bytes) in bundle(
                    &plan,
                    journal.entries(),
                    &conclusion,
                    wall_ms,
                    now_ms(),
                    &Redactor::of_process(),
                ) {
                    write(&evidence.join(path), &bytes)?;
                }
                let requests = attempts(&plan, journal.entries(), &conclusion);
                let summary_value = summary(&requests, &conclusion, wall_ms);
                journal.append(entry::result(&Command::Conclude, &summary_value))?;
                post(options, &plan, &mut journal, &lease)?;
            }
        }
    }
    lease.release()?;
    workspace.remove();
    let conclusion = view::conclusion(journal.entries()).unwrap_or_default();
    Ok(summary_from(
        &plan.run_id,
        &found.dir,
        &conclusion,
        &options.evidence_root,
        false,
    ))
}

fn post(
    options: &Options,
    plan: &Plan,
    journal: &mut Journal,
    lease: &Lease,
) -> Result<(), RunError> {
    if let Some(config) = &options.tracker {
        tracker::post(config, &plan.run_id, journal, lease)?;
    }
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), RunError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io("mkdir"))?;
    }
    std::fs::write(path, bytes).map_err(io("write"))
}

fn record_prompt(dir: &Path, command: &Command, prompt: &str) {
    use std::io::Write as _;
    let Command::ModelRequest {
        attempt,
        stage,
        prompt_sha256,
    } = command
    else {
        return;
    };
    let redactor = Redactor::of_process();
    let redacted = String::from_utf8_lossy(&redactor.text(prompt.as_bytes())).into_owned();
    let line = json!({
        "attempt": attempt,
        "stage": stage,
        "prompt_sha256": prompt_sha256,
        "prompt": redacted,
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("prompts.jsonl"))
    {
        let _ = writeln!(file, "{line}");
    }
}

fn record_model_reply(dir: &Path, command: &Command, reply: &serde_json::Value) {
    use std::io::Write as _;
    let Command::ModelRequest {
        attempt,
        stage,
        prompt_sha256,
    } = command
    else {
        return;
    };
    let redactor = Redactor::of_process();
    let response = reply["response"]
        .as_str()
        .map(|s| String::from_utf8_lossy(&redactor.text(s.as_bytes())).into_owned());
    let error = reply["error"]
        .as_str()
        .map(|s| String::from_utf8_lossy(&redactor.text(s.as_bytes())).into_owned());
    if response.as_deref().unwrap_or("").is_empty() && error.as_deref().unwrap_or("").is_empty() {
        return;
    }
    let line = json!({
        "attempt": attempt,
        "stage": stage,
        "prompt_sha256": prompt_sha256,
        "response": response,
        "error": error,
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("prompts.jsonl"))
    {
        let _ = writeln!(file, "{line}");
    }
}
