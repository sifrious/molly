//! The Rust line classifier against the corpus PHP's `LineClassifier` generated.
//!
//! `resources/parity/line-classifier/expected.json` is written by
//! `php scripts/parity/line-classifier.php --write`. Pest checks the PHP class
//! against the same file in `tests/Unit/LineClassifierParityTest.php`.

use std::path::PathBuf;

use molly_complexity::{LineCounts, count_lines};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_dir() -> PathBuf {
    repo_root().join("resources/parity/line-classifier")
}

fn manifest() -> Value {
    let path = corpus_dir().join("expected.json");
    let bytes = std::fs::read(&path).expect("expected.json is readable");

    serde_json::from_slice(&bytes).expect("expected.json is valid JSON")
}

fn expected(case: &Value) -> LineCounts {
    let field = |name: &str| {
        case["expected"][name]
            .as_u64()
            .expect("count is an integer")
    };

    LineCounts {
        code: field("code"),
        comment: field("comment"),
        blank: field("blank"),
    }
}

#[test]
fn corpus_was_generated_from_the_current_php_class() {
    let source = std::fs::read(repo_root().join("src/Complexity/Support/LineClassifier.php"))
        .expect("the PHP class is readable");
    let digest = format!("{:x}", Sha256::digest(&source));

    assert_eq!(
        manifest()["source_sha256"].as_str(),
        Some(digest.as_str()),
        "LineClassifier.php changed. Run: php scripts/parity/line-classifier.php --write"
    );
}

#[test]
fn every_case_matches_php() {
    let manifest = manifest();
    let cases = manifest["cases"].as_array().expect("cases is a list");
    let mut mismatches = Vec::new();

    assert!(cases.len() >= 25, "the corpus lost cases");

    for case in cases {
        let file = case["file"].as_str().expect("file is a string");
        let profile = case["profile"].as_str().expect("profile is a string");
        let contents = std::fs::read(corpus_dir().join(file)).expect("case file is readable");
        let rust = count_lines(&contents, profile);
        let php = expected(case);

        if rust != php {
            mismatches.push(format!("{file}: php {php:?}, rust {rust:?}"));
        }
    }

    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn every_case_file_is_in_the_manifest() {
    let manifest = manifest();
    let listed = manifest["cases"].as_array().expect("cases is a list").len();
    let on_disk = std::fs::read_dir(corpus_dir().join("cases"))
        .expect("cases directory is readable")
        .filter(|entry| {
            entry
                .as_ref()
                .is_ok_and(|entry| entry.path().extension().is_some_and(|ext| ext == "txt"))
        })
        .count();

    assert_eq!(
        listed, on_disk,
        "Run: php scripts/parity/line-classifier.php --write"
    );
}
