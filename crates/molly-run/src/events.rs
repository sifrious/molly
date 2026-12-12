//! The event timeline of a run, worked out from its journal entries.
//!
//! The evidence bundle's `events.jsonl` and the dashboard print it. An event is never
//! stored: most come from one entry each, and the ones about preparing a workspace or
//! reusing an earlier result follow from the first command a process runs.

use serde_json::{Value, json};

use crate::command::Command;
use crate::prompt::extract_code;
use crate::view;
use crate::workflow::Workflow;

/// The events of a run, in order. What cannot be known without `workflow` is null.
#[must_use]
pub fn timeline(
    run_id: &str,
    entries: &[Value],
    workflow: Option<&Workflow>,
    pack: Option<&Value>,
) -> Vec<Value> {
    let mut timeline = Timeline {
        run_id,
        workflow,
        pack,
        lines: Vec::new(),
        begun_epoch: 0,
    };
    for (index, entry) in entries.iter().enumerate() {
        let earlier = &entries[..index];
        let epoch = entry["epoch"].as_i64().unwrap_or(0);
        let phase = entry["phase"].as_str();
        if matches!(phase, Some("warmup") | Some("intent") | Some("interrupted"))
            && epoch > timeline.begun_epoch
        {
            timeline.begin(entry, earlier);
            timeline.begun_epoch = epoch;
        }
        if let Some(command) = Command::parse(entry) {
            timeline.command(entry, &command, earlier);
        } else {
            timeline.fact(entry);
        }
    }
    timeline.lines
}

/// The events so far, and what they need beside the entries.
struct Timeline<'a> {
    run_id: &'a str,
    workflow: Option<&'a Workflow>,
    pack: Option<&'a Value>,
    lines: Vec<Value>,
    begun_epoch: i64,
}

impl Timeline<'_> {
    /// Add an event, numbered after the lines already stored.
    fn add(&mut self, entry: &Value, event: &str, data: Value) {
        let line = json!({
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
                    json!({
                        "run_id": self.run_id,
                        "task_sha256": entry["task_sha256"],
                        "workflow": workflow,
                        "workflow_sha256": entry["workflow_sha256"],
                    }),
                );
            }
            Some("base_frozen") => self.add(entry, "base.frozen", json!({ "base": entry["base"] })),
            Some("torn_tail_discarded") => self.add(
                entry,
                "checkpoint.torn_tail_discarded",
                json!({ "bytes": entry["bytes"] }),
            ),
            Some("warmup") => self.warmup(entry),
            Some("tracker") => self.tracker_posted(entry),
            Some("tracker_failed") => self.tracker_failed(entry),
            _ => {}
        }
    }

    /// The event of an entry that names a command.
    fn command(&mut self, entry: &Value, command: &Command, earlier: &[Value]) {
        match entry["phase"].as_str() {
            Some("intent") => self.intent(entry, command, earlier),
            Some("interrupted") => {
                let key = command.key(self.run_id);
                self.add(
                    entry,
                    "model.request_interrupted",
                    json!({
                        "attempt": command.attempt(),
                        "key": key,
                        "epoch": entry["lost_epoch"],
                    }),
                );
            }
            Some("result") => self.result(entry, command),
            _ => {}
        }
    }

    /// The intent of a command: what the process meant to do.
    fn intent(&mut self, entry: &Value, command: &Command, earlier: &[Value]) {
        match command {
            Command::ModelRequest { .. } => {
                let key = command.key(self.run_id);
                self.add(
                    entry,
                    "model.requested",
                    json!({ "attempt": command.attempt(), "key": key }),
                );
            }
            Command::Verify {
                attempt,
                diff_sha256,
            } => {
                self.add(
                    entry,
                    "patch.applied",
                    json!({ "attempt": attempt, "diff_sha256": diff_sha256 }),
                );
                self.add(entry, "verification.started", json!({ "attempt": attempt }));
            }
            Command::Conclude => self.no_progress(entry, earlier),
        }
    }

    /// The result of a command: what came of it.
    fn result(&mut self, entry: &Value, command: &Command) {
        match command {
            Command::ModelRequest { attempt, .. } => {
                let key = command.key(self.run_id);
                self.add(
                    entry,
                    "model.receipt",
                    json!({ "attempt": attempt, "key": key }),
                );
                self.reply(entry, *attempt, &entry["result"]);
            }
            Command::Verify { attempt, .. } => {
                self.add(
                    entry,
                    "verification.verdict",
                    json!({
                        "attempt": attempt,
                        "outcome": entry["result"]["verdict"]["outcome"],
                        "blockers": entry["result"]["verdict"]["blockers"],
                    }),
                );
            }
            Command::Conclude => self.conclusion(entry),
        }
    }

    /// What became of a model's reply.
    fn reply(&mut self, entry: &Value, attempt: usize, result: &Value) {
        if result.get("error").is_some() {
            self.add(entry, "model.unavailable", json!({ "attempt": attempt }));
            return;
        }
        let response = result["response"].as_str().unwrap_or("");
        if extract_code(response).is_none() {
            self.add(entry, "model.invalid_output", json!({ "attempt": attempt }));
        }
    }

    /// The conclusion of a run.
    fn conclusion(&mut self, entry: &Value) {
        let result = &entry["result"];
        let outcome = result["verdict"].clone();
        let finalized = outcome.as_str() == Some("PASS");
        self.add(
            entry,
            "run.concluded",
            json!({
                "outcome": outcome,
                "attempts": result["attempts"],
                "failed_attempts": result["failed_attempts"],
                "prompt_tokens": result["prompt_tokens"],
                "completion_tokens": result["completion_tokens"],
                "wall_ms": result["wall_ms"],
                "epoch": entry["epoch"],
                "finalized": finalized,
            }),
        );
    }

    /// The event of an entry that names a lease.
    fn lease(&mut self, entry: &Value) {
        let lease = view::lease(self.run_id, entry);
        match entry["phase"].as_str() {
            Some("lease_recovered") => self.add(
                entry,
                "lease.recovered",
                json!({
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
                        json!({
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
        let stage = self
            .workflow
            .and_then(|workflow| workflow.stage("agent.patch"));
        let model = json!(stage.and_then(|stage| stage.model.clone()));
        let keep_alive = json!(stage.and_then(|stage| stage.keep_alive));
        let mut data = json!({
            "model": model,
            "ok": entry.get("error").is_none(),
            "request_ms": entry["request_ms"],
            "keep_alive": keep_alive,
        });
        if let Some(error) = entry.get("error") {
            data["error"] = error.clone();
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
            json!({ "kind": kind, "comment_id": entry["comment_id"] }),
        );
    }

    /// The event of an entry that reports a tracker failure.
    fn tracker_failed(&mut self, entry: &Value) {
        let mut data = serde_json::Map::new();
        for field in ["step", "kind", "error"] {
            if let Some(value) = entry.get(field) {
                data.insert(field.to_owned(), value.clone());
            }
        }
        self.add(entry, "tracker.failed", Value::Object(data));
    }

    /// The first command of a process: prepare the workspace and reuse earlier results.
    fn begin(&mut self, entry: &Value, earlier: &[Value]) {
        let epoch = entry["epoch"].as_i64().unwrap_or(0);
        let base_frozen = earlier
            .iter()
            .any(|e| e["phase"].as_str() == Some("base_frozen") && e["epoch"] == entry["epoch"]);
        if !base_frozen {
            let base = view::base(earlier).map(|(base, _)| base.to_owned());
            self.add(entry, "base.reused", json!({ "base": base }));
        }
        self.add(
            entry,
            "workspace.acquired",
            json!({
                "candidate": format!("candidate-e{epoch}"),
                "isolation": "separate git worktree; no OS sandbox on macOS (MME-7375)",
            }),
        );
        let pack = self.pack.unwrap_or(&Value::Null);
        let items = pack["items"].as_array().map(|array| array.len());
        let dropped = pack["dropped"].as_array().map(|array| array.len());
        self.add(
            entry,
            "context.packed",
            json!({ "items": items, "dropped": dropped }),
        );
        if epoch == 1 {
            self.add(
                entry,
                "deterministic.skipped",
                json!({ "reason": "no deterministic fixer applies to this task" }),
            );
        }
        for result_entry in earlier
            .iter()
            .filter(|e| e["phase"].as_str() == Some("result"))
        {
            self.reused(entry, result_entry);
        }
    }

    /// One earlier result the new process did not have to ask for again.
    fn reused(&mut self, entry: &Value, earlier: &Value) {
        let Some(command) = Command::parse(earlier) else {
            return;
        };
        match command {
            Command::ModelRequest { attempt, .. } => {
                self.add(
                    entry,
                    "model.receipt_reused",
                    json!({ "attempt": attempt, "key": command.key(self.run_id) }),
                );
                self.reply(entry, attempt, &earlier["result"]);
            }
            Command::Verify {
                attempt,
                diff_sha256,
            } => {
                self.add(
                    entry,
                    "patch.applied",
                    json!({ "attempt": attempt, "diff_sha256": diff_sha256 }),
                );
                self.add(entry, "verification.reused", json!({ "attempt": attempt }));
            }
            Command::Conclude => {}
        }
    }

    /// A repair that returned the unchanged candidate and was not verified again.
    fn no_progress(&mut self, entry: &Value, earlier: &[Value]) {
        let Some((attempt, stage, model_entry)) = earlier.iter().rev().find_map(|e| {
            if e["phase"].as_str() != Some("result") {
                return None;
            }
            match Command::parse(e) {
                Some(Command::ModelRequest { attempt, stage, .. }) => Some((attempt, stage, e)),
                _ => None,
            }
        }) else {
            return;
        };
        if stage != "repair" {
            return;
        }
        let result = &model_entry["result"];
        if result.get("error").is_some()
            || extract_code(result["response"].as_str().unwrap_or("")).is_none()
        {
            return;
        }
        if earlier.iter().any(|e| {
            matches!(
                Command::parse(e),
                Some(Command::Verify { attempt: a, .. }) if a == attempt
            )
        }) {
            return;
        }
        let diff_sha256 = earlier.iter().rev().find_map(|e| match Command::parse(e) {
            Some(Command::Verify { diff_sha256, .. }) => Some(diff_sha256),
            _ => None,
        });
        self.add(
            entry,
            "repair.no_progress",
            json!({
                "attempt": attempt,
                "reason": "unchanged_candidate",
                "diff_sha256": diff_sha256,
            }),
        );
    }
}
