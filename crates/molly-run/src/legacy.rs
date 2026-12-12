//! Runs written before the journal was the only record.
//!
//! An old run directory also holds `run.json`, `receipts/` and `checkpoints.jsonl`. This
//! is the only module that knows about them, and it only reads. `checkpoints.jsonl` was
//! the one place that recorded the start of a run, its frozen base and its timeline, so
//! those come from there. Everything else comes from the journal: when `run.json` says
//! something else about how a run ended, the journal is right.

use std::path::Path;

use serde_json::Value;

/// The names that mark a directory as an old run directory.
const OLD_MARKERS: &[&str] = &["run.json", "checkpoints.jsonl", "receipts"];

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
/// An old directory without a `journal.jsonl` is an error. Nothing in the
/// directory is changed.
pub fn read(dir: &Path, run_id: &str) -> std::io::Result<Option<OldRun>> {
    let has_marker = OLD_MARKERS
        .iter()
        .any(|name| dir.join(name).exists());
    if !has_marker {
        return Ok(None);
    }

    let journal_path = dir.join("journal.jsonl");
    if !journal_path.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "{} has no journal.jsonl, so it holds no run that Molly can read. Start a new run.",
                dir.display()
            ),
        ));
    }

    let journal = crate::journal::read(dir, run_id)?;
    let first_phase = journal
        .first()
        .and_then(|entry| entry.get("phase").and_then(|value| value.as_str()));
    match first_phase {
        Some("lease_acquired") | Some("lease_recovered") => return Ok(None),
        _ => {}
    }

    let timeline = checkpoints(dir)?;

    let mut entries: Vec<Value> = timeline.iter().filter_map(entry_of).collect();
    entries.extend(journal);

    Ok(Some(OldRun {
        entries,
        timeline,
    }))
}

/// The lines of `checkpoints.jsonl` in `dir`, as parsed JSON values.
///
/// A missing file gives no lines. Any other read error is returned. A line
/// that does not parse is left out: the last one can be a write that a crash
/// cut off, and this log is only a timeline.
fn checkpoints(dir: &Path) -> std::io::Result<Vec<Value>> {
    let path = dir.join("checkpoints.jsonl");
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };

    let mut lines = Vec::new();
    for line in content.lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            lines.push(value);
        }
    }
    Ok(lines)
}

/// The journal entry that records the same fact as one checkpoint.
///
/// `run.started` becomes a `started` entry and `base.frozen` becomes a
/// `base_frozen` entry. Every other event gives `None`. `epoch` and `at_ms`
/// come from the checkpoint, and the other fields come from its `data`.
fn entry_of(checkpoint: &Value) -> Option<Value> {
    let event = checkpoint.get("event")?.as_str()?;
    let data = checkpoint.get("data")?;
    let epoch = checkpoint.get("epoch")?.clone();
    let at_ms = checkpoint.get("at_ms")?.clone();

    match event {
        "run.started" => {
            let task_sha256 = data.get("task_sha256")?.clone();
            let workflow_sha256 = data.get("workflow_sha256")?.clone();
            Some(serde_json::json!({
                "phase": "started",
                "task_sha256": task_sha256,
                "workflow_sha256": workflow_sha256,
                "epoch": epoch,
                "at_ms": at_ms,
            }))
        }
        "base.frozen" => {
            let base = data.get("base")?.clone();
            Some(serde_json::json!({
                "phase": "base_frozen",
                "base": base,
                "epoch": epoch,
                "at_ms": at_ms,
            }))
        }
        _ => None,
    }
}
