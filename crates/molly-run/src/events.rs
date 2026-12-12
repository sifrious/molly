//! The event timeline of a run, worked out from its journal entries.
//!
//! The evidence bundle's `events.jsonl` and the dashboard print it. An event is never
//! stored: most come from one entry each, and the ones about preparing a workspace or
//! reusing an earlier result follow from the first command a process runs.

use serde_json::Value;

use crate::workflow::Workflow;

/// The events of a run, in order. What cannot be known without `workflow` is null.
#[must_use]
pub fn timeline(run_id: &str, entries: &[Value], workflow: Option<&Workflow>) -> Vec<Value> {
    let mut timeline = Timeline {
        run_id,
        workflow,
        lines: Vec::new(),
    };
    for entry in entries {
        timeline.fact(entry);
    }
    timeline.lines
}

/// The events so far, and what they need beside the entries.
struct Timeline<'a> {
    run_id: &'a str,
    workflow: Option<&'a Workflow>,
    lines: Vec<Value>,
}

impl Timeline<'_> {
    /// The event of an entry that names no command.
    fn fact(&mut self, _entry: &Value) {}
}
