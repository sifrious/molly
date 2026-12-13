//! The evidence bundle of a concluded run: every file and what is in it.

use std::fmt::Write as _;

use molly_redaction::Redactor;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::accounting::{accounting, attempts, summary};
use crate::command::Command;
use crate::entry::{result, seal};
use crate::events;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::view;

/// The files of the bundle by their path inside it, `bundle.sha256` last. `wall_ms` is how
/// long this process worked on the run, and `at_ms` is when it concluded.
#[must_use]
pub fn bundle(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    wall_ms: u64,
    at_ms: u64,
    _redactor: &Redactor,
) -> Vec<(String, Vec<u8>)> {
    let requests = attempts(plan, entries);
    let summary = summary(&requests, conclusion, wall_ms);
    let pack = pack(plan);

    let mut files = vec![
        file("task.json", plan.inputs.task_file.clone()),
        file("workflow.yaml", plan.inputs.workflow_file.clone()),
        file("pack.json", document(&pack)),
        file("model-requests.jsonl", lines(&requests)),
    ];
    if !conclusion.diff.is_empty() {
        files.push(file("candidate.diff", conclusion.diff.as_bytes().to_vec()));
    }
    files.extend(verifications(entries));
    files.extend([
        file("verdict.json", document(&conclusion.verdict)),
        file(
            "accounting.json",
            document(&accounting(&requests, &summary, plan.epoch)),
        ),
        file(
            "events.jsonl",
            lines(&timeline(plan, entries, &pack, &summary, at_ms)),
        ),
        file(
            "run-state.json",
            document(&view::run_state(&plan.run_id, entries)),
        ),
    ]);
    files.push(file("bundle.sha256", manifest(&files)));
    files
}

/// A file of the bundle: its path inside it, and its bytes.
fn file(path: &str, bytes: Vec<u8>) -> (String, Vec<u8>) {
    (path.to_string(), bytes)
}

/// A JSON document as a person reads it, without a newline at the end.
fn document(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).unwrap_or_default()
}

/// Each value on a line of its own.
fn lines(values: &[Value]) -> Vec<u8> {
    let mut out = String::new();
    for value in values {
        let _ = writeln!(out, "{value}");
    }
    out.into_bytes()
}

/// What the model got to see, by path and digest, and what the limit left out.
fn pack(plan: &Plan) -> Value {
    let items: Vec<Value> = plan
        .pack
        .iter()
        .map(|item| {
            let content = item.content.as_bytes();
            json!({
                "path": item.path,
                "reason": item.reason,
                "revision": plan.base,
                "sha256": sha256_hex(content),
                "bytes": content.len(),
            })
        })
        .collect();
    json!({"strategy": "lexical", "items": items, "dropped": plan.dropped})
}

/// Every verified diff with its verdict.
fn verifications(entries: &[Value]) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, receipt) in view::receipts(entries) {
        if name.starts_with("verify-") {
            let attempt = receipt["attempt"].as_u64().unwrap_or(0);
            let diff_path = format!("verify/attempt-{attempt}/candidate.diff");
            let diff = receipt["diff"].as_str().unwrap_or("").as_bytes().to_vec();
            files.push((diff_path, diff));
            let verdict_path = format!("verify/attempt-{attempt}/verdict.json");
            files.push((verdict_path, document(&receipt["verdict"])));
        }
    }
    files
}

/// The events of the run, its conclusion last.
fn timeline(
    plan: &Plan,
    entries: &[Value],
    pack: &Value,
    summary: &Value,
    at_ms: u64,
) -> Vec<Value> {
    // The journal does not say that the run is concluded before the bundle is complete,
    // so that entry is made here.
    let mut copied = entries.to_vec();
    copied.push(seal(
        result(&Command::Conclude, summary),
        copied.len(),
        plan.epoch,
        at_ms,
        "",
    ));
    events::timeline(
        &plan.run_id,
        &copied,
        Some(&plan.inputs.workflow),
        Some(pack),
    )
}

/// The digest of each file, sorted by path.
fn manifest(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::new();
    for (path, bytes) in sorted {
        let _ = writeln!(out, "{}  {path}", sha256_hex(bytes));
    }
    out.into_bytes()
}
