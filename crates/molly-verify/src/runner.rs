//! The commands that the verifier knows.

use crate::{Kind, VerificationCommand};

/// What is wrong with the verification list of a task: one text for each gate that is
/// refused.
#[must_use]
pub fn verification_problems(verification: &[VerificationCommand]) -> Vec<String> {
    verification
        .iter()
        .filter(|command| command.kind == Kind::Gate)
        .map(|command| command.cmd.join(" "))
        .filter(|name| name != "cargo fmt --all --check")
        .map(|name| format!("gate_refused: {name}"))
        .collect()
}
