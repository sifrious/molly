//! `attempt.v1`: tier, provider and usage per attempt, against the wave 0 schema and fixtures
//! and against the requests of the recorded runs.

mod recorded;

use std::path::PathBuf;

use jsonschema::Validator;
use molly_run::accounting::{
    AttemptUsage, attempts, attempts_with_usage, tier_zero_usage, totals_by_tier,
    usages_from_journal, with_usage,
};
use molly_run::view;
use serde_json::{Map, Value, json};

fn contracts() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/wave0")
}

fn read(path: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("file")).expect("json")
}

/// The attempt schema with its `common.schema.json` references pointed at an embedded copy.
fn attempt_schema() -> Validator {
    let mut schema = read(contracts().join("schemas/attempt.schema.json"));
    let common = read(contracts().join("schemas/common.schema.json"));
    schema["$defs"] = common["$defs"].clone();
    let text = schema
        .to_string()
        .replace("common.schema.json#/$defs/", "#/$defs/");
    jsonschema::validator_for(&serde_json::from_str(&text).expect("json")).expect("compiles")
}

fn assert_valid(validator: &Validator, record: &Value, label: &str) {
    let errors: Vec<String> = validator
        .iter_errors(record)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{label}: {errors:?}\n{record}");
}

fn requests(run: &str, usages: &[AttemptUsage]) -> Vec<Value> {
    attempts_with_usage(
        &recorded::last_plan(run),
        &recorded::journal(run),
        &recorded::conclusion(run),
        usages,
    )
}

#[test]
fn the_validator_refuses_the_invalid_fixtures_and_takes_the_valid_ones() {
    let validator = attempt_schema();
    for name in ["minimal.json", "full.json", "parity.json"] {
        assert_valid(
            &validator,
            &read(contracts().join("fixtures/attempt").join(name)),
            name,
        );
    }
    for name in [
        "no-tier.json",
        "ollama-as-opus.json",
        "subscription-with-cost.json",
    ] {
        let record = read(contracts().join("invalid/attempt").join(name));
        assert!(!validator.is_valid(&record), "{name} must be invalid");
    }
}

/// The fixture's usage as the provider layer would hand it over.
fn usage_of(fixture: &Value) -> AttemptUsage {
    let usage = &fixture["usage"];
    AttemptUsage {
        attempt: fixture["attempt"].as_u64().expect("attempt"),
        tier: fixture["tier"].as_str().expect("tier").to_owned(),
        provider: fixture["provider"].as_str().expect("provider").to_owned(),
        model: fixture["model"].as_str().map(str::to_owned),
        input_tokens: usage["input_tokens"].as_u64(),
        output_tokens: usage["output_tokens"].as_u64(),
        cache_read_tokens: usage["cache_read_tokens"].as_u64(),
        cache_write_tokens: usage["cache_write_tokens"].as_u64(),
        cost_usd: usage["cost_usd"].as_f64(),
        route_sha256: fixture["route_sha256"].as_str().map(str::to_owned),
    }
}

#[test]
fn a_legacy_record_plus_its_usage_is_the_fixture() {
    for name in ["minimal.json", "full.json", "parity.json"] {
        let fixture = read(contracts().join("fixtures/attempt").join(name));
        let mut legacy = fixture.as_object().expect("object").clone();
        for key in [
            "schema_version",
            "tier",
            "provider",
            "usage",
            "route_sha256",
        ] {
            legacy.remove(key);
        }
        legacy.insert("model".to_owned(), json!(""));
        let record = with_usage(Value::Object(legacy), &[usage_of(&fixture)]);
        assert_eq!(record, fixture, "{name}");
        let keys = |value: &Value| {
            value
                .as_object()
                .expect("object")
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut got = keys(&record);
        let mut want = keys(&fixture);
        got.sort();
        want.sort();
        assert_eq!(got, want, "{name}");
    }
}

/// Accounting schema 2 (MME-9587) fields on `attempts()` and recorded `model-requests.jsonl`
/// records. `attempt.v1` (`attempts.json`) forbids additional properties and fills `provider`
/// from usage (defaulting legacy local runs to `"ollama"`), so `with_usage` strips these.
const SCHEMA_2_FIELDS: &[&str] = &[
    "request_id",
    "request_category",
    "provider",
    "prompt_bytes",
    "prompt_chars",
    "logical_input_tokens",
    "logical_input_tokens_kind",
    "tokenizer",
    "prompt_tokens_evaluated",
    "prompt_tokens_cached",
    "prompt_cache_status",
    "load_duration_ns",
    "prompt_eval_duration_ns",
    "eval_duration_ns",
    "done_reason",
    "billed_cost_usd",
    "billed_cost_status",
    "provider_version",
    "prompt_eval_count_semantics",
    "prompt_input_tokens",
    "prompt_tokens_uncached",
];

#[test]
fn the_recorded_attempts_are_valid_attempt_v1_records_with_the_same_numbers() {
    let validator = attempt_schema();
    let mut total = 0;
    for run in recorded::with_evidence() {
        let old = attempts(
            &recorded::last_plan(run),
            &recorded::journal(run),
            &recorded::conclusion(run),
        );
        let new = requests(run, &[]);
        assert_eq!(old.len(), new.len(), "{run}");
        for (old, new) in old.iter().zip(&new) {
            assert_valid(&validator, new, run);
            let Value::Object(old) = old else {
                panic!("object")
            };
            for (key, value) in old {
                if SCHEMA_2_FIELDS.contains(&key.as_str()) {
                    continue;
                }
                assert_eq!(&new[key.as_str()], value, "{run}: {key} changed");
            }
            assert_eq!(new["tier"], "local");
            assert_eq!(new["provider"], "ollama");
            assert_eq!(new["usage"]["cost_class"], "local");
            assert_eq!(new["usage"]["input_tokens"], new["prompt_tokens"]);
            assert_eq!(new["usage"]["output_tokens"], new["completion_tokens"]);
            assert_eq!(new["route_sha256"], Value::Null);
            total += 1;
        }
    }
    assert_eq!(total, 16, "the recorded runs whose evidence concluded");
}

/// Every line of every recorded `model-requests.jsonl`: Molly's 20 recorded attempts, the old
/// layout's included.
fn recorded_lines(dir: &std::path::Path, found: &mut Vec<Value>) {
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            recorded_lines(&path, found);
        } else if path
            .file_name()
            .is_some_and(|name| name == "model-requests.jsonl")
        {
            let text = std::fs::read_to_string(&path).expect("text");
            found.extend(
                text.lines()
                    .map(|line| serde_json::from_str(line).expect("json")),
            );
        }
    }
}

#[test]
fn the_twenty_recorded_attempts_are_still_valid() {
    let validator = attempt_schema();
    let mut found = Vec::new();
    recorded_lines(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures"),
        &mut found,
    );
    assert_eq!(found.len(), 20);
    for record in found {
        let new = with_usage(record.clone(), &[]);
        assert_valid(&validator, &new, "recorded attempt");
        let Value::Object(old) = &record else {
            panic!("object")
        };
        for (key, value) in old {
            if SCHEMA_2_FIELDS.contains(&key.as_str()) {
                continue;
            }
            assert_eq!(&new[key.as_str()], value, "{key} changed");
        }
    }
}

#[test]
fn an_interrupted_record_gets_tier_provider_and_null_counts() {
    let validator = attempt_schema();
    let lost = json!({
        "attempt": 2, "stage": "repair", "prompt_sha256": "a".repeat(64),
        "outcome": "interrupted", "verdict": "NOT_RUN", "epoch": 1,
        "note": "Sent before the holder was killed, so the reply was lost.",
        "model": "qwen3-coder:30b",
    });
    let record = with_usage(lost, &[]);
    assert_valid(&validator, &record, "interrupted");
    assert_eq!(record["usage"]["input_tokens"], Value::Null);
    assert_eq!(record["usage"]["output_tokens"], Value::Null);
    assert!(record.get("prompt_tokens").is_none());
    let entry = json!({"inputs": {"attempt": 2, "stage": "repair", "prompt_sha256": "b".repeat(64)}, "lost_epoch": 1});
    let lost = view::lost_request(&entry);
    let Value::Object(mut map) = lost else {
        panic!("object")
    };
    map.insert("model".to_owned(), json!("m"));
    assert_valid(
        &validator,
        &with_usage(Value::Object(map), &[]),
        "lost_request",
    );
}

#[test]
fn a_claude_attempt_reports_its_own_tokens_and_class() {
    let validator = attempt_schema();
    let base = json!({
        "attempt": 1, "stage": "implement", "model": "", "prompt_sha256": "c".repeat(64),
        "prompt_tokens": 9, "completion_tokens": 9, "total_duration_ns": null, "request_ms": 5,
        "response_sha256": "d".repeat(64), "outcome": "patch_proposed", "verdict": "PASS",
    });
    let mut usage = AttemptUsage {
        attempt: 1,
        tier: "sonnet".to_owned(),
        provider: "claude-code".to_owned(),
        model: Some("claude-sonnet-5-5".to_owned()),
        input_tokens: Some(1200),
        output_tokens: Some(300),
        cache_read_tokens: None,
        cache_write_tokens: Some(0),
        cost_usd: Some(9.0),
        route_sha256: Some("e".repeat(64)),
    };
    let record = with_usage(base.clone(), std::slice::from_ref(&usage));
    assert_valid(&validator, &record, "claude-code");
    assert_eq!(record["model"], "claude-sonnet-5-5");
    assert_eq!(record["prompt_tokens"], 1200, "the old fields follow usage");
    assert_eq!(record["usage"]["cost_class"], "subscription");
    assert_eq!(
        record["usage"]["cost_usd"],
        Value::Null,
        "subscription has no price"
    );
    assert_eq!(
        record["usage"]["cache_read_tokens"],
        Value::Null,
        "unreported is null, not 0"
    );
    assert_eq!(record["usage"]["cache_write_tokens"], 0);

    usage.provider = "anthropic-api".to_owned();
    let record = with_usage(base, &[usage]);
    assert_valid(&validator, &record, "anthropic-api");
    assert_eq!(record["usage"]["cost_class"], "metered");
    assert_eq!(record["usage"]["cost_usd"], 9.0);
}

#[test]
fn a_tier_zero_attempt_is_a_valid_record_with_no_counts() {
    let validator = attempt_schema();
    let base = json!({
        "attempt": 1, "stage": "implement", "model": "", "prompt_sha256": "c".repeat(64),
        "prompt_tokens": null, "completion_tokens": null, "total_duration_ns": null, "request_ms": null,
        "response_sha256": "d".repeat(64), "outcome": "patch_proposed", "verdict": "PASS",
    });
    let record = with_usage(base, &[tier_zero_usage(1, None)]);
    assert_valid(&validator, &record, "tier zero");
    assert_eq!(record["model"], "tier-zero");
    assert_eq!(record["usage"]["input_tokens"], Value::Null);
}

#[test]
fn usage_written_in_the_journal_is_read_back_and_the_last_request_wins() {
    let result = |attempt: u64, tier: &str| {
        json!({
            "command": "model_request", "phase": "result",
            "inputs": {"attempt": attempt, "stage": "implement", "prompt_sha256": "f".repeat(64)},
            "result": {"attempt_usage": {
                "tier": tier, "provider": "claude-code", "model": "claude-opus-5-5",
                "input_tokens": 5, "output_tokens": 6, "route_sha256": "0".repeat(64),
            }},
        })
    };
    let unrelated =
        json!({"command": "verify", "phase": "result", "inputs": {"attempt": 1}, "result": {}});
    let usages = usages_from_journal(&[
        result(1, "sonnet"),
        unrelated,
        result(1, "opus"),
        result(2, "opus"),
    ]);
    assert_eq!(usages.len(), 2);
    assert_eq!(usages[0].attempt, 1);
    assert_eq!(usages[0].tier, "opus");
    assert_eq!(usages[0].cache_read_tokens, None);
    assert!(usages_from_journal(&[json!({"command": "model_request", "phase": "result", "inputs": {"attempt": 1}, "result": {}})]).is_empty());
}

#[test]
fn totals_by_tier_add_each_tier_alone() {
    let record = |tier: &str, input: u64, cost: Option<f64>| {
        let mut usage = Map::new();
        usage.insert("input_tokens".into(), json!(input));
        usage.insert("output_tokens".into(), json!(1));
        usage.insert("cost_usd".into(), json!(cost));
        json!({"tier": tier, "usage": Value::Object(usage)})
    };
    let totals = totals_by_tier(&[
        record("sonnet", 10, None),
        record("sonnet", 5, Some(0.5)),
        record("opus", 1, None),
    ]);
    assert_eq!(totals["sonnet"]["requests"], 2);
    assert_eq!(totals["sonnet"]["input_tokens"], 15);
    assert_eq!(totals["sonnet"]["cost_usd"], 0.5);
    assert_eq!(totals["opus"]["requests"], 1);
}

#[test]
fn provider_errors_map_to_outcomes_and_exit_5_stops() {
    use molly_run::accounting::provider_error_outcome as map;
    assert_eq!(map("unavailable", false), Ok(("model_unavailable", None)));
    assert_eq!(map("timeout", false), Ok(("model_unavailable", None)));
    assert_eq!(map("unsupported", false), Ok(("model_unavailable", None)));
    assert_eq!(map("rate_limited", true), Ok(("model_unavailable", None)));
    assert_eq!(
        map("rate_limited", false),
        Ok(("model_unavailable", Some("usage_window_exhausted")))
    );
    assert_eq!(
        map("token_cap", true),
        Ok(("model_unavailable", Some("token_cap_reached")))
    );
    assert_eq!(map("invalid", false), Ok(("invalid_output", None)));
    assert_eq!(map("interrupted", false), Ok(("interrupted", None)));
    assert!(map("brand_new", false).is_err());
}

#[test]
fn every_invalid_attempt_fixture_comes_out_of_with_usage_valid() {
    use molly_run::accounting::try_with_usage;
    let validator = attempt_schema();
    let legacy = |fixture: &Value| {
        let mut legacy = fixture.as_object().expect("object").clone();
        for key in [
            "schema_version",
            "tier",
            "provider",
            "usage",
            "route_sha256",
        ] {
            legacy.remove(key);
        }
        Value::Object(legacy)
    };
    // Ollama on an Opus tier: refused, and the record falls back with a note.
    let fixture = read(contracts().join("invalid/attempt/ollama-as-opus.json"));
    let usage = AttemptUsage {
        tier: "opus".to_owned(),
        ..usage_of_invalid(&fixture)
    };
    assert!(try_with_usage(legacy(&fixture), std::slice::from_ref(&usage)).is_err());
    let record = with_usage(legacy(&fixture), &[usage]);
    assert_valid(&validator, &record, "ollama-as-opus");
    assert_eq!(record["tier"], "local");
    assert!(
        record["note"]
            .as_str()
            .expect("note")
            .contains("does not go with")
    );
    // A subscription attempt with a price: the price is dropped, not recorded.
    let fixture = read(contracts().join("invalid/attempt/subscription-with-cost.json"));
    let record = with_usage(legacy(&fixture), &[usage_of_invalid(&fixture)]);
    assert_valid(&validator, &record, "subscription-with-cost");
    assert_eq!(record["usage"]["cost_usd"], Value::Null);
    // A record with no tier cannot come out of with_usage: it always writes one.
    let fixture = read(contracts().join("invalid/attempt/no-tier.json"));
    assert_valid(&validator, &with_usage(legacy(&fixture), &[]), "no-tier");
}

fn usage_of_invalid(fixture: &Value) -> AttemptUsage {
    AttemptUsage {
        attempt: 1,
        tier: fixture["tier"].as_str().unwrap_or("local").to_owned(),
        provider: fixture["provider"].as_str().expect("provider").to_owned(),
        model: fixture["model"].as_str().map(str::to_owned),
        input_tokens: fixture["usage"]["input_tokens"].as_u64(),
        output_tokens: fixture["usage"]["output_tokens"].as_u64(),
        cache_read_tokens: None,
        cache_write_tokens: None,
        cost_usd: fixture["usage"]["cost_usd"].as_f64(),
        route_sha256: None,
    }
}

#[test]
fn a_bad_usage_is_checked_before_it_is_written() {
    let good = AttemptUsage {
        attempt: 1,
        tier: "sonnet".to_owned(),
        provider: "claude-code".to_owned(),
        model: Some("claude-sonnet-5-5".to_owned()),
        input_tokens: Some(1),
        output_tokens: Some(1),
        cache_read_tokens: None,
        cache_write_tokens: None,
        cost_usd: None,
        route_sha256: Some("a".repeat(64)),
    };
    assert_eq!(good.validate(), Ok(()));
    let bad = |change: fn(&mut AttemptUsage)| {
        let mut usage = good.clone();
        change(&mut usage);
        usage.validate().expect_err("must be refused")
    };
    assert!(bad(|u| u.tier = "gpt".into()).contains("unknown tier"));
    assert!(bad(|u| u.provider = "openai".into()).contains("unknown provider"));
    assert!(bad(|u| u.provider = "ollama".into()).contains("does not go with"));
    assert!(bad(|u| u.tier = "local".into()).contains("does not go with"));
    assert!(bad(|u| u.model = Some("has space".into())).contains("model id"));
    assert!(bad(|u| u.model = Some(String::new())).contains("model id"));
    assert!(bad(|u| u.route_sha256 = Some("ABC".into())).contains("route_sha256"));
    assert!(bad(|u| u.cost_usd = Some(-1.0)).contains("cost_usd"));
    assert!(bad(|u| u.cost_usd = Some(f64::NAN)).contains("cost_usd"));
}

#[test]
fn bad_usage_in_the_journal_is_reported_and_left_out() {
    let entry = |attempt: u64, tier: &str| {
        json!({
            "command": "model_request", "phase": "result",
            "inputs": {"attempt": attempt, "stage": "implement", "prompt_sha256": "f".repeat(64)},
            "result": {"attempt_usage": {"tier": tier, "provider": "ollama", "model": "m"}},
        })
    };
    let (usages, problems) =
        molly_run::accounting::usages_and_problems(&[entry(1, "local"), entry(2, "opus")]);
    assert_eq!(usages.len(), 1);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("attempt 2:"));
}

#[test]
fn a_routed_attempt_with_no_model_is_never_written_with_an_empty_one() {
    use molly_run::accounting::try_with_usage;
    let validator = attempt_schema();
    let base = json!({
        "attempt": 1, "stage": "implement", "model": "", "prompt_sha256": "c".repeat(64),
        "prompt_tokens": 1, "completion_tokens": 1, "total_duration_ns": null, "request_ms": 5,
        "response_sha256": "d".repeat(64), "outcome": "patch_proposed", "verdict": "PASS",
    });
    assert!(try_with_usage(base.clone(), &[]).is_err());
    let record = with_usage(base, &[]);
    assert_eq!(record["model"], "unknown");
    assert!(
        record["note"]
            .as_str()
            .expect("note")
            .contains("no model is known")
    );
    assert_valid(&validator, &record, "no model");
}

#[test]
fn tier_zero_attempts_stay_out_of_the_totals() {
    use molly_run::accounting::{is_tier_zero, tier_zero_attempts};
    let base = json!({
        "attempt": 1, "stage": "implement", "model": "", "prompt_sha256": "c".repeat(64),
        "prompt_tokens": null, "completion_tokens": null, "request_ms": null,
        "outcome": "patch_proposed", "verdict": "PASS",
    });
    let zero = with_usage(base, &[tier_zero_usage(1, None)]);
    assert!(is_tier_zero(&zero));
    let model = json!({"tier": "local", "model": "m", "usage": {"input_tokens": 7, "output_tokens": 1, "cost_usd": null}});
    let requests = [zero, model];
    assert_eq!(tier_zero_attempts(&requests), 1);
    assert_eq!(totals_by_tier(&requests)["local"]["requests"], 1);
    assert_eq!(totals_by_tier(&requests)["local"]["input_tokens"], 7);
}

#[test]
fn nothing_metered_totals_zero_not_negative_zero() {
    let record = json!({"tier": "sonnet", "model": "m", "usage": {"input_tokens": 1, "output_tokens": 1, "cost_usd": null}});
    let totals = totals_by_tier(&[record]);
    assert_eq!(totals["sonnet"]["cost_usd"].to_string(), "0.0");
    assert!(!totals.to_string().contains("-0"));
}
