//! The event timeline of a run, worked out from its journal entries.
//!
//! The evidence bundle's `events.jsonl` and the dashboard print it. An event is never
//! stored: most come from one entry each, and the ones about preparing a workspace or
//! reusing an earlier result follow from the first command a process runs.

use serde_json::Value;

use crate::command::Command;
use crate::view;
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
    /// Add an event, numbered after the lines already stored.
    fn add(&mut self, entry: &Value, event: &str, data: Value) {
        let line = serde_json::json!({
            "seq": self.lines.len(),
            "epoch": entry["epoch"],
            "at_ms": entry["at_ms"],
            "event": event,
            "data": data,
        });
        self.lines.push(line);
    }

    /// The event of an entry that names no command.
    fn fact(&mut self, entry: &Value) {
        match entry["phase"].as_str() {
            Some("lease_acquired") | Some("lease_recovered") => self.lease(entry),
            Some("started") => {
                let workflow = self.workflow.map(|workflow| workflow.name.clone());
                self.add(
                    entry,
                    "run.started",
                    serde_json::json!({
                        "run_id": self.run_id,
                        "task_sha256": entry["task_sha256"],
                        "workflow": workflow,
                        "workflow_sha256": entry["workflow_sha256"],
                    }),
                );
            }
            Some("base_frozen") => self.add(
                entry,
                "base.frozen",
                serde_json::json!({ "base": entry["base"] }),
            ),
            Some("torn_tail_discarded") => self.add(
                entry,
                "checkpoint.torn_tail_discarded",
                serde_json::json!({ "bytes": entry["bytes"] }),
            ),
            Some("warmup") => self.warmup(entry),
            Some("tracker") => self.tracker_posted(entry),
            Some("tracker_failed") => self.tracker_failed(entry),
            _ => {}
        }
    }

    /// The event of an entry that names a lease.
    fn lease(&mut self, entry: &Value) {
        let lease = view::lease(self.run_id, entry);
        match entry["phase"].as_str() {
            Some("lease_recovered") => self.add(
                entry,
                "lease.recovered",
                serde_json::json!({
                    "lease": lease,
                    "previous_epoch": entry["epoch"].as_i64().map(|epoch| epoch - 1),
                    "previous_holder": entry["previous_holder"],
                    "expired_at_ms": entry["expired_at_ms"],
                    "attempt": view::attempt_id(self.run_id),
                }),
            ),
            Some("lease_acquired") => {
                if entry["epoch"].as_i64() == Some(1) {
                    self.add(entry, "lease.acquired", lease);
                } else {
                    self.add(
                        entry,
                        "lease.acquired",
                        serde_json::json!({
                            "lease": lease,
                            "previous_epoch": entry["epoch"].as_i64().map(|epoch| epoch - 1),
                        }),
                    );
                }
            }
            _ => {}
        }
    }

    /// The event of an entry that reports a model warmup.
    fn warmup(&mut self, entry: &Value) {
        let stage = self.workflow.and_then(|workflow| workflow.stage("agent.patch"));
        let model = serde_json::json!(stage.and_then(|stage| stage.model.clone()));
        let keep_alive = serde_json::json!(stage.and_then(|stage| stage.keep_alive));
        let mut data = serde_json::json!({
            "model": model,
            "ok": entry.get("error").is_none(),
            "request_ms": entry["request_ms"],
            "keep_alive": keep_alive,
        });
        if let Some(error) = entry.get("error") {
            if let Some(object) = data.as_object_mut() {
                object.insert("error".to_string(), error.clone());
            }
        }
        self.add(entry, "model.warmup", data);
    }

    /// The event of an entry that posts a tracker comment.
    fn tracker_posted(&mut self, entry: &Value) {
        let kind = if entry["subject"] == "started" {
            "started"
        } else if entry["subject"] == Command::Conclude.key(self.run_id) {
            "concluded"
        } else {
            "verdict"
        };
        self.add(
            entry,
            "tracker.posted",
            serde_json::json!({ "kind": kind, "comment_id": entry["comment_id"] }),
        );
    }

    /// The event of an entry that reports a tracker failure.
    fn tracker_failed(&mut self, entry: &Value) {
        let mut data = serde_json::Map::new();
        if let Some(value) = entry.get("step") {
            data.insert("step".to_string(), value.clone());
        }
        if let Some(value) = entry.get("kind") {
            data.insert("kind".to_string(), value.clone());
        }
        if let Some(value) = entry.get("error") {
            data.insert("error".to_string(), value.clone());
        }
        self.add(entry, "tracker.failed", Value::Object(data));
    }
}
