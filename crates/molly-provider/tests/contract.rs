//! Reads the wave 0 attempt fixtures and checks the provider crate agrees with them:
//! tier and provider names, the cost class each provider implies, and the usage object a
//! provider's `AttemptUsage` produces.

use std::path::PathBuf;

use molly_provider::{
    AttemptUsage, CostClass, Inference, ProviderKind, Reply, Tier, Usage, provider_for,
};
use serde_json::Value;

fn fixture(dir: &str, name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/wave0")
        .join(dir)
        .join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("read {}", path.display()));
    serde_json::from_str(&text).expect("json")
}

fn count(value: &Value) -> Option<u64> {
    value.as_u64()
}

#[test]
fn every_attempt_fixture_is_what_the_provider_crate_would_report() {
    for name in ["minimal", "full", "parity"] {
        let attempt = fixture("fixtures/attempt", name);
        let tier = Tier::parse(attempt["tier"].as_str().expect("tier")).expect("known tier");
        let provider = ProviderKind::parse(attempt["provider"].as_str().expect("provider"))
            .expect("known provider");
        assert_eq!(tier.as_str(), attempt["tier"], "{name}");
        assert_eq!(provider.as_str(), attempt["provider"], "{name}");

        let usage = &attempt["usage"];
        assert_eq!(
            usage["cost_class"],
            provider.cost_class().as_str(),
            "{name}"
        );
        if provider == ProviderKind::Ollama {
            assert_eq!(tier, Tier::Local, "{name}");
        } else {
            assert_ne!(tier, Tier::Local, "{name}");
        }
        assert_eq!(provider_for(tier, provider), provider, "{name}");
        if provider.cost_class() != CostClass::Metered {
            assert!(usage["cost_usd"].is_null(), "{name}");
        }

        // The usage the fixture records is what AttemptUsage writes for the same counts.
        let reply = Reply {
            text: String::new(),
            model: attempt["model"].as_str().expect("model").to_owned(),
            usage: Usage {
                input_tokens: count(&usage["input_tokens"]),
                output_tokens: count(&usage["output_tokens"]),
                cache_read_tokens: count(&usage["cache_read_tokens"]),
                cache_write_tokens: count(&usage["cache_write_tokens"]),
            },
            request_ms: 0,
            total_duration_ns: None,
            cost_usd: usage["cost_usd"].as_f64(),
            truncated: false,
        };
        let route = attempt["route_sha256"].as_str().map(str::to_owned);
        let record = AttemptUsage::answered(1, tier, provider, &reply, route).to_json();
        assert_eq!(record["tier"], attempt["tier"], "{name}");
        assert_eq!(record["provider"], attempt["provider"], "{name}");
        assert_eq!(record["usage"], attempt["usage"], "{name}");
        assert_eq!(record["route_sha256"], attempt["route_sha256"], "{name}");
    }
}

#[test]
fn an_unanswered_attempt_writes_null_counts_in_the_schema_shape() {
    let record = AttemptUsage::unanswered(
        2,
        Tier::Opus,
        ProviderKind::ClaudeCode,
        "claude-opus-5-5",
        None,
    )
    .to_json();
    assert_eq!(
        record["usage"],
        serde_json::json!({
            "input_tokens": null, "output_tokens": null, "cache_read_tokens": null,
            "cache_write_tokens": null, "cost_class": "subscription", "cost_usd": null
        })
    );
    assert!(record["route_sha256"].is_null());
}

#[test]
fn the_inference_values_match_the_workflow_schema() {
    let schema = fixture("schemas", "workflow.schema");
    let text = schema.to_string();
    for value in ["local-only", "claude", "mixed"] {
        assert!(text.contains(&format!("\"{value}\"")), "{value}");
        assert!(Inference::parse(value).is_some(), "{value}");
    }
}

#[test]
fn tiers_and_providers_match_the_common_schema() {
    let common = fixture("schemas", "common.schema");
    let tiers: Vec<&str> = common["$defs"]["tier"]["enum"]
        .as_array()
        .expect("tier enum")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(tiers, ["local", "haiku", "sonnet", "opus"]);
    let providers: Vec<&str> = common["$defs"]["provider"]["enum"]
        .as_array()
        .expect("provider enum")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // common 1.2 adds `none`, the provider of an attempt that called no model (tier zero). It is
    // a value of the record, not a provider this crate builds.
    assert_eq!(
        providers,
        ["ollama", "claude-code", "anthropic-api", "none"]
    );
    for provider in &providers[..3] {
        assert!(ProviderKind::parse(provider).is_some(), "{provider}");
    }
    assert!(ProviderKind::parse("none").is_none());
}
