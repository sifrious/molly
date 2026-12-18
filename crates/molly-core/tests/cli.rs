//! `molly-core clever line-count` prints what PHP's `json_encode(LineClassifier::count())`
//! prints, for every case in the shared parity corpus.

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/parity/line-classifier")
}

fn molly_core() -> Command {
    Command::new(env!("CARGO_BIN_EXE_molly-core"))
}

#[test]
fn line_count_prints_php_json_for_every_case() {
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(corpus_dir().join("expected.json")).expect("expected.json is readable"),
    )
    .expect("expected.json is valid JSON");

    for case in manifest["cases"].as_array().expect("cases is a list") {
        let file = case["file"].as_str().expect("file is a string");
        let profile = case["profile"].as_str().expect("profile is a string");
        let output = molly_core()
            .args(["clever", "line-count", "--profile", profile])
            .arg(corpus_dir().join(file))
            .output()
            .expect("molly-core runs");
        let e = &case["expected"];
        let php = format!(
            "{{\"code\":{},\"comment\":{},\"blank\":{}}}\n",
            e["code"], e["comment"], e["blank"]
        );

        assert!(output.status.success(), "{file}: exit {}", output.status);
        assert_eq!(String::from_utf8_lossy(&output.stdout), php, "{file}");
    }
}

#[test]
fn unknown_command_exits_with_usage() {
    let output = molly_core().arg("nope").output().expect("molly-core runs");

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Usage:"));
}

#[test]
fn missing_file_is_an_error_not_zero_counts() {
    let output = molly_core()
        .args([
            "clever",
            "line-count",
            "--profile",
            "php",
            "/nonexistent/molly.php",
        ])
        .output()
        .expect("molly-core runs");

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

/// A value can be a URL with a password. The message names the flag, not what it was given.
#[test]
fn a_flag_with_an_equals_sign_is_named_without_its_value() {
    let flag = "--ollama=http://somebody:swordfish@models.example";
    for (args, message) in [
        (vec!["run", flag, "--demo"], "--ollama needs a value."),
        (vec!["run", flag, "next"], "Unexpected flag --ollama."),
        (vec!["serve", "--adress", "1"], "Unexpected flag --adress."),
        (vec!["serve", "--port"], "--port needs a value."),
    ] {
        let output = molly_core().args(&args).output().expect("molly-core");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert_eq!(stderr.lines().next(), Some(message));
        assert!(!stderr.contains("swordfish"), "{stderr}");
        assert!(!stderr.contains("somebody"), "{stderr}");
    }
}
