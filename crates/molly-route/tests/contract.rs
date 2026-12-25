//! Contract test: the wave 0 route fixtures are reproduced from their hand-off, the routing
//! config and the recorded attempts, and every invalid fixture is rejected.
//!
//! Since contracts revision 3 (route 1.1) every route fixture pairs with a hand-off of its own,
//! carries the real SHA-256 of that hand-off and of `routing-config/parity.json`, and follows
//! the `sensitive_matches` precedence, so every paired fixture is compared byte for byte except
//! the `full` fixture's hand-written `reason`.

use std::path::{Path, PathBuf};

use jsonschema::Validator;
use molly_route::{Attempts, Baseline, Request, route, sha256_hex};
use serde_json::{Value, json};

fn wave0() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/wave0")
}

fn read(relative: &str) -> Vec<u8> {
    std::fs::read(wave0().join(relative)).unwrap_or_else(|e| panic!("{relative}: {e}"))
}

fn json_of(relative: &str) -> Value {
    serde_json::from_slice(&read(relative)).unwrap_or_else(|e| panic!("{relative}: {e}"))
}

fn files(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(wave0().join(dir))
        .unwrap()
        .map(|e| format!("{dir}/{}", e.unwrap().file_name().to_string_lossy()))
        .collect();
    names.sort();
    names
}

/// A schema with `common.schema.json` folded in, so one validator resolves every `$ref`.
fn validator(schema: &str) -> Validator {
    let mut schema_value = json_of(&format!("schemas/{schema}.schema.json"));
    let common = json_of("schemas/common.schema.json");
    let mut defs = schema_value["$defs"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    defs.extend(common["$defs"].as_object().unwrap().clone());
    schema_value["$defs"] = Value::Object(defs);
    let text = serde_json::to_string(&schema_value)
        .unwrap()
        .replace("common.schema.json#/$defs/", "#/$defs/");
    jsonschema::validator_for(&serde_json::from_str(&text).unwrap()).expect("schema compiles")
}

fn request(handoff: &[u8], config: &[u8], fixture: &Value) -> Value {
    let baseline: Baseline =
        serde_json::from_value(fixture["inputs"]["tarpit_baseline"].clone()).unwrap();
    let attempts: Attempts = serde_json::from_value(fixture["attempt"].clone()).unwrap();
    route(&Request {
        handoff_bytes: handoff,
        config_bytes: config,
        baseline,
        attempts,
        routed_at: Some(fixture["routed_at"].as_str().unwrap().to_string()),
        current_files: None,
    })
    .expect("route")
}

#[test]
fn every_route_fixture_is_valid_and_every_invalid_one_is_rejected() {
    let validator = validator("route");
    for name in files("fixtures/route") {
        let errors: Vec<String> = validator
            .iter_errors(&json_of(&name))
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
    let invalid = files("invalid/route");
    assert!(invalid.len() >= 2);
    for name in invalid {
        assert!(
            !validator.is_valid(&json_of(&name)),
            "{name} must be rejected"
        );
    }
}

#[test]
fn fixtures_with_a_paired_handoff_are_reproduced_exactly() {
    let config = read("fixtures/routing-config/parity.json");
    for name in [
        "minimal",
        "parity",
        "five-files",
        "refused-missing-baseline",
    ] {
        let route_fixture = format!("fixtures/route/{name}.json");
        let expected = json_of(&route_fixture);
        let handoff = read(&format!("fixtures/handoff/{name}.json"));
        let produced = request(&handoff, &config, &expected);
        assert_eq!(produced["handoff_sha256"], sha256_hex(&handoff));
        assert_eq!(produced["routing_config_sha256"], sha256_hex(&config));
        assert_eq!(produced, expected, "{route_fixture}");
        // Key order is the schema's, so a diff of two route files reads top to bottom.
        assert_eq!(
            serde_json::to_string(&produced).unwrap(),
            serde_json::to_string(&expected).unwrap(),
            "{route_fixture} key order"
        );
        assert!(validator("route").is_valid(&produced), "{route_fixture}");
    }
}

#[test]
fn a_stale_baseline_counts_as_missing() {
    let config = read("fixtures/routing-config/parity.json");
    let expected = json_of("fixtures/route/minimal.json");
    let handoff = read("fixtures/handoff/minimal.json");
    let files: Vec<molly_route::FileHash> =
        serde_json::from_value(expected["inputs"]["tarpit_baseline"]["files"].clone()).unwrap();
    let run = |baseline: Value, current: Option<Vec<molly_route::FileHash>>| {
        route(&Request {
            handoff_bytes: &handoff,
            config_bytes: &config,
            baseline: serde_json::from_value(baseline).unwrap(),
            attempts: Attempts::first(),
            routed_at: Some("2026-12-21T19:02:00Z".into()),
            current_files: current,
        })
        .unwrap()
    };
    let fresh = expected["inputs"]["tarpit_baseline"].clone();
    assert_eq!(
        run(fresh.clone(), Some(files.clone()))["decision"]["status"],
        "routed"
    );

    let mut other_handoff = fresh.clone();
    other_handoff["handoff_sha256"] = json!(sha256_hex(b"another hand-off"));
    let produced = run(other_handoff, None);
    assert_eq!(produced["decision"]["code"], "missing_field");
    assert_eq!(
        produced["decision"]["missing"],
        json!(["inputs.tarpit_baseline.handoff_sha256"])
    );
    assert_eq!(produced["inputs"]["tarpit_baseline"]["status"], "missing");

    let mut changed = files.clone();
    changed[0].sha256 = sha256_hex(b"edited since the baseline");
    let produced = run(fresh.clone(), Some(changed));
    assert_eq!(
        produced["decision"]["missing"],
        json!(["inputs.tarpit_baseline.files"])
    );

    let mut fewer = fresh.clone();
    fewer["files"].as_array_mut().unwrap().pop();
    assert_eq!(
        run(fewer, None)["decision"]["missing"],
        json!(["inputs.tarpit_baseline.files"])
    );

    // A caller that reads the files now (the run loop) needs a baseline that names them.
    let mut old = fresh.clone();
    old.as_object_mut().unwrap().remove("handoff_sha256");
    old.as_object_mut().unwrap().remove("files");
    assert_eq!(run(old.clone(), None)["decision"]["status"], "routed");
    assert_eq!(
        run(old, Some(files))["decision"]["missing"],
        json!(["inputs.tarpit_baseline.handoff_sha256"])
    );
}

#[test]
fn the_full_fixture_matches_the_same_rules_in_the_same_order() {
    let config = read("fixtures/routing-config/parity.json");
    let expected = json_of("fixtures/route/full.json");
    let produced = request(&read("fixtures/handoff/full.json"), &config, &expected);
    for key in [
        "status",
        "tier",
        "provider",
        "model",
        "rule",
        "rules_matched",
    ] {
        assert_eq!(
            produced["decision"][key], expected["decision"][key],
            "decision.{key}"
        );
    }
    for key in [
        "verdict",
        "change_kind",
        "authorized_files",
        "mapping_confirmed_by",
        "one_to_one",
        "web_diff_lines",
        "sensitive_areas",
        "pinned_tier",
        "same_fingerprint_count",
        "fails_by_tier",
        "tarpit_baseline",
        "sensitive_matches",
    ] {
        assert_eq!(
            produced["inputs"][key], expected["inputs"][key],
            "inputs.{key}"
        );
    }
    assert!(validator("route").is_valid(&produced));
}

#[test]
fn every_routing_config_fixture_parses_and_every_invalid_one_is_rejected() {
    for name in files("fixtures/routing-config") {
        let text = String::from_utf8(read(&name)).unwrap();
        molly_route::Config::parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let invalid = files("invalid/routing-config");
    assert!(invalid.len() >= 2);
    for name in invalid {
        let text = String::from_utf8(read(&name)).unwrap();
        assert!(
            molly_route::Config::parse(&text).is_err(),
            "{name} must be rejected"
        );
    }
}

#[test]
fn every_handoff_fixture_is_read_and_every_invalid_one_refuses() {
    let config = read("fixtures/routing-config/parity.json");
    let clean =
        json!({"status": "clean", "receipt_sha256": sha256_hex(b"receipt"), "accidental": []});
    let baseline: Baseline = serde_json::from_value(clean).unwrap();
    let run = |name: &str| {
        route(&Request {
            handoff_bytes: &read(name),
            config_bytes: &config,
            baseline: baseline.clone(),
            attempts: Attempts::first(),
            routed_at: Some("2026-12-21T19:02:00Z".into()),
            current_files: None,
        })
        .unwrap()
    };
    for name in files("fixtures/handoff") {
        let produced = run(&name);
        assert_eq!(
            produced["decision"]["status"], "routed",
            "{name}: {produced}"
        );
        assert!(validator("route").is_valid(&produced), "{name}: {produced}");
    }
    let invalid = files("invalid/handoff");
    assert!(invalid.len() >= 2);
    for name in invalid {
        let produced = run(&name);
        assert_eq!(produced["decision"]["status"], "refused", "{name}");
        assert_eq!(produced["decision"]["code"], "missing_field", "{name}");
        assert!(
            !produced["decision"]["missing"]
                .as_array()
                .unwrap()
                .is_empty(),
            "{name}"
        );
        assert!(validator("route").is_valid(&produced), "{name}");
    }
}
