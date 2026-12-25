//! The Rust check F analyzer against PHP's `StructureEvidence::compare()` (PR #158, at PR #159's
//! head) on `resources/parity/tarpit-structure`. The corpus is written by
//! `php scripts/parity/tarpit-structure.php --reference=<export> --write`.
//!
//! `duration_ms` and `metrics.analyzer.php` are not measurements; the corpus fixes them and so
//! does this test. Every other byte of the result must match, with two stated gaps, because the
//! Rust analyzer has PHP's scanner but not its grammar (docs/rust/wave1/decisions/r4.md):
//!
//! - A file PHP rejects with `syntax error, …` where the Rust analyzer also refuses it (end of
//!   file inside a string, command or heredoc; string content outside a string; a walker
//!   failure) may carry a different reason, or be unsupported rather than malformed.
//! - A grammar error with balanced brackets and closed strings (`$a = ;`) is **measured** in
//!   Rust and malformed in PHP. The `known-gap-*` cases pin that gap: this test fails when it
//!   closes, so the corpus can be updated.
use std::fs;
use std::path::{Path, PathBuf};

use molly_complexity::structure::{Snapshot, compare};
use serde_json::Value;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/parity/tarpit-structure")
}

fn side(directory: &Path, snapshot: &mut Snapshot) {
    fn walk(base: &Path, directory: &Path, files: &mut Vec<(String, Vec<u8>)>) {
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, files);
            } else {
                let relative = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .strip_suffix(".case")
                    .expect("case files end in .case")
                    .to_owned();
                files.push((relative, fs::read(&path).unwrap()));
            }
        }
    }
    let mut files = Vec::new();
    walk(directory, directory, &mut files);
    for (path, bytes) in files {
        snapshot.insert(path, Some(bytes));
    }
}

pub fn case(name: &str) -> (Snapshot, Snapshot) {
    let directory = root().join("cases").join(name);
    let (mut before, mut after) = (Snapshot::new(), Snapshot::new());
    side(&directory.join("before"), &mut before);
    side(&directory.join("after"), &mut after);
    let paths: Vec<String> = before.keys().chain(after.keys()).cloned().collect();
    for path in paths {
        before.entry(path.clone()).or_insert(None);
        after.entry(path).or_insert(None);
    }
    (before, after)
}

#[test]
fn check_f_matches_php_on_every_case() {
    let expected: Value =
        serde_json::from_str(&fs::read_to_string(root().join("expected.json")).unwrap()).unwrap();
    assert_eq!(
        expected["reference_commit"],
        "1dffd255aa5f819f2a7849c5e1acb73affa495a9"
    );
    let cases = expected["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);

    let mut mismatches = Vec::new();
    for want in cases {
        let name = want["name"].as_str().unwrap();
        let (before, after) = case(name);
        let mut result = compare(&before, &after);
        result.duration_ms = 0;
        if name.starts_with("known-gap-") {
            let file = &result.to_value()["metrics"]["files"][0]["after"];
            assert_eq!(
                want["result"]["metrics"]["files"][0]["after"]["status"],
                "malformed"
            );
            assert_eq!(
                file["status"], "measured",
                "{name}: the gap closed; update the corpus"
            );
            continue;
        }
        let mut got = result.to_value();
        if got["metrics"]["analyzer"]["php"].is_string() {
            got["metrics"]["analyzer"]["php"] = Value::String("<php>".into());
        }
        let mut want_result = want["result"].clone();
        forgive_grammar_errors(&mut want_result, &mut got);
        if got != want_result {
            mismatches.push(format!(
                "{name}:\n  php:  {}\n  rust: {}",
                want["result"], got
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "differs from PHP:\n{}",
        mismatches.join("\n")
    );
}

/// Where PHP's grammar rejected a file, keep only that both sides refused to measure it.
fn forgive_grammar_errors(want: &mut Value, got: &mut Value) {
    let Some(files) = want["metrics"]["files"].as_array_mut() else {
        return;
    };
    for (index, file) in files.iter_mut().enumerate() {
        for side in ["before", "after"] {
            let grammar = file[side]["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains(": syntax error, "));
            let ours = &mut got["metrics"]["files"][index][side];
            let refused = matches!(ours["status"].as_str(), Some("malformed" | "unsupported"));
            if grammar && refused {
                ours["status"] = file[side]["status"].clone();
                ours["reason"] = file[side]["reason"].clone();
            }
        }
    }
}
