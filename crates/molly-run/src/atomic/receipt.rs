//! The receipt of an atomic task: one record that ties every stage to the same run id, with the
//! journal entry each stage rests on. It is written into the evidence bundle with the RED
//! verdict, the test lock and the applies, before the journal says that the run is concluded.

use molly_redaction::Redactor;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use super::effect::{self, Effect};
use super::gate::{context, lock};
use crate::command::Command;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::view;

/// The files that an atomic task adds to its evidence bundle, by their path inside it. None for
/// a workflow without RED.
#[must_use]
pub fn files(plan: &Plan, entries: &[Value], conclusion: &Conclusion) -> Vec<(String, Value)> {
    if !super::applies(plan) {
        return Vec::new();
    }
    let since = view::since_base(entries);
    let mut files = Vec::new();
    let red = Effect::Red {
        base: plan.base.clone(),
    };
    if let Some(entry) = effect::receipt(since, &red) {
        files.push((
            "red/verdict.json".to_owned(),
            entry["result"]["verdict"].clone(),
        ));
    }
    if let Some(entry) = lock(since, &plan.base) {
        files.push(("test-lock.json".to_owned(), without_chain(entry)));
    }
    for entry in effect::results(since, "apply") {
        let attempt = entry["inputs"]["attempt"].as_u64().unwrap_or(0);
        let mut record = entry["result"].clone();
        if let Some(object) = record.as_object_mut() {
            // The diff is in verify/attempt-<n>/candidate.diff once it was verified.
            object.shift_remove("diff");
        }
        files.push((format!("apply/attempt-{attempt}.json"), record));
    }
    files.push((
        "receipt.json".to_owned(),
        receipt(plan, entries, conclusion),
    ));
    files
}

/// The receipt: each stage of the atomic task, from intake to the conclusion, with the sequence
/// number of the journal entry that it rests on.
#[must_use]
pub fn receipt(plan: &Plan, entries: &[Value], conclusion: &Conclusion) -> Value {
    let since = view::since_base(entries);
    let run_id = plan.run_id.as_str();
    let doc = json!({
        "run": format!("run:{run_id}"),
        "attempt": view::attempt_id(run_id),
        "run_id": run_id,
        "workflow": plan.inputs.workflow.name,
        "stages": [
            intake(entries),
            selected(since, &plan.base),
            red(since, &plan.base, run_id),
            locked(since, &plan.base),
            implemented(entries, since, run_id),
            green(since, conclusion, run_id),
            json!({
                "stage": "receipt",
                "verdict": conclusion.verdict["outcome"],
                "blockers": conclusion.verdict["blockers"],
                "diff_sha256": (!conclusion.diff.is_empty())
                    .then(|| sha256_hex(conclusion.diff.as_bytes())),
            }),
        ],
        "reconciled": {
            "interrupted_effects": entries
                .iter()
                .filter(|entry| entry["phase"] == "interrupted" && Effect::parse(entry).is_some())
                .count(),
            "interrupted_model_requests": entries
                .iter()
                .filter(|entry| entry["phase"] == "interrupted" && Command::parse(entry).is_some())
                .count(),
            "reconciled_verifications": entries
                .iter()
                .filter(|entry| entry["phase"] == "reconciled")
                .count(),
            "epochs": entries.iter().filter_map(|entry| entry["epoch"].as_u64()).max(),
        },
    });
    Redactor::of_process().value(&doc)
}

fn intake(entries: &[Value]) -> Value {
    let started = view::started(entries);
    json!({
        "stage": "intake",
        "seq": started.map(|entry| entry["seq"].clone()),
        "task_sha256": started.map(|entry| entry["task_sha256"].clone()),
        "workflow_sha256": started.map(|entry| entry["workflow_sha256"].clone()),
    })
}

fn selected(entries: &[Value], base: &str) -> Value {
    let entry = context(entries, base);
    json!({
        "stage": "context",
        "seq": entry.map(|entry| entry["seq"].clone()),
        "base": base,
        "strategy": entry.map(|entry| entry["strategy"].clone()),
        "max_context_tokens": entry.map(|entry| entry["max_context_tokens"].clone()),
        "items": entry.and_then(|entry| entry["items"].as_array().map(Vec::len)),
        "dropped": entry.and_then(|entry| entry["dropped"].as_array().map(Vec::len)),
        "context_sha256": entry.map(|entry| entry["context_sha256"].clone()),
    })
}

fn red(entries: &[Value], base: &str, run_id: &str) -> Value {
    let effect = Effect::Red {
        base: base.to_owned(),
    };
    let entry = effect::receipt(entries, &effect);
    let verdict = entry.map(|entry| &entry["result"]["verdict"]);
    json!({
        "stage": "red",
        "seq": entry.map(|entry| entry["seq"].clone()),
        "id": effect.id(run_id),
        "meaningful": verdict.map(|verdict| verdict["red"]["meaningful"].clone()),
        "reason": verdict.map(|verdict| verdict["red"]["reason"].clone()),
        "failing_tests": verdict.map(|verdict| verdict["red"]["failing_tests"].clone()),
        "verdict_sha256": verdict.map(|verdict| sha256_hex(verdict.to_string().as_bytes())),
    })
}

fn locked(entries: &[Value], base: &str) -> Value {
    let entry = lock(entries, base);
    json!({
        "stage": "test_lock",
        "seq": entry.map(|entry| entry["seq"].clone()),
        "lock_sha256": entry.map(|entry| entry["lock_sha256"].clone()),
        "approved_by": entry.map(|entry| entry["approved_by"].clone()),
        "protected_sha256": entry.map(|entry| entry["protected_sha256"].clone()),
    })
}

fn implemented(entries: &[Value], since: &[Value], run_id: &str) -> Value {
    let mut applies: Vec<Value> = effect::results(since, "apply")
        .filter_map(|entry| {
            let effect = Effect::parse(entry)?;
            Some(json!({
                "seq": entry["seq"],
                "attempt": entry["inputs"]["attempt"],
                "effect_id": effect.id(run_id),
                "diff_sha256": entry["result"]["diff_sha256"],
            }))
        })
        .collect();
    applies.sort_by(|a, b| {
        let a_key = (
            a["attempt"].as_u64().unwrap_or(0),
            a["seq"].as_u64().unwrap_or(0),
        );
        let b_key = (
            b["attempt"].as_u64().unwrap_or(0),
            b["seq"].as_u64().unwrap_or(0),
        );
        a_key.cmp(&b_key)
    });
    let model_requests = entries
        .iter()
        .filter(|entry| {
            entry["phase"] == "intent"
                && matches!(Command::parse(entry), Some(Command::ModelRequest { .. }))
        })
        .count();
    json!({
        "stage": "implement",
        "inference": "local-only",
        "model_requests": model_requests,
        "applies": applies,
    })
}

fn green(entries: &[Value], conclusion: &Conclusion, run_id: &str) -> Value {
    let entry = entries.iter().rev().find(|entry| {
        entry["phase"] == "result"
            && matches!(Command::parse(entry), Some(Command::Verify { .. }))
            && entry["result"]["diff"].as_str() == Some(conclusion.diff.as_str())
    });
    let verdict = entry.map(|entry| &entry["result"]["verdict"]);
    json!({
        "stage": "green",
        "seq": entry.map(|entry| entry["seq"].clone()),
        "key": entry.and_then(Command::parse).map(|command| command.key(run_id)),
        "verifier": "molly-core verify",
        "outcome": verdict.map(|verdict| verdict["outcome"].clone()),
        "frozen_base": verdict.map(|verdict| verdict["frozen_base"].clone()),
        "diff_sha256": verdict.map(|verdict| verdict["diff_sha256"].clone()),
        "verdict_sha256": verdict.map(|verdict| sha256_hex(verdict.to_string().as_bytes())),
        "protected_sha256": entry.map(|entry| entry["result"]["protected_sha256"].clone()),
    })
}

/// A journal entry without the fields that chain it to the journal.
fn without_chain(entry: &Value) -> Value {
    let mut entry = entry.clone();
    if let Some(object) = entry.as_object_mut() {
        object.shift_remove("prev_sha256");
    }
    entry
}
