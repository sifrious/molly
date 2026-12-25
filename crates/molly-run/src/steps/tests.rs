use serde_json::json;

use super::is_tier_zero;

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
