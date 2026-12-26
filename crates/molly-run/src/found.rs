//! The run that the options name, and the refusals that come before anything is made.

use std::path::PathBuf;
use std::time::SystemTime;

use molly_verify::sha256_hex;
use serde_json::Value;

use crate::dispatch::Dispatch;
use crate::plan::Inputs;
use crate::{Options, RunError, io, journal, legacy, runid, view};

/// The run that the options name, and what its journal says so far.
#[derive(Debug)]
pub(crate) struct Found {
    pub run_id: String,
    pub dir: PathBuf,
    /// Empty for a new run.
    pub entries: Vec<Value>,
    /// An earlier version of Molly, which kept other files, made this run.
    pub from_earlier_version: bool,
}

/// Find the run to resume, or make the directory of a new one. `dispatch` is the `workflow`
/// section of the task, if it has one.
///
/// # Errors
///
/// Returns [`RunError::Task`] for a run id that is refused, and for a directory that is
/// taken or holds something else. Returns [`RunError::Io`] for a journal that cannot
/// be read.
pub(crate) fn find(
    options: &Options,
    task_id: &str,
    dispatch: Option<&Dispatch>,
) -> Result<Found, RunError> {
    // A single dispatch is one run whatever starts it: without --run-id, its id comes from the
    // canonical workflow id and the contract digest, and an existing run of it is resumed.
    let resume_intended = options.run_id.is_some() || dispatch.is_some();
    let run_id = match named_run_id(options, dispatch)? {
        Some(id) => id,
        // The task id is untrusted input and never becomes a path as written.
        None => runid::derive(task_id, &format!("{:?}", SystemTime::now()))?,
    };
    // Refuse before anything is made and before the first model request.
    runid::check_contained(&options.state_root, &run_id, resume_intended)?;
    let (entries, from_earlier_version) = recorded_entries(options, &run_id)?;
    // Evidence may exist already only for a run that has state to resume.
    runid::check_contained(&options.evidence_root, &run_id, !entries.is_empty())?;
    let dir = runid::create_contained(&options.state_root, &run_id, resume_intended)?;
    if resume_intended && !from_earlier_version && !runid::is_a_run_directory(&dir) {
        return Err(RunError::Task(
            "That run directory exists but holds no run; refusing to use it.".to_owned(),
        ));
    }
    Ok(Found {
        run_id,
        dir,
        entries,
        from_earlier_version,
    })
}

/// The run id that the options name ahead of time: the run id, or the id of a single dispatch.
/// None when the run gets a fresh derived id.
///
/// # Errors
///
/// Returns an error for a run id that is refused.
fn named_run_id(
    options: &Options,
    dispatch: Option<&Dispatch>,
) -> Result<Option<String>, RunError> {
    match (&options.run_id, dispatch) {
        (Some(id), _) => runid::valid(id).map(Some),
        (None, Some(dispatch)) => Ok(Some(runid::of_workflow(
            &dispatch.id,
            &dispatch.contract_sha256,
        ))),
        (None, None) => Ok(None),
    }
}

/// The journal entries of the run under the state root, and whether an earlier version of Molly
/// made it. Reads only: nothing is created.
fn recorded_entries(options: &Options, run_id: &str) -> Result<(Vec<Value>, bool), RunError> {
    let recorded = options.state_root.join(run_id);
    match legacy::read(&recorded, run_id).map_err(io("state"))? {
        Some(old_run) => Ok((old_run.entries, true)),
        None => Ok((
            journal::read(&recorded, run_id).map_err(io("journal"))?,
            false,
        )),
    }
}

/// Whether the run that the options name already has recorded journal entries. Reads only, so a
/// refusal decided from it comes before anything is written.
///
/// A run without a run id and without a workflow section gets a fresh derived id, so it has none.
/// A run id that is refused counts as recorded, so find reports that refusal.
///
/// # Errors
///
/// Returns an error for a journal that cannot be read.
pub(crate) fn has_recorded_entries(
    options: &Options,
    dispatch: Option<&Dispatch>,
) -> Result<bool, RunError> {
    match named_run_id(options, dispatch) {
        Err(_) => Ok(true),
        Ok(None) => Ok(false),
        Ok(Some(run_id)) => {
            let (entries, from_earlier_version) = recorded_entries(options, &run_id)?;
            Ok(!entries.is_empty() || from_earlier_version)
        }
    }
}

impl Found {
    /// Refuse a run that this process must not continue.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Task`] when an earlier version of Molly started the run, or when
    /// the task or the workflow is not the one that it was started with.
    pub fn check_resumable(&self, inputs: &Inputs) -> Result<(), RunError> {
        if self.from_earlier_version {
            return Err(RunError::Task(format!(
                "{}: an earlier version of Molly started this run and it did not finish. It cannot be resumed; start a new run.",
                self.dir.display()
            )));
        }
        if let Some(started) = view::started(&self.entries) {
            if let Some(dispatch) = &inputs.task.workflow {
                if started["workflow_id"] != *dispatch.id
                    || started["contract_sha256"] != *dispatch.contract_sha256
                {
                    return Err(RunError::Task(format!(
                        "stale_attempt: this run is not workflow {} with contract {}",
                        dispatch.id, dispatch.contract_sha256
                    )));
                }
            }
            if started["task_sha256"] != sha256_hex(&inputs.task_file).as_str()
                || started["workflow_sha256"] != sha256_hex(&inputs.workflow_file).as_str()
            {
                return Err(RunError::Task(
                    "stale_attempt: the task or workflow changed since this run started".to_owned(),
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
