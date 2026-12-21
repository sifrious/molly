//! molly-gate against the frozen wave 0 contracts it produces or reads: exit 6 and its codes
//! (`exit-codes.json`), the `gate_refusal` document (`run-result.schema.json`), the
//! `test_lock` of a hand-off (`handoff.schema.json`) and the hand-off fixtures.

use std::path::{Path, PathBuf};

use jsonschema::{Retrieve, Uri, Validator};
use molly_gate::commands::lock_output;
use molly_gate::gate::{CODES, EXIT_GATE_REFUSED, Refusal, check_handoff};
use molly_gate::log::{GateHome, Record};
use serde_json::{Value, json};

fn contracts() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/wave0")
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("contract file is readable"))
        .expect("contract file is JSON")
}

/// Serves `.../schemas/<name>` from the local contracts folder; nothing goes to the network.
struct Local;

impl Retrieve for Local {
    fn retrieve(
        &self,
        uri: &Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let name = uri
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .split('#')
            .next()
            .unwrap_or_default()
            .to_owned();
        Ok(read(&contracts().join("schemas").join(name)))
    }
}

fn validator(schema: &Value) -> Validator {
    jsonschema::options()
        .with_retriever(Local)
        .build(schema)
        .expect("schema compiles")
}

fn schema_ref(file: &str, pointer: &str) -> Value {
    json!({"$ref": format!("https://github.com/sifrious/molly/contracts/wave0/schemas/{file}#{pointer}")})
}

#[test]
fn exit_six_and_its_codes_match_exit_codes_json() {
    let codes = read(&contracts().join("exit-codes.json"));
    let six = codes["codes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|code| code["code"] == json!(EXIT_GATE_REFUSED))
        .expect("exit-codes.json lists exit 6");
    assert_eq!(six["name"], "gate_refused");
    assert_eq!(six["owner"], "R5");
    assert_eq!(six["codes"], json!(CODES));

    let schema = read(&contracts().join("schemas/run-result.schema.json"));
    assert_eq!(
        schema["$defs"]["gate_refusal"]["properties"]["code"]["enum"],
        json!(CODES)
    );
}

#[test]
fn every_refusal_is_a_valid_run_result() {
    let schema = read(&contracts().join("schemas/run-result.schema.json"));
    let validator = validator(&schema);
    for code in CODES {
        let refusal = Refusal {
            code,
            message: format!("{code}: example"),
            command: "molly-gate audit".to_owned(),
        };
        let document = refusal.to_json();
        assert!(
            validator.is_valid(&document),
            "{code}: {:?}",
            validator
                .iter_errors(&document)
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
        );
        assert_eq!(refusal.merry_gap(), format!("molly_gate_refused:{code}"));
    }
}

#[test]
fn a_lock_record_is_a_valid_handoff_test_lock() {
    let parity = read(&contracts().join("fixtures/handoff/parity.json"));
    let fixture = &parity["test_lock"];
    let record = Record {
        seq: 1,
        id: "dec-000001-test_lock".to_owned(),
        at: "2026-12-21T18:55:00Z".to_owned(),
        at_ms: 1_798_397_700_000,
        kind: "test_lock".to_owned(),
        by: json!({"name": "Mary"}),
        body: json!({
            "task_id": parity["task"]["id"],
            "test_path": fixture["test_path"],
            "digest": fixture["digest"],
            "red_baseline": fixture["red_baseline"],
        }),
        sha256: "0".repeat(64),
    };
    let output = lock_output(&record);
    let validator = validator(&schema_ref("handoff.schema.json", "/properties/test_lock"));
    assert!(
        validator.is_valid(&output),
        "{:?}",
        validator
            .iter_errors(&output)
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
    );
    // Field for field the fixture's lock, apart from the decision id the log assigns.
    let mut expected = fixture.clone();
    expected["decision_id"] = json!("dec-000001-test_lock");
    assert_eq!(output, expected);
}

#[test]
fn hand_off_fixtures_carry_locks_no_person_recorded_here() {
    // The wave 0 fixtures name decisions (dec-0412-lock, ...) that are not in this empty log.
    // A hand-off cannot bring its own lock: each one is refused with TEST_NOT_LOCKED.
    let root = std::env::temp_dir().join(format!("molly-gate-contract-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let home = GateHome::at(root.join("gate"));
    let task_file = root.join("task.json");
    for name in ["minimal", "full", "parity"] {
        let mut handoff = read(&contracts().join(format!("fixtures/handoff/{name}.json")));
        // The fixtures name an absolute Merry worktree; point it at a folder of this test.
        handoff["task"]["repo"] = json!("repo");
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let refusal = check_handoff(&home, &handoff, &task_file).unwrap_err();
        assert_eq!(
            refusal.code, "TEST_NOT_LOCKED",
            "{name}: {}",
            refusal.message
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}
