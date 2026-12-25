//! The event timeline of a run, worked out from its journal entries.
//!
//! The evidence bundle's `events.jsonl` and the dashboard print it. An event is never
//! stored: most come from one entry each, and the ones about preparing a workspace or
//! reusing an earlier result follow from the first command a process runs.

use serde_json::{Value, json};

use crate::atomic::{Effect, lock_problems, workflow};
use crate::command::Command;
use crate::reply::Reply;
use crate::view;
use crate::workflow::Workflow;

/// What the event of a single dispatch's stage says: the fields of its entry, without the record,
/// the request inputs and the fields that chain the journal.
fn stage_data(entry: &Value) -> Value {
    const LEFT_OUT: [&str; 7] = [
        "phase",
        "record",
        "inputs",
        "seq",
        "epoch",
        "at_ms",
        "prev_sha256",
    ];
    let fields: serde_json::Map<String, Value> = entry
        .as_object()
        .map(|fields| {
            fields
                .iter()
                .filter(|(key, _)| !LEFT_OUT.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();
    Value::Object(fields)
}

/// The events of a run, in order. What cannot be known without `workflow` or
/// `pack` is null.
#[must_use]
pub fn timeline(
    run_id: &str,
    entries: &[Value],
    workflow: Option<&Workflow>,
    pack: Option<&Value>,
) -> Vec<Value> {
    let mut begun_epoch = 0;
    let mut timeline = Timeline {
        run_id,
        entries,
        workflow,
        pack,
        lines: Vec::new(),
    };
    for (index, entry) in entries.iter().enumerate() {
        let earlier = &entries[..index];
        let epoch = entry["epoch"].as_i64().unwrap_or(0);
        let phase = entry["phase"].as_str();
        if matches!(phase, Some("warmup") | Some("intent") | Some("interrupted"))
            && epoch > begun_epoch
        {
            timeline.begin(entry, earlier);
            begun_epoch = epoch;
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
    entries: &'a [Value],
    workflow: Option<&'a Workflow>,
    pack: Option<&'a Value>,
    lines: Vec<Value>,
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
        if let Some(effect) = Effect::parse(entry) {
            self.effect(entry, &effect);
            return;
        }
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
            Some("loop_bound") => self.add(
                entry,
                "loop.bound",
                json!({
                    "change": entry["change"],
                    "statement_sha256": entry["statement_sha256"],
                    "inventory_sha256": entry["inventory_sha256"],
                }),
            ),
            Some("evidence_pack_frozen") => self.add(
                entry,
                "evidence_pack.frozen",
                json!({
                    "schema": entry["schema"],
                    "pack_sha256": entry["pack_sha256"],
                    "canonical_bytes_sha256": entry["canonical_bytes_sha256"],
                    "policy_sha256": entry["policy_sha256"],
                    "base": entry["base"],
                    "items": entry["items"],
                    "omissions": entry["omissions"],
                    "blockers": entry["blockers"],
                }),
            ),
            Some("torn_tail_discarded") => self.add(
                entry,
                "checkpoint.torn_tail_discarded",
                json!({ "bytes": entry["bytes"] }),
            ),
            Some("warmup") => self.warmup(entry),
            Some("tracker") => self.tracker_posted(entry),
            Some("tracker_status") => self.tracker_status(entry),
            Some("tracker_failed") => self.tracker_failed(entry),
            Some("context_selected") => self.add(
                entry,
                "context.selected",
                json!({
                    "base": entry["base"],
                    "items": entry["items"].as_array().map(Vec::len),
                    "dropped": entry["dropped"].as_array().map(Vec::len),
                    "context_sha256": entry["context_sha256"],
                }),
            ),
            Some("test_locked") => self.add(
                entry,
                "test_lock.recorded",
                json!({
                    "base": entry["base"],
                    "lock_sha256": entry["lock_sha256"],
                    "approved_by": entry["approved_by"],
                    "files": entry["protected_sha256"].as_object().map(serde_json::Map::len),
                    "problems": lock_problems(entry),
                }),
            ),
            Some("reconciled") => self.add(
                entry,
                "verification.reconciled",
                json!({
                    "attempt": entry["attempt"],
                    "diff_sha256": entry["diff_sha256"],
                    "lost_epoch": entry["lost_epoch"],
                }),
            ),
            Some(phase) if workflow::ALL_PHASES.contains(&phase) => {
                self.add(entry, &format!("workflow.{phase}"), stage_data(entry));
            }
            _ => {}
        }
    }

    /// The event of an atomic-task effect: the RED verification or an apply.
    fn effect(&mut self, entry: &Value, effect: &Effect) {
        let id = effect.id(self.run_id);
        let (event, data) = match (effect, entry["phase"].as_str()) {
            (Effect::Red { base }, Some("intent")) => {
                ("red.started", json!({ "base": base, "id": id }))
            }
            (Effect::Red { .. }, Some("result")) => {
                let red = &entry["result"]["verdict"]["red"];
                (
                    "red.verdict",
                    json!({
                        "meaningful": red["meaningful"],
                        "reason": red["reason"],
                        "failing_tests": red["failing_tests"],
                        "blockers": entry["result"]["verdict"]["blockers"],
                    }),
                )
            }
            (Effect::Apply { attempt, .. }, Some("intent")) => (
                "apply.started",
                json!({ "attempt": attempt, "effect_id": id }),
            ),
            (Effect::Apply { attempt, .. }, Some("result")) => (
                "apply.recorded",
                json!({
                    "attempt": attempt,
                    "effect_id": id,
                    "diff_sha256": entry["result"]["diff_sha256"],
                    "refused": entry["result"]["refused"],
                }),
            ),
            (_, Some("interrupted")) => (
                if effect.kind() == "red" {
                    "red.interrupted"
                } else {
                    "apply.interrupted"
                },
                json!({ "effect_id": id, "lost_epoch": entry["lost_epoch"] }),
            ),
            _ => return,
        };
        self.add(entry, event, data);
    }

    /// The event of an entry that names a command.
    fn command(&mut self, entry: &Value, command: &Command, earlier: &[Value]) {
        match entry["phase"].as_str() {
            Some("intent") => self.intent(entry, command, earlier),
            Some("interrupted") => {
                self.add(
                    entry,
                    "model.request_interrupted",
                    json!({
                        "attempt": command.attempt(),
                        "key": command.key(self.run_id),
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
                self.add(
                    entry,
                    "model.requested",
                    json!({ "attempt": command.attempt(), "key": command.key(self.run_id) }),
                );
            }
            Command::Verify {
                attempt,
                diff_sha256,
            } => {
                self.patch_applied(entry, *attempt, diff_sha256);
                self.add(entry, "verification.started", json!({ "attempt": attempt }));
            }
            Command::Conclude => self.no_progress(entry, earlier),
            Command::TarpitBaseline | Command::Route { .. } | Command::TarpitDelta { .. } => {}
        }
    }

    /// The result of a command: what came of it.
    fn result(&mut self, entry: &Value, command: &Command) {
        match command {
            Command::ModelRequest { attempt, .. } => {
                self.add(
                    entry,
                    "model.receipt",
                    json!({ "attempt": attempt, "key": command.key(self.run_id) }),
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
            Command::TarpitBaseline => self.add(
                entry,
                "tarpit.baseline",
                json!({ "status": entry["result"]["status"] }),
            ),
            Command::Route { attempt } => self.add(
                entry,
                "route.decided",
                json!({
                    "attempt": attempt,
                    "status": entry["result"]["decision"]["status"],
                    "tier": entry["result"]["decision"]["tier"],
                }),
            ),
            Command::TarpitDelta { attempt, .. } => self.add(
                entry,
                "tarpit.delta",
                json!({ "attempt": attempt, "outcome": entry["result"]["outcome"] }),
            ),
        }
    }

    fn reply(&mut self, entry: &Value, attempt: usize, result: &Value) {
        if let Some(event) = unusable(result) {
            self.add(entry, event, json!({ "attempt": attempt }));
        }
    }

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

    fn lease(&mut self, entry: &Value) {
        let lease = view::lease(self.run_id, entry);
        let previous_epoch = entry["epoch"].as_i64().map(|epoch| epoch - 1);
        if entry["phase"] == "lease_recovered" {
            self.add(
                entry,
                "lease.recovered",
                json!({
                    "lease": lease,
                    "previous_epoch": previous_epoch,
                    "previous_holder": entry["previous_holder"],
                    "expired_at_ms": entry["expired_at_ms"],
                    "attempt": view::attempt_id(self.run_id),
                }),
            );
        } else if entry["epoch"] == 1 {
            self.add(entry, "lease.acquired", lease);
        } else {
            let data = json!({ "lease": lease, "previous_epoch": previous_epoch });
            self.add(entry, "lease.acquired", data);
        }
    }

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

    fn tracker_status(&mut self, entry: &Value) {
        let mut data = serde_json::Map::new();
        for field in ["target", "outcome", "reason", "updated"] {
            if let Some(value) = entry.get(field) {
                data.insert(field.to_owned(), value.clone());
            }
        }
        self.add(entry, "tracker.status", Value::Object(data));
    }

    fn tracker_failed(&mut self, entry: &Value) {
        let mut data = serde_json::Map::new();
        for field in ["step", "kind", "target", "error"] {
            if let Some(value) = entry.get(field) {
                data.insert(field.to_owned(), value.clone());
            }
        }
        self.add(entry, "tracker.failed", Value::Object(data));
    }

    /// The first command of a process: prepare the workspace and reuse earlier results.
    fn begin(&mut self, entry: &Value, earlier: &[Value]) {
        let base_frozen = earlier
            .iter()
            .any(|e| e["phase"].as_str() == Some("base_frozen") && e["epoch"] == entry["epoch"]);
        if !base_frozen {
            let base = view::base(earlier).map(|(base, _)| base.to_owned());
            self.add(entry, "base.reused", json!({ "base": base }));
        }
        self.prepared(entry);
        let epoch = entry["epoch"].as_i64().unwrap_or(0) as u64;
        self.atomic_reused(entry, earlier, epoch);
        for result_entry in view::reused(self.entries, epoch) {
            self.reused(entry, result_entry);
        }
    }

    /// The RED and the test lock that an earlier process of an atomic task recorded on this
    /// base, which this process goes on from.
    fn atomic_reused(&mut self, entry: &Value, earlier: &[Value], epoch: u64) {
        let since = view::since_base(earlier);
        let older = |found: &&Value| found["epoch"].as_u64().is_some_and(|own| own < epoch);
        let red = since.iter().filter(older).find(|found| {
            found["phase"] == "result" && Effect::parse(found).is_some_and(|e| e.kind() == "red")
        });
        if let Some(red) = red {
            let data = json!({ "base": red["inputs"]["base"], "epoch": red["epoch"] });
            self.add(entry, "red.reused", data);
        }
        let lock = since
            .iter()
            .filter(older)
            .find(|found| found["phase"] == "test_locked");
        if let Some(lock) = lock {
            let data = json!({ "lock_sha256": lock["lock_sha256"], "epoch": lock["epoch"] });
            self.add(entry, "test_lock.reused", data);
        }
    }

    /// Preparing a workspace and packing the context.
    fn prepared(&mut self, entry: &Value) {
        let epoch = entry["epoch"].as_i64().unwrap_or(0);
        self.add(
            entry,
            "workspace.acquired",
            json!({
                "candidate": format!("candidate-e{epoch}"),
                "isolation": "separate git worktree; command containment is recorded in verdict.json (MME-9798, MME-9801)",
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
                self.patch_applied(entry, attempt, &diff_sha256);
                self.add(entry, "verification.reused", json!({ "attempt": attempt }));
            }
            Command::Conclude
            | Command::TarpitBaseline
            | Command::Route { .. }
            | Command::TarpitDelta { .. } => {}
        }
    }

    /// Add repair.no_progress when an earlier repair was never verified.
    /// Only a run that ends in FAIL looked at that repair.
    fn no_progress(&mut self, entry: &Value, earlier: &[Value]) {
        if let Some(conclusion) = view::conclusion(self.entries) {
            if conclusion["verdict"].as_str() != Some("FAIL") {
                return;
            }
        }
        let Some((attempt, diff_sha256)) = unchanged_repair(earlier) else {
            return;
        };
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

    fn patch_applied(&mut self, entry: &Value, attempt: usize, diff_sha256: &str) {
        self.add(
            entry,
            "patch.applied",
            json!({ "attempt": attempt, "diff_sha256": diff_sha256 }),
        );
    }
}

/// Why a model reply cannot be used, as the event name that reports it.
fn unusable(result: &Value) -> Option<&'static str> {
    match Reply::of(result) {
        Reply::Unavailable => Some("model.unavailable"),
        Reply::NoCode => Some("model.invalid_output"),
        Reply::Code(_) => None,
    }
}

/// A repair that returned the unchanged candidate and was not verified again.
/// The values are the model request's attempt and the diff's sha256.
fn unchanged_repair(earlier: &[Value]) -> Option<(usize, String)> {
    let last = earlier.iter().rev().find(|e| {
        e["phase"].as_str() == Some("result")
            && matches!(Command::parse(e), Some(Command::ModelRequest { .. }))
    })?;
    let Some(Command::ModelRequest { attempt, stage, .. }) = Command::parse(last) else {
        return None;
    };
    if stage != "repair" {
        return None;
    }
    if unusable(&last["result"]).is_some() {
        return None;
    }
    let (verify_attempt, diff_sha256) =
        earlier.iter().rev().find_map(|e| match Command::parse(e) {
            Some(Command::Verify {
                attempt,
                diff_sha256,
            }) => Some((attempt, diff_sha256)),
            _ => None,
        })?;
    if verify_attempt == attempt {
        return None;
    }
    Some((attempt, diff_sha256))
}
