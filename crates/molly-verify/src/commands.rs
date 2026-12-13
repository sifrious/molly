//! The commands of a task: what they need, how each one ran, and what that says about the
//! candidate.

use std::path::Path;

use crate::{Outcome, Request, Run, Verdict};

/// Run every command of the task in the workspace, also after one that failed, and decide.
/// This is the first moment at which code of the candidate runs.
pub(crate) fn verify_commands(_request: &Request<'_>, _workspace: &Path, run: Run) -> Verdict {
    run.finish(Outcome::NotRun, "commands", vec!["not written".to_owned()])
}

#[cfg(test)]
mod tests;
