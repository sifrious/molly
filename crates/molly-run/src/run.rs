//! The loop of a run: ask [`next`] what to do, do it, and write it to the journal.

use std::path::Path;
use std::time::Instant;

use molly_redaction::Redactor;
use serde_json::json;

use crate::accounting::{attempts, summary};
use crate::atomic::{Gate, gate, guard, shell, workflow};
use crate::bundle::{bundle, paused};
use crate::command::Command;
use crate::durable::{Lease, elapsed_ms, now_ms};
use crate::found::find;
use crate::journal::Journal;
use crate::knowledge::ThreeGraphConfig;
use crate::next::{Action, next};
use crate::plan::Plan;
use crate::replay::{replay, summary_from};
use crate::{
    Options, RunError, Summary, check_local_model_url, entry, io, model, preflight, runid, setup,
    tracker, view,
};

/// Run a task end to end, durably. A run with an existing state directory resumes:
/// work that has a receipt is reused, an expired lease is reclaimed, and a run that
/// already concluded returns its result without doing anything.
///
/// A single dispatch (a task with a `workflow` section) that reaches its human boundary without
/// consent stops there with the verdict `AWAITING_APPROVAL` and is not concluded: the same run
/// id with `--consent` resumes it after its frozen contract.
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
    let workflow_id = inputs
        .task
        .workflow
        .as_ref()
        .map(|dispatch| dispatch.id.clone());
    let found = find(options, &inputs.task.id, inputs.task.workflow.as_ref())?;
    if let Some(conclusion) = view::conclusion(&found.entries) {
        return replay(
            options,
            &found.run_id,
            &found.dir,
            &found.entries,
            &conclusion,
        )
        .map(|summary| Summary {
            workflow_id,
            ..summary
        });
    }
    found.check_resumable(&inputs)?;
    // The verifier and the copy of a killed process are left behind in the temp directory. The
    // sweep takes only the ones of processes that are gone, so this run leaves the live ones alone.
    molly_verify::remove_stale_scratch();
    let (lease, previous) = Lease::acquire(&found.dir, &found.run_id, options.lease_ttl_ms)?;
    let mut journal = Journal::open(&found.dir, &found.run_id, &lease)?;
    journal.append(setup::leased(&lease, &previous))?;
    let (mut plan, workspace) = match setup::prepare_with_knowledge(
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
    // Before anything is asked: can this machine run the commands of the task? A failed check
    // ends the run in `next` with `NOT_RUN`, and no model request is sent (MME-9774).
    let fixture = setup::fixture(options, &plan.inputs.task);
    plan.preflight = preflight::check(options, &found.dir, &fixture, &plan, &workspace.trusted);
    let atomic = crate::atomic::applies(&plan);
    let dispatched = plan.inputs.task.workflow.is_some();
    let mut applied: Option<String> = None;
    let mut waiting = false;
    let mut model_checked = false;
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
                Gate::Await => {
                    wait_for_consent(options, &plan, &mut journal)?;
                    waiting = true;
                    break;
                }
                step => {
                    shell::step(options, &plan, &workspace, &mut journal, step)?;
                    continue;
                }
            }
        } else {
            next(&plan, journal.entries(), applied.take().as_deref())
        };
        // The model is checked once in each process, right before it is first needed, so that a
        // run waiting at its human boundary is not ended by a model that it does not ask yet.
        if !model_checked && matches!(action, Action::Warm | Action::Ask { .. }) {
            model_checked = true;
            let check = preflight::model(&options.ollama_url, plan.inputs.workflow.model());
            let failed = !check.failures.is_empty();
            plan.preflight.add(check);
            if failed {
                // `next` decides again, and ends the run without a request.
                continue;
            }
        }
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
                // A dispatch brackets the request: an open one is a model effect nobody can rule out.
                let request_id = dispatched.then(|| workflow::request_id(&command, plan.epoch));
                if let Some(id) = &request_id {
                    journal.append(workflow::model_request(id, &command))?;
                }
                record_prompt(&found.dir, &command, &prompt);
                post(options, &plan, &mut journal, &lease)?;
                let reply = model::ask(&options.ollama_url, &plan.inputs.workflow, &prompt);
                record_model_reply(&found.dir, &command, &reply);
                journal.append(entry::result(&command, &reply))?;
                if let Some(id) = &request_id {
                    journal.append(workflow::model_response(id))?;
                }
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
                let redactor = Redactor::of_process();
                if dispatched {
                    // GREEN and the receipt are journaled before the conclusion, with the digests
                    // of the bytes that the bundle writes. Neither depends on the times, so this
                    // pass writes nothing.
                    let files = bundle(&plan, journal.entries(), &conclusion, 0, 0, &redactor);
                    for entry in workflow::closing(journal.entries(), &conclusion, &files) {
                        journal.append(entry)?;
                    }
                }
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
                    &redactor,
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
    let conclusion = if waiting {
        json!({
            "verdict": "AWAITING_APPROVAL",
            "wall_ms": elapsed_ms(started),
            "epoch": plan.epoch,
            "resumed": plan.epoch > 1,
        })
    } else {
        view::conclusion(journal.entries()).unwrap_or_default()
    };
    Ok(Summary {
        workflow_id,
        ..summary_from(
            &plan.run_id,
            &found.dir,
            &conclusion,
            &options.evidence_root,
            false,
        )
    })
}

/// Stop at the human boundary: say so in the journal once for this process, and write the
/// evidence that a waiting run has, with the RED record and the frozen contract. The model is not
/// asked, and nothing is implemented.
fn wait_for_consent(options: &Options, plan: &Plan, journal: &mut Journal) -> Result<(), RunError> {
    let dispatch = plan
        .inputs
        .task
        .workflow
        .as_ref()
        .ok_or_else(|| RunError::Task("only a workflow waits for consent".to_owned()))?;
    if !workflow::awaited_in(journal.entries(), plan.epoch) {
        let frozen_sha256 = workflow::frozen(journal.entries())
            .and_then(|entry| entry["record_sha256"].as_str())
            .unwrap_or_default()
            .to_owned();
        journal.append(workflow::awaiting_entry(dispatch, &frozen_sha256))?;
    }
    let evidence = runid::create_contained(&options.evidence_root, &plan.run_id, true)?;
    for (path, bytes) in paused(plan, journal.entries(), &Redactor::of_process()) {
        write(&evidence.join(path), &bytes)?;
    }
    Ok(())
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
