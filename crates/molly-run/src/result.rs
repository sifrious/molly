//! What `molly-core run` prints and exits with, from what [`crate::run_wired`] returned: the
//! `run-result.v1` document of a run that concluded, or the lease refusal of exit 4. Kept here
//! so tests of a run from a hand-off check the same document the command prints.

use serde_json::{Value, json};

use crate::Summary;
use crate::durable::LeaseError;

/// The `run-result.v1` document of a concluded run and its exit code: 5 with `stop` for a
/// budget stop (`contracts/wave0/exit-codes.json`), else the code of its verdict.
#[must_use]
pub fn run_result(summary: &Summary) -> (Value, u8) {
    let mut document = json!({
        "schema_version": "run-result.v1",
        "run_id": summary.run_id,
        "verdict": summary.verdict,
        "evidence": summary.evidence,
        "attempts": summary.attempts,
        "failed_attempts": summary.failed_attempts,
        "model_requests": summary.model_requests,
        "prompt_tokens": summary.prompt_tokens,
        "completion_tokens": summary.completion_tokens,
        "wall_ms": summary.wall_ms,
        "epoch": summary.epoch,
        "resumed": summary.resumed,
        "replayed": summary.replayed,
        "state": summary.state,
    });
    if !summary.warnings.is_empty() {
        document["warnings"] = json!(summary.warnings);
    }
    // Only a task with a `workflow` section (MOLLY-FLOW) has one. run-result.v1 has no such field,
    // so a run without that section prints the contract's document unchanged.
    if let Some(workflow_id) = &summary.workflow_id {
        document["workflow_id"] = json!(workflow_id);
    }
    let code = match &summary.stop {
        Some(stop) => {
            document["stop"] = stop.clone();
            5
        }
        None => molly_verify::Outcome::parse(&summary.verdict).exit_code(),
    };
    (document, code)
}

/// Another live process holds this run or its task, or this one lost its lease: the
/// document of exit 4.
#[must_use]
pub fn lease_refusal(error: &LeaseError) -> (Value, u8) {
    let mut document = json!({"error": error.code(), "message": error.to_string()});
    if let LeaseError::AlreadyLeased {
        holder,
        expires_at_ms,
    } = error
    {
        document["holder"] = holder.clone();
        document["expires_at_ms"] = json!(expires_at_ms);
    }
    (document, 4)
}
