//! What became of a run's model requests and what they cost, worked out from its journal.

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::command::Command;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::reply::Reply;
use crate::view;

/// Every model request of a concluded run in the order it was sent, with its outcome.
#[must_use]
pub fn attempts(plan: &Plan, entries: &[Value], conclusion: &Conclusion) -> Vec<Value> {
    let model = plan.inputs.workflow.model();
    let outcome = conclusion.verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let mut out = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(Command::ModelRequest { attempt, .. }) = Command::parse(entry) else {
            continue;
        };
        match entry["phase"].as_str() {
            Some("interrupted") => {
                let mut lost = view::lost_request(entry);
                if let Value::Object(map) = &mut lost {
                    map.insert("model".to_string(), json!(model));
                }
                out.push(lost);
            }
            Some("result") => {
                let next = entries[index + 1..]
                    .iter()
                    .position(|e| view::is_reply(e, attempt));
                let unchanged = outcome == "FAIL" && next.is_none();
                let slice = match next {
                    Some(n) => &entries[..index + 1 + n],
                    None => entries,
                };
                let verified = view::verified(slice, attempt);
                out.push(answered(model, entry, verified, unchanged));
            }
            _ => {}
        }
    }
    out
}

/// What the journal's last entry says about the run.
#[must_use]
pub fn summary(requests: &[Value], conclusion: &Conclusion, wall_ms: u64) -> Value {
    let verdict = conclusion.verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let attempts = requests
        .iter()
        .filter_map(|request| request["attempt"].as_u64())
        .max()
        .unwrap_or(0);
    let failed_attempts = requests
        .iter()
        .filter(|request| request["verdict"].as_str() != Some("PASS"))
        .count();
    let model_requests = requests.len();
    let prompt_tokens = sum(requests, "prompt_tokens");
    let completion_tokens = sum(requests, "completion_tokens");
    let mut summary = json!({
        "verdict": verdict,
        "attempts": attempts,
        "failed_attempts": failed_attempts,
        "model_requests": model_requests,
        "prompt_tokens": prompt_tokens,
        "completion_tokens": completion_tokens,
        "wall_ms": wall_ms,
    });
    // The codes of the checks that ended the run before the model was asked (MME-9774).
    let failed = &conclusion.verdict["preflight"]["failed"];
    if failed.as_array().is_some_and(|codes| !codes.is_empty()) {
        summary["preflight"] = failed.clone();
    }
    summary
}

/// What one result entry says about the request it belongs to.
fn answered(model: &str, entry: &Value, verified: Option<Value>, unchanged: bool) -> Value {
    let inputs = &entry["inputs"];
    let reply = &entry["result"];
    let (outcome, verdict) = match (Reply::of(reply), verified) {
        (Reply::Unavailable, _) => ("model_unavailable", json!("NOT_RUN")),
        (Reply::NoCode, _) => ("invalid_output", json!("NOT_RUN")),
        (Reply::Code(_), Some(verified)) => {
            ("patch_proposed", verified["verdict"]["outcome"].clone())
        }
        (Reply::Code(_), None) if unchanged => ("no_progress", json!("FAIL")),
        (Reply::Code(_), None) => ("patch_proposed", json!("NOT_RUN")),
    };
    let mut record = json!({
        "attempt": inputs["attempt"],
        "stage": inputs["stage"],
        "model": model,
        "prompt_sha256": inputs["prompt_sha256"],
        "prompt_tokens": reply["prompt_tokens"],
        "completion_tokens": reply["completion_tokens"],
        "total_duration_ns": reply["total_duration_ns"],
        "request_ms": reply["request_ms"],
    });
    if reply["error"].is_string() {
        record["outcome"] = json!(outcome);
        record["error"] = reply["error"].clone();
    } else {
        let response = reply["response"].as_str().unwrap_or("");
        let response_sha256 = sha256_hex(response.as_bytes());
        record["response_sha256"] = json!(response_sha256);
        record["outcome"] = json!(outcome);
    }
    record["verdict"] = verdict;
    record
}

/// The evidence bundle's `accounting.json`.
#[must_use]
pub fn accounting(requests: &[Value], summary: &Value, epoch: u64) -> Value {
    let invalid_outputs = count(requests, "invalid_output");
    let interrupted_requests = count(requests, "interrupted");
    let model_ns = sum(requests, "total_duration_ns");
    json!({
        "outcome": summary["verdict"],
        "attempts": requests,
        "totals": {
            "model_requests": summary["model_requests"],
            "failed_attempts": summary["failed_attempts"],
            "invalid_outputs": invalid_outputs,
            "interrupted_requests": interrupted_requests,
            "prompt_tokens": summary["prompt_tokens"],
            "completion_tokens": summary["completion_tokens"],
            "model_ns": model_ns,
            "wall_ms_this_epoch": summary["wall_ms"],
            "epochs": epoch,
        },
        "note": "Totals include every request sent, whether it passed, failed verification, returned invalid output, could not reach the model, or was interrupted by a crash (tokens for an interrupted request are unknown). A receipt reused after a restart is counted once.",
    })
}

fn sum(requests: &[Value], field: &str) -> u64 {
    requests
        .iter()
        .filter_map(|request| request[field].as_u64())
        .sum()
}

fn count(requests: &[Value], outcome: &str) -> usize {
    requests
        .iter()
        .filter(|request| request["outcome"].as_str() == Some(outcome))
        .count()
}
