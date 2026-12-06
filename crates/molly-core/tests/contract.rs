//! `molly-core call` and `molly-core capabilities` against the JSON schemas in
//! `resources/contracts/molly-core/` and the shared line-classifier corpus.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jsonschema::Validator;
use serde_json::{Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn schema(name: &str) -> Validator {
    let path = root().join("resources/contracts/molly-core").join(name);
    let schema: Value = serde_json::from_slice(&std::fs::read(path).expect("schema is readable"))
        .expect("schema is valid JSON");

    jsonschema::validator_for(&schema).expect("schema compiles")
}

fn run(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("molly-core starts");

    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(stdin)
        .expect("stdin accepts the request");

    child.wait_with_output().expect("molly-core finishes")
}

fn call(request: &Value) -> (Option<i32>, Value) {
    let output = run(&["call"], request.to_string().as_bytes());
    let result = serde_json::from_slice(&output.stdout).expect("stdout is one JSON result");

    (output.status.code(), result)
}

fn line_count_request(profile: &str, contents: &[u8]) -> Value {
    json!({
        "contract": "molly-core/1",
        "capability": "clever.line-count",
        "input": {"profile": profile, "contents_base64": STANDARD.encode(contents)},
    })
}

fn assert_valid_result(result: &Value) {
    let validator = schema("result.schema.json");

    assert!(
        validator.is_valid(result),
        "result breaks the schema: {result}"
    );
}

#[test]
fn capabilities_match_the_schema_and_name_the_corpus_digest() {
    let output = run(&["capabilities", "--json"], b"");
    let document: Value = serde_json::from_slice(&output.stdout).expect("capabilities is JSON");

    assert_eq!(output.status.code(), Some(0));
    assert!(schema("capabilities.schema.json").is_valid(&document));
    assert_eq!(document["capabilities"][0]["id"], "clever.line-count");

    let corpus = std::fs::read(root().join("resources/parity/line-classifier/expected.json"))
        .expect("corpus is readable");
    let digest = sha2_hex(&corpus);

    assert_eq!(document["capabilities"][0]["corpus_sha256"], digest);
}

fn sha2_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn every_corpus_case_matches_php_through_the_contract() {
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(root().join("resources/parity/line-classifier/expected.json"))
            .expect("corpus is readable"),
    )
    .expect("corpus is JSON");
    let request_schema = schema("request.schema.json");

    for case in manifest["cases"].as_array().expect("cases is a list") {
        let file = case["file"].as_str().expect("file is a string");
        let contents = std::fs::read(root().join("resources/parity/line-classifier").join(file))
            .expect("case is readable");
        let request = line_count_request(case["profile"].as_str().expect("profile"), &contents);
        let (code, result) = call(&request);

        assert!(
            request_schema.is_valid(&request),
            "{file}: request breaks the schema"
        );
        assert_valid_result(&result);
        assert_eq!(code, Some(0), "{file}");
        assert_eq!(result["status"], "ok", "{file}");
        assert_eq!(result["output"], case["expected"], "{file}");
    }
}

#[test]
fn unknown_capability_is_unsupported_not_ok() {
    let (code, result) = call(&json!({
        "contract": "molly-core/1",
        "capability": "tarpit.f",
        "input": {},
    }));

    assert_valid_result(&result);
    assert_eq!(code, Some(3));
    assert_eq!(result["status"], "unsupported");
    assert_eq!(result["output"], Value::Null);
    assert_eq!(result["error"]["code"], "capability_unsupported");
}

#[test]
fn other_contract_versions_are_refused() {
    let (code, result) = call(&json!({
        "contract": "molly-core/2",
        "capability": "clever.line-count",
        "input": {"profile": "php", "contents_base64": ""},
    }));

    assert_valid_result(&result);
    assert_eq!(code, Some(1));
    assert_eq!(result["error"]["code"], "contract_mismatch");
}

#[test]
fn bad_requests_are_errors_with_no_counts() {
    let cases = [
        (b"not json".to_vec(), "request_invalid"),
        (b"[1]".to_vec(), "request_invalid"),
        (
            json!({"contract": "molly-core/1", "input": {}}).to_string().into_bytes(),
            "request_invalid",
        ),
        (
            json!({"contract": "molly-core/1", "capability": "clever.line-count", "input": {"profile": "php"}})
                .to_string()
                .into_bytes(),
            "input_invalid",
        ),
        (
            json!({"contract": "molly-core/1", "capability": "clever.line-count", "input": {"profile": "php", "contents_base64": "!!!"}})
                .to_string()
                .into_bytes(),
            "input_invalid",
        ),
        (
            json!({"contract": "molly-core/1", "capability": "clever.line-count", "input": {"profile": "php", "contents_base64": "", "extra": 1}})
                .to_string()
                .into_bytes(),
            "input_invalid",
        ),
    ];

    for (request, code) in cases {
        let output = run(&["call"], &request);
        let result: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");

        assert_valid_result(&result);
        assert_eq!(output.status.code(), Some(1), "{code}");
        assert_eq!(result["status"], "error");
        assert_eq!(result["output"], Value::Null);
        assert_eq!(result["error"]["code"], code);
    }
}

#[test]
fn request_schema_rejects_what_the_binary_rejects() {
    let validator = schema("request.schema.json");

    assert!(
        !validator.is_valid(&json!({"contract": "molly-core/2", "capability": "x", "input": {}}))
    );
    assert!(!validator.is_valid(&json!({
        "contract": "molly-core/1",
        "capability": "clever.line-count",
        "input": {"profile": "php"},
    })));
    assert!(
        validator
            .is_valid(&json!({"contract": "molly-core/1", "capability": "tarpit.f", "input": {}}))
    );
}
