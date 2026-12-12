//! The evidence bundle of a concluded run: every file and what is in it.

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::accounting::{accounting, attempts, summary};
use crate::command::Command;
use crate::entry::{result, seal};
use crate::events;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::view;
use molly_verify::sha256_hex;

/// The files of the bundle by their path inside it, `bundle.sha256` last. `wall_ms` is how
/// long this process worked on the run, and `at_ms` is when it concluded.
#[must_use]
pub fn bundle(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    wall_ms: u64,
    at_ms: u64,
) -> Vec<(String, Vec<u8>)> {
    let requests = attempts(plan, entries);
    let summary = summary(&requests, conclusion, wall_ms);
    let pack = pack(plan);

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    files.push(("task.json".to_string(), plan.inputs.task_file.clone()));
    files.push(("workflow.yaml".to_string(), plan.inputs.workflow_file.clone()));
    files.push(("pack.json".to_string(), document(&pack)));
    files.push(("model-requests.jsonl".to_string(), lines(&requests)));
    if !conclusion.diff.is_empty() {
        files.push(("candidate.diff".to_string(), conclusion.diff.as_bytes().to_vec()));
    }
    files.extend(verifications(entries));
    files.push(("verdict.json".to_string(), document(&conclusion.verdict)));
    files.push((
        "accounting.json".to_string(),
        document(&accounting(&requests, &summary, plan.epoch)),
    ));
    files.push((
        "events.jsonl".to_string(),
        lines(&timeline(plan, entries, &pack, &summary, at_ms)),
    ));
    files.push((
        "run-state.json".to_string(),
        document(&view::run_state(&plan.run_id, entries)),
    ));
    files.push(("bundle.sha256".to_string(), manifest(&files)));
    files
}

/// Pretty-print a JSON value as bytes, with no trailing newline.
fn document(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).unwrap_or_default()
}

/// Write each value as one compact JSON line, each line ending with a newline.
fn lines(values: &[Value]) -> Vec<u8> {
    let mut out = String::new();
    for value in values {
        let _ = writeln!(out, "{value}");
    }
    out.into_bytes()
}

/// Build the pack value from the plan, with items in lexical order by path.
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

/// For each verify- receipt, emit its candidate diff and verdict files.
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

/// The timeline events, with the conclusion entry appended here.
fn timeline(
    plan: &Plan,
    entries: &[Value],
    pack: &Value,
    summary: &Value,
    at_ms: u64,
) -> Vec<Value> {
    // The journal does not say that the run is concluded before the bundle is complete,
    // so the conclusion entry is written here.
    let mut copied = entries.to_vec();
    copied.push(seal(
        result(&Command::Conclude, summary),
        copied.len(),
        plan.epoch,
        at_ms,
        "",
    ));
    events::timeline(&plan.run_id, &copied, Some(&plan.inputs.workflow), Some(pack))
}

/// The bundle.sha256 manifest: one line per file, sorted by path.
fn manifest(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::new();
    for (path, bytes) in sorted {
        let _ = write!(out, "{}  {}\n", sha256_hex(bytes), path);
    }
    out.into_bytes()
}
