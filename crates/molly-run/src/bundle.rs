//! The evidence bundle of a concluded run: every file and what is in it.

use serde_json::Value;

use crate::next::Conclusion;
use crate::plan::Plan;

/// The files of the bundle by their path inside it, `bundle.sha256` last. `wall_ms` is how
/// long this process worked on the run, and `at_ms` is when it concluded.
#[must_use]
pub fn bundle(
    _plan: &Plan,
    _entries: &[Value],
    _conclusion: &Conclusion,
    _wall_ms: u64,
    _at_ms: u64,
) -> Vec<(String, Vec<u8>)> {
    Vec::new()
}
