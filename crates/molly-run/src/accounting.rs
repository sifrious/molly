//! What became of a run's model requests and what they cost, worked out from its journal.

use serde_json::{Value, json};

use crate::command::Command;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::reply::Reply;
use crate::view;

use molly_verify::sha256_hex;

/// Every model request of a concluded run in the order it was sent, with its outcome.
#[must_use]
pub fn attempts(plan: &Plan, entries: &[Value]) -> Vec<Value> {
    let model = plan.inputs.workflow.model();
    let mut out = Vec::new();
    for entry in entries {
        if entry["phase"].as_str() != Some("result") {
            continue;
        }
        let Some(Command::ModelRequest { attempt, .. }) = Command::parse(entry) else {
            continue;
        };
        for mut lost in view::lost_requests(entries, attempt) {
            if let Value::Object(map) = &mut lost {
                map.insert("model".to_string(), Value::String(model.to_string()));
            }
            out.push(lost);
        }
        let verified = view::verified(entries, attempt);
        out.push(answered(model, entry, verified));
    }
    out
}

/// What the journal's last entry says about the run.
#[must_use]
pub fn summary(requests: &[Value], conclusion: &Conclusion, wall_ms: u64) -> Value {
    let verdict = conclusion.verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let attempts = conclusion.attempts;
    let failed_attempts = requests
        .iter()
        .filter(|request| request["verdict"].as_str() != Some("PASS"))
        .count();
    let model_requests = requests.len();
    let prompt_tokens = sum(requests, "prompt_tokens");
    let completion_tokens = sum(requests, "completion_tokens");
    json!({
        "verdict": verdict,
        "attempts": attempts,
        "failed_attempts": failed_attempts,
        "model_requests": model_requests,
        "prompt_tokens": prompt_tokens,
        "completion_tokens": completion_tokens,
        "wall_ms": wall_ms,
    })
}

/// What one result entry says about the request it belongs to.
fn answered(model: &str, entry: &Value, verified: Option<Value>) -> Value {
    let inputs = &entry["inputs"];
    let reply = &entry["result"];
    let (outcome, verdict) = match (Reply::of(reply), verified) {
        (Reply::Unavailable, _) => ("model_unavailable", json!("NOT_RUN")),
        (Reply::NoCode, _) => ("invalid_output", json!("NOT_RUN")),
        (Reply::Code(_), Some(verified)) => {
            ("patch_proposed", verified["verdict"]["outcome"].clone())
        }
        (Reply::Code(_), None) => ("no_progress", json!("FAIL")),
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
        record["error"] = json!(reply["error"]);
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
