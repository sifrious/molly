//! The run that the options name, and the refusals that come before anything is made.

use std::path::PathBuf;

use serde_json::Value;

use crate::plan::Inputs;
use crate::{Options, RunError};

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

/// Find the run to resume, or make the directory of a new one.
///
/// # Errors
///
/// Returns [`RunError::Task`] for a run id that is refused, and for a directory that is
/// taken or holds something else. Returns [`RunError::Io`] for a journal that cannot be read.
pub(crate) fn find(_options: &Options, _task_id: &str) -> Result<Found, RunError> {
    Err(RunError::Task("not written yet".to_owned()))
}

impl Found {
    /// Refuse a run that this process must not continue.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::Task`] when an earlier version of Molly started the run, or when
    /// the task or the workflow is not the one that it was started with.
    pub fn check_resumable(&self, _inputs: &Inputs) -> Result<(), RunError> {
        Err(RunError::Task("not written yet".to_owned()))
    }
}
