//! `molly-core call` and `molly-core capabilities` against the JSON schemas in
//! `resources/contracts/molly-core/` and the shared line-classifier corpus.

use std::io::Write;
use std::path::{Path, PathBuf};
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
    // The gate folder `run` reads, as a real path, for Merry to compare with the one it audits.
    let gate_home = molly_gate::gate::this_users_gate_home().expect("the account's home");
    assert_eq!(document["gate_home"], gate_home.to_string_lossy().as_ref());
    assert!(
        gate_home.ends_with(".molly/gate"),
        "{}",
        gate_home.display()
    );
    assert_eq!(document["capabilities"][0]["id"], "clever.line-count");

    let corpus = std::fs::read(root().join("resources/parity/line-classifier/expected.json"))
        .expect("corpus is readable");
    let digest = sha2_hex(&corpus);

    assert_eq!(document["capabilities"][0]["corpus_sha256"], digest);
}

/// A binary that ignores `MOLLY_PROVIDERS` has no such key, so a caller can tell them apart.
#[test]
fn the_probe_says_that_run_obeys_the_provider_list() {
    let probe: Value =
        serde_json::from_slice(&run(&["capabilities", "--json"], b"").stdout).expect("JSON");
    assert_eq!(probe["provider_allow_list"], 1);
    assert_eq!(probe["loop_records"], 1);
    assert_eq!(probe["loop_run"], 1);
    assert_eq!(probe["shared_task"], 1);
}

/// Merry starts a message turn only when the probe says `message_turn` 1. `turn` is not built,
/// so the probe says 0 with the reason, and `molly-core turn` refuses whatever it is given.
#[test]
fn message_turns_are_unsupported_by_name() {
    let probe: Value =
        serde_json::from_slice(&run(&["capabilities", "--json"], b"").stdout).expect("JSON");
    assert_eq!(probe["message_turn"], 0);
    assert_eq!(probe["unsupported"]["message_turn"], "turn_not_built");

    let turn = run(
        &[
            "turn",
            "--request",
            "/nonexistent/request.json",
            "--out",
            "/nonexistent/out",
        ],
        b"",
    );
    assert_eq!(turn.status.code(), Some(2));
    let stop: Value = serde_json::from_slice(&turn.stdout).expect("a JSON summary");
    assert_eq!(
        (stop["stop"].as_str(), stop["reason"].as_str()),
        (Some("refused"), Some("turn_not_built"))
    );
    assert!(!Path::new("/nonexistent/out").exists());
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
    assert!(
        !result.to_string().contains("tarpit.f"),
        "the caller's capability id is not echoed: {result}"
    );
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

fn redact_request(
    mode: &str,
    value: &Value,
    environment: &Value,
    workspace: Option<&str>,
) -> Value {
    json!({
        "contract": "molly-core/1",
        "capability": "redaction.redact",
        "input": {"mode": mode, "value": value, "environment": environment, "workspace": workspace},
    })
}

#[test]
fn capabilities_name_the_redaction_corpus_digest() {
    let output = run(&["capabilities", "--json"], b"");
    let document: Value = serde_json::from_slice(&output.stdout).expect("capabilities is JSON");
    let entry = document["capabilities"]
        .as_array()
        .expect("capabilities is a list")
        .iter()
        .find(|entry| entry["id"] == "redaction.redact")
        .expect("redaction.redact is served");
    let corpus = std::fs::read(root().join("resources/parity/redaction/expected.json"))
        .expect("corpus is readable");

    assert_eq!(entry["corpus_sha256"], sha2_hex(&corpus));
}

#[test]
fn every_redaction_case_matches_php_through_the_contract() {
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(root().join("resources/parity/redaction/expected.json"))
            .expect("corpus is readable"),
    )
    .expect("corpus is JSON");
    let request_schema = schema("request.schema.json");

    for case in manifest["cases"].as_array().expect("cases is a list") {
        let name = case["name"].as_str().expect("name is a string");
        let workspace = (!case["workspace"].is_null()).then(|| {
            let path = std::env::temp_dir()
                .join(format!("molly-core-redact-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("workspace is created");
            let text = case["workspace"]["content"].as_str().unwrap_or_default();
            // "encoding": "latin1" writes each character up to U+00FF as that one byte.
            let content: Vec<u8> = if case["workspace"]["encoding"] == "latin1" {
                text.chars()
                    .map(|c| u8::try_from(u32::from(c)).expect("a latin1 character"))
                    .collect()
            } else {
                text.as_bytes().to_vec()
            };

            match case["workspace"]["kind"].as_str().expect("kind") {
                "file" => std::fs::write(path.join(".env"), &content).expect("env is written"),
                "directory" => std::fs::create_dir(path.join(".env")).expect("env dir"),
                "symlink" => {
                    std::fs::write(path.join("target.env"), &content).expect("target");
                    std::os::unix::fs::symlink(path.join("target.env"), path.join(".env"))
                        .expect("symlink");
                }
                _ => {}
            }

            path
        });

        let environment: Vec<Value> = ["process", "env", "server"]
            .iter()
            .flat_map(|field| case[*field].as_array().expect("pairs").iter())
            .map(|pair| json!({"name": pair[0], "value": pair[1]}))
            .collect();
        let request = redact_request(
            case["mode"].as_str().expect("mode"),
            &case["input"],
            &Value::Array(environment),
            workspace.as_ref().and_then(|path| path.to_str()),
        );
        let (code, result) = call(&request);

        if let Some(path) = &workspace {
            let _ = std::fs::remove_dir_all(path);
        }

        assert!(
            request_schema.is_valid(&request),
            "{name}: request breaks the schema"
        );
        assert_valid_result(&result);

        if case["rust"] == "unsupported" {
            assert_eq!(code, Some(3), "{name}");
            assert_eq!(result["status"], "unsupported", "{name}");
            assert_eq!(result["error"]["code"], "dotenv_unsupported", "{name}");
            assert_eq!(result["output"], Value::Null, "{name}");
        } else {
            assert_eq!(code, Some(0), "{name}: {result}");
            // A "superset" case deliberately redacts more than the PHP that made the corpus.
            let wanted = case.get("rust_expected").unwrap_or(&case["expected"]);
            assert_eq!(
                result["output"]["value"].to_string(),
                wanted.to_string(),
                "{name}"
            );
        }
    }
}

#[test]
fn bad_redaction_inputs_are_errors() {
    let validator = schema("request.schema.json");
    let pairs = json!([{"name": "A_KEY", "value": "abcdefgh1234"}]);
    let bad = [
        redact_request("shout", &json!("x"), &pairs, None),
        redact_request("text", &json!(["not a string"]), &pairs, None),
        redact_request("text", &json!("x"), &json!("not a list"), None),
        redact_request("text", &json!("x"), &json!([{"name": "A_KEY"}]), None),
        json!({"contract": "molly-core/1", "capability": "redaction.redact", "input": {"mode": "text", "environment": []}}),
        json!({"contract": "molly-core/1", "capability": "redaction.redact", "input": {"mode": "text", "value": "x", "environment": [], "extra": 1}}),
    ];

    for request in &bad {
        let (code, result) = call(request);

        assert!(!validator.is_valid(request), "schema accepts {request}");
        assert_valid_result(&result);
        assert_eq!(code, Some(1), "{request}");
        assert_eq!(result["error"]["code"], "input_invalid", "{request}");
    }
}
