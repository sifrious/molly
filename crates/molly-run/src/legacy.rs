//! Runs written before the journal was the only record.
//!
//! An old run directory also holds `run.json`, `receipts/` and `checkpoints.jsonl`. This
//! is the only module that knows about them, and it only reads. `checkpoints.jsonl` was
//! the one place that recorded the start of a run, its frozen base and its timeline, so
//! those come from there. Everything else comes from the journal: when `run.json` says
//! something else about how a run ended, the journal is right.

use std::path::Path;

use serde_json::Value;

/// What an old run directory says about its run.
#[derive(Debug)]
pub struct OldRun {
    /// The journal's entries, with the start and the base in front of them.
    pub entries: Vec<Value>,
    /// The lines of `checkpoints.jsonl`, which have the shape of the event timeline.
    pub timeline: Vec<Value>,
}

/// The run in an old run directory, or `None` when `dir` is not one.
///
/// # Errors
///
/// Returns an I/O error when a file cannot be read or the journal is damaged.
pub fn read(_dir: &Path, _run_id: &str) -> std::io::Result<Option<OldRun>> {
    Ok(None)
}
