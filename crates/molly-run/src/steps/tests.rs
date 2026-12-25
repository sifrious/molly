use std::time::Duration;

use serde_json::{Value, json};

use molly_provider::{ProviderError, ProviderKind, Tier};
use molly_redaction::Redactor;

use super::{AttemptUsage, delta_task, failed_request, is_tier_zero};

#[test]
fn a_route_to_the_deterministic_step_is_tier_zero_and_a_local_model_is_not() {
    assert!(is_tier_zero(
        &json!({"tier": "local", "provider": "none", "model": "tier-zero"})
    ));
    assert!(is_tier_zero(
        &json!({"tier": "local", "model": "tier-zero"})
    ));
    assert!(!is_tier_zero(
        &json!({"tier": "local", "provider": "ollama", "model": "qwen3-coder:30b"})
    ));
    assert!(!is_tier_zero(
        &json!({"tier": "sonnet", "provider": "claude-code", "model": "claude-sonnet-5-5"})
    ));
}

#[test]
fn a_review_masks_the_secrets_in_the_text_of_its_task() {
    let token = format!("ghp_{}", "a1".repeat(18));
    let task = json!({
        "id": "t", "title": "Fix the call", "description": format!("It sends {token}."),
        "repo": "r", "symbols": [], "acceptance": [], "authorized_files": ["src/lib.rs"],
        "protected": [], "verification": [{"cmd": ["cargo", "test"], "timeout_s": 1}],
    });
    let task = serde_json::from_value(task).expect("a task");
    assert_eq!(
        delta_task(&task, &Redactor::of_process()),
        "Fix the call\n\nIt sends [redacted:github_token]."
    );
}

/// The budget tells an interrupted request from one that timed out by this name.
#[test]
fn only_an_interrupted_request_is_recorded_as_interrupted() {
    let usage = AttemptUsage::unanswered(1, Tier::Haiku, ProviderKind::ClaudeCode, "m", None);
    let kind = |error: &ProviderError| failed_request(error, &usage)["error_kind"].clone();
    assert_eq!(kind(&ProviderError::Interrupted), "interrupted");
    let after = Duration::from_secs(600);
    assert_eq!(kind(&ProviderError::Timeout { after }), Value::Null);
}
