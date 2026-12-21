//! The Rust ports against the corpus PHP generated.
//!
//! `resources/parity/gate/expected.json` is written by `php scripts/parity/gate.php --write`
//! from `cases.json`, with the real `DigestTaskFiles`, `RecordProjectDecision`,
//! `NeedsYou\Decisions` and `RecordRedBaseline`. Every case must match PHP's bytes, except a
//! case marked `"rust": "unsupported"`, which Rust must refuse instead of answering.

use std::collections::BTreeMap;
use std::path::PathBuf;

use molly_gate::choice::php_line;
use molly_gate::digest::files_digest;
use molly_gate::php_json::php_json;
use molly_gate::project::render;
use molly_gate::red::{WorkspaceProbe, classify};
use molly_redaction::{Redactor, WorkspaceEnv};
use serde_json::{Value, json};

fn corpus() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/parity/gate/expected.json");
    serde_json::from_slice(&std::fs::read(path).expect("expected.json is readable"))
        .expect("expected.json is JSON")
}

fn cases<'a>(corpus: &'a Value, section: &str) -> &'a Vec<Value> {
    let list = corpus[section].as_array().expect("a section is a list");
    assert!(!list.is_empty(), "{section} has cases");
    list
}

#[test]
fn files_digest_matches_digest_task_files_of() {
    let corpus = corpus();
    for case in cases(&corpus, "digest") {
        let hashes: BTreeMap<String, Option<String>> = case["hashes"]
            .as_object()
            .map(|map| {
                map.iter()
                    .map(|(path, hash)| (path.clone(), hash.as_str().map(str::to_owned)))
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(
            files_digest(&hashes),
            case["expected"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn project_decisions_match_record_project_decision() {
    let corpus = corpus();
    for case in cases(&corpus, "decision") {
        let name = case["name"].as_str().unwrap();
        let date = &case["now"].as_str().unwrap()[..10];
        let result = render(
            case["title"].as_str().unwrap(),
            case["body"].as_str().unwrap(),
            case["task"].as_str(),
            date,
        );
        if case["rust"] == "unsupported" {
            assert!(result.is_err(), "{name}: Rust must refuse");
            continue;
        }
        let actual = match result {
            Ok((file, title, markdown)) => {
                json!({"file": file, "title": title, "markdown": markdown})
            }
            Err(error) => json!({"error": error.0.split(':').next().unwrap()}),
        };
        assert_eq!(
            php_json(&actual),
            case["expected"].as_str().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn choice_lines_match_needs_you_decisions() {
    let corpus = corpus();
    // The corpus was generated with an empty environment, so only token shapes are redacted.
    let redactor = Redactor::new(&[], &WorkspaceEnv::Absent);
    for case in cases(&corpus, "choice") {
        let line = php_line(
            case["item"].as_str().unwrap(),
            case["choice"].as_str().unwrap(),
            case["note"].as_str(),
            case["at"].as_i64().unwrap(),
            &redactor,
        );
        assert_eq!(line, case["expected"].as_str().unwrap(), "{}", case["name"]);
    }
}

#[test]
fn classify_matches_record_red_baseline() {
    let corpus = corpus();
    for case in cases(&corpus, "classify") {
        let name = case["name"].as_str().unwrap();
        let root =
            std::env::temp_dir().join(format!("molly-gate-parity-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for (path, contents) in case["files"].as_object().into_iter().flatten() {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, contents.as_str().unwrap()).unwrap();
        }
        let test_path = case["test_path"].as_str().unwrap();
        let probe = WorkspaceProbe::new(&root, test_path);
        let actual = php_json(&classify(&case["verification"], &probe));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(actual, case["expected"].as_str().unwrap(), "{name}");
    }
}
