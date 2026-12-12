//! What a run does next, decided from its journal.
//!
//! [`next`] gets everything it rests on as an argument. It opens no file, reads no clock
//! and knows nothing about the lease, so a process that takes over a run decides exactly
//! what the process before it would have decided.

use serde_json::Value;

use crate::command::Command;
use crate::plan::Plan;

/// The one thing to do now.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Load the model before the first request.
    Warm,
    /// Record that an earlier process sent this request and was killed before the reply.
    Settle { command: Command, lost_epoch: u64 },
    /// Send the prompt to the model.
    Ask { command: Command, prompt: String },
    /// Write the model's code and work out the diff.
    Apply { code: String },
    /// Have the diff verified.
    Verify { command: Command, diff: String },
    /// End the run.
    Conclude(Conclusion),
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Conclusion {
    pub verdict: Value,
    /// How many patches and repairs were asked for.
    pub attempts: usize,
    /// The diff that was verified last, empty when none was.
    pub diff: String,
}

/// The next action of the run. `diff` is the diff of the code that was just applied, the
/// one thing the journal does not hold yet.
#[must_use]
pub fn next(_plan: &Plan, _entries: &[Value], _diff: Option<&str>) -> Action {
    Action::Warm
}
