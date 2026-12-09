//! What the repair stage is told after a failed verification.
//!
//! The verifier keeps bounded tails of each command's stdout and stderr. cargo prints compiler
//! errors on stderr, so a repair that saw only stdout was repairing blind. The model also never
//! saw its own failed candidate, and with deterministic decoding an unchanged prompt returns the
//! same reply, so an unchanged repair prompt is a "no progress" stop rather than another request.

use serde_json::Value;

/// At most this many characters from the end of each command's stdout and stderr tails.
pub const TAIL_CHARS: usize = 3000;

/// At most this many characters from the start of the previous candidate diff.
pub const DIFF_CHARS: usize = 6000;

/// The `<verification>` body for a repair prompt: blockers, the last command's output tails and
/// the previous candidate diff.
pub fn repair_feedback(_verdict: &Value, _previous_diff: &str) -> String {
    todo!("MME-9502 loop task repair-feedback")
}

/// True when a repair prompt is byte-identical to the previous one (same prompt hash).
pub fn no_progress(_previous_prompt_sha: Option<&str>, _prompt_sha: &str) -> bool {
    todo!("MME-9502 loop task repair-feedback")
}
