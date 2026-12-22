//! The loop of a run: ask [`next`] what to do, do it, and write it to the journal.

use std::path::Path;
use std::time::Instant;

use molly_redaction::Redactor;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::accounting::{attempts, summary};
use crate::budget::{Budget, Limits, TaskKey};
use crate::bundle::bundle;
use crate::command::Command;
use crate::durable::{Lease, elapsed_ms, now_ms};
use crate::found::find;
use crate::journal::Journal;
use crate::knowledge::ThreeGraphConfig;
use crate::next::{Action, next_with};
use crate::plan::Plan;
use crate::replay::{replay, summary_from};
use crate::reply::{FileEdit, edits_within, wants_files};
use crate::workflow::{Profile, Workflow};
use crate::workspace::{Applied, Workspace};
use crate::{
    Options, RunError, Summary, Task, check_local_model_url, entry, io, model, runid, setup,
    tracker, view,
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
    // One live run per task (R6 decision 24): the ledger is read once, so a second run of the
    // same task started now would not see this one's attempts. It waits for this lease like
    // a second process on one run does (exit 4).
    let key = TaskKey::of_task(&plan.inputs.task, None);
    let task_lease = match task_lease(options, &key, &plan.run_id) {
        Ok(task_lease) => task_lease,
        Err(error) => {
            let _ = lease.release();
            return Err(error);
        }
    };
    let limits = plan.inputs.workflow.budget_limits();
    let budget = Budget::of_task(&options.state_root, &key, &plan.run_id).with_limits(Limits {
        attempts_per_task: limits.attempts_per_task,
        attempts_per_fingerprint: limits.attempts_per_fingerprint,
    });
    let mut applied: Option<Candidate> = None;
    while view::conclusion(journal.entries()).is_none() {
        lease.check()?;
        task_lease.check()?;
        let candidate = applied.take();
        match next_with(
            &plan,
            journal.entries(),
            candidate.as_ref().map(|candidate| candidate.diff.as_str()),
            &budget,
        ) {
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
                post(options, &plan, &mut journal, &lease)?;
                let reply = model::ask(&options.ollama_url, &plan.inputs.workflow, &prompt);
                journal.append(entry::result(&command, &reply))?;
            }
            Action::Apply { code } => {
                let profile = writing_profile(&plan.inputs.workflow, journal.entries());
                applied = Some(apply(
                    &workspace,
                    &plan.inputs.task,
                    &profile,
                    plan.inputs.workflow.max_file_bytes(),
                    &code,
                )?);
            }
            Action::Verify { command, diff } => {
                journal.append(entry::intent(&command))?;
                // A candidate that was refused is never written, so there is nothing to verify:
                // its verdict is a FAIL with the reasons, and the next attempt hears them.
                let (verdict, files) = match candidate {
                    Some(Candidate {
                        refused: Some(blockers),
                        files,
                        ..
                    }) if diff.is_empty() => (refused_verdict(&blockers), files),
                    candidate => (
                        workspace.verify(options, &command, &diff)?,
                        candidate
                            .map(|candidate| candidate.files)
                            .unwrap_or_default(),
                    ),
                };
                let mut result = json!({"diff": diff, "verdict": verdict});
                // A run of one file keeps the journal it always had: the diff names the file.
                if wants_files(&plan.inputs.task) && !files.is_empty() {
                    result["files"] = Value::Array(files);
                }
                journal.append(entry::result(&command, &result))?;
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
    task_lease.release()?;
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

/// What the apply step made of a reply, for the verify step that follows it.
#[derive(Debug, Default)]
struct Candidate {
    /// The diff against the base; empty when the candidate was refused.
    diff: String,
    /// Why nothing was written, when nothing was.
    refused: Option<Vec<String>>,
    /// Each file that the reply named, for the journal.
    files: Vec<Value>,
}

/// The lease that keeps a second run of the same task from starting while this one is live.
/// It lives under the state root in a folder named after the task key's digest, which
/// `budget::Prior::from_state` skips: it has no journal.
fn task_lease(options: &crate::Options, key: &TaskKey, run_id: &str) -> Result<Lease, RunError> {
    let digest = sha256_hex(
        format!(
            "{}\0{}\0{}",
            key.id,
            key.repo,
            key.revision.as_deref().unwrap_or_default()
        )
        .as_bytes(),
    );
    let dir = options.state_root.join(".task-leases").join(digest);
    std::fs::create_dir_all(&dir).map_err(io("mkdir task lease"))?;
    let (lease, _) = Lease::acquire_for_task(&dir, run_id, options.lease_ttl_ms)?;
    Ok(lease)
}

/// The profile of the stage whose reply is being applied: the last model request says which
/// (`implement` is the patch stage, `repair` the repair stage).
fn writing_profile(workflow: &Workflow, entries: &[Value]) -> Profile {
    let stage = entries
        .iter()
        .rev()
        .filter(|entry| entry["phase"] == "intent")
        .find_map(|entry| match Command::parse(entry) {
            Some(Command::ModelRequest { stage, .. }) => Some(stage),
            _ => None,
        });
    match stage.as_deref() {
        Some("repair") => workflow.repair_profile(),
        _ => workflow.patch_profile(),
    }
}

/// Read the files out of `code`, and write them to the candidate when every one may be written:
/// each file is at most `max_file_bytes`, and the stage profile may write it (R7
/// `Profile::may_write`, the intersection of its `write_paths` and the authorized files). The
/// workspace then refuses protected paths, links and paths outside the task (R3).
fn apply(
    workspace: &Workspace,
    task: &Task,
    profile: &Profile,
    max_file_bytes: usize,
    code: &str,
) -> Result<Candidate, RunError> {
    let named = match edits_within(task, code, max_file_bytes) {
        Ok(named) => named,
        Err(blockers) => {
            return Ok(Candidate {
                refused: Some(blockers),
                ..Candidate::default()
            });
        }
    };
    let files: Vec<Value> = named.iter().map(file_record).collect();
    // R3's scope refusals first, so a reply hears the most exact reason (protected_path,
    // path_escape); the stage profile is checked on what is left.
    let scope = crate::workspace::scope::refusals(task, &named);
    if !scope.is_empty() {
        return Ok(Candidate {
            diff: String::new(),
            refused: Some(scope),
            files,
        });
    }
    let not_writable: Vec<String> = named
        .iter()
        .filter(|edit| !profile.may_write(&edit.path, &task.authorized_files))
        .map(|edit| {
            format!(
                "not_writable: {}",
                crate::workspace::scope::shown(&edit.path)
            )
        })
        .collect();
    if !not_writable.is_empty() {
        return Ok(Candidate {
            diff: String::new(),
            refused: Some(not_writable),
            files,
        });
    }
    Ok(match workspace.apply(task, &named)? {
        Applied::Diff(diff) => Candidate {
            diff,
            refused: None,
            files,
        },
        Applied::Refused(blockers) => Candidate {
            diff: String::new(),
            refused: Some(blockers),
            files,
        },
    })
}

/// What the journal says about one file of a reply: its path, and the digest and size of what
/// the reply has for it. The contents are in the reply already, and the change in the diff.
fn file_record(edit: &FileEdit) -> Value {
    json!({
        "path": edit.path,
        "sha256": sha256_hex(edit.content.as_bytes()),
        "bytes": edit.content.len(),
    })
}

/// The verdict of a candidate that the run refused to write. It is a FAIL, never a PASS: only the
/// verifier passes a candidate.
fn refused_verdict(blockers: &[String]) -> Value {
    let mut all = vec![Value::from("candidate_refused")];
    all.extend(blockers.iter().cloned().map(Value::from));
    json!({"outcome": "FAIL", "blockers": all, "refused_by": "molly-run"})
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
