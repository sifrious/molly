//! What a process works from: the inputs as the caller gave them, the base that the first
//! process froze, and the files that the model gets to see.

use serde_json::Value;

use crate::durable::{Lease, Previous};
use crate::found::Found;
use crate::journal::Journal;
use crate::plan::{Inputs, Plan};
use crate::workspace::Workspace;
use crate::{Options, RunError};

/// The options with absolute roots. Git runs in other directories, and a relative root
/// would mean another place there.
///
/// # Errors
///
/// Returns [`RunError::Io`] when the current directory is gone.
pub(crate) fn absolute(_options: &Options) -> Result<Options, RunError> {
    Err(RunError::Task("not written yet".to_owned()))
}

/// Read and check the task and the workflow.
///
/// # Errors
///
/// Returns [`RunError`] when a file cannot be read or breaks a rule of its format.
pub(crate) fn read_inputs(_options: &Options) -> Result<Inputs, RunError> {
    Err(RunError::Task("not written yet".to_owned()))
}

/// The journal entry of a process that took the lease, with the one it took it from.
pub(crate) fn leased(_lease: &Lease, _previous: &Previous) -> Value {
    Value::Null
}

/// Freeze what no process has frozen yet, check out the base, and choose what the model
/// gets to see.
///
/// # Errors
///
/// Returns [`RunError::Lease`] when the lease is lost, and [`RunError::Io`] when a file
/// cannot be written or Git fails.
pub(crate) fn prepare(
    _options: &Options,
    _found: &Found,
    _inputs: Inputs,
    _epoch: u64,
    _journal: &mut Journal,
) -> Result<(Plan, Workspace), RunError> {
    Err(RunError::Task("not written yet".to_owned()))
}
