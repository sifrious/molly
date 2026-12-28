//! What `molly-core verify` keeps of the output of a command. Only the last 4,000 bytes
//! are kept, so a secret can lie across the cut. No piece of it may stay.

mod support;

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use molly_run::materialize;
use molly_verify::{scratch_dir, sha256_hex};
use serde_json::{Value, json};
use support::secrets::{PASSWORD_VARIABLE, assert_no_piece, password, token};

/// How much of an output is kept.
const KEPT: usize = 4000;
const DIFF: &str =
    "diff --git a/note.txt b/note.txt\n--- a/note.txt\n+++ b/note.txt\n@@ -1 +1 @@\n-old\n+new\n";

/// Text of exactly `length` bytes.
fn filler(length: usize) -> String {
    "a line of output\n"
        .repeat(length / 17 + 1)
        .split_off(17 - length % 17)
}

/// `secret` with the first of the kept bytes in its middle.
fn across_the_cut(secret: &str) -> String {
    let after = filler(KEPT - secret.len() / 2);
    format!("{}{secret}{after}", filler(6000))
}

/// The verifier's record of a command that prints `stdout` and `stderr`. Its process has
/// the variables of `environment`.
fn record(environment: &[(&str, String)], stdout: &str, stderr: &str) -> Value {
    // Two tests can start within the same microsecond, and the clock is all that tells their
    // directories apart.
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let root = scratch_dir(&format!("verify-output-{made}"));
    let source = root.join("source");
    std::fs::create_dir_all(&source).expect("mkdir");
    let write = |path: &Path, text: &str| std::fs::write(path, text).expect("write");
    write(&source.join("out.txt"), stdout);
    write(&source.join("err.txt"), stderr);
    write(&source.join("note.txt"), "old\n");
    write(&root.join("candidate.diff"), DIFF);
    let print = json!({"cmd": ["sh", "-c", "cat out.txt; cat err.txt >&2"], "timeout_s": 60});
    let task = json!({"id": "t", "authorized_files": ["note.txt"], "protected": [], "verification": [print]});
    write(&root.join("task.json"), &task.to_string());
    let base = materialize(&source, &root.join("trusted")).expect("base");

    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(["verify", "--base", &base, "--candidate-base", &base])
        .arg("--repo")
        .arg(root.join("trusted"))
        .arg("--task")
        .arg(root.join("task.json"))
        .arg("--diff")
        .arg(root.join("candidate.diff"))
        .arg("--out")
        .arg(root.join("out"))
        .env("MOLLY_HOME", root.join("molly-home"))
        .envs(environment.iter().cloned())
        .output()
        .expect("molly-core verify");
    let stored = std::fs::read(root.join("out/verdict.json")).expect("verdict.json");
    let _ = std::fs::remove_dir_all(&root);
    let verdict: Value = serde_json::from_slice(&stored).expect("json");
    let printed: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(printed, verdict);
    assert_eq!(verdict["commands"][0]["exit_code"], 0, "{verdict}");
    verdict["commands"][0].clone()
}

fn tail<'a>(record: &'a Value, stream: &str) -> &'a str {
    record[format!("{stream}_tail")].as_str().expect("tail")
}

#[test]
fn a_token_across_the_cut_leaves_no_piece_in_either_stream() {
    let printed = across_the_cut(&token());
    let record = record(&[], &printed, &printed);
    assert_no_piece(&record.to_string(), &token());
    for stream in ["stdout", "stderr"] {
        assert!(tail(&record, stream).ends_with("a line of output\n"));
        assert!(tail(&record, stream).len() <= KEPT);
        assert_eq!(
            record[format!("{stream}_sha256")],
            sha256_hex(printed.as_bytes()),
            "the digest is of what the command printed"
        );
    }
}

#[test]
fn the_value_of_a_variable_with_a_secret_name_leaves_no_piece() {
    let printed = across_the_cut(&password());
    let environment = [(PASSWORD_VARIABLE, password())];
    let record = record(&environment, &printed, &printed);
    assert_no_piece(&record.to_string(), &password());
}

#[test]
fn a_token_under_an_ordinary_name_leaves_no_piece() {
    let printed = across_the_cut(&token());
    let record = record(&[("BUILD_ID", token())], &printed, &printed);
    assert_no_piece(&record.to_string(), &token());
}

#[test]
fn a_secret_at_the_very_end_is_replaced() {
    let printed = format!("{}{}", filler(6000), token());
    let record = record(&[], &printed, &token());
    assert_no_piece(&record.to_string(), &token());
    assert!(tail(&record, "stdout").ends_with("a line of output\n[redacted:github_token]"));
    assert_eq!(tail(&record, "stderr"), "[redacted:github_token]");
}

#[test]
fn a_short_output_is_kept_whole() {
    let printed = format!("first é\n{}\nlast\n", token());
    let record = record(&[], &printed, "");
    assert_eq!(
        tail(&record, "stdout"),
        "first é\n[redacted:github_token]\nlast\n"
    );
    assert_eq!(tail(&record, "stderr"), "");
}

/// 4,000 bytes are kept, so an output of exactly that size is whole, and one more byte
/// takes the first byte away.
#[test]
fn the_last_4000_bytes_are_kept() {
    let record = record(&[], &filler(KEPT), &format!("X{}", filler(KEPT)));
    assert_eq!(tail(&record, "stdout"), filler(KEPT));
    assert_eq!(tail(&record, "stderr"), filler(KEPT));
}

#[test]
fn a_character_at_the_cut_is_left_out_and_not_broken() {
    let letters = "é".repeat(3000);
    let record = record(&[], &format!("{letters}!"), &letters);
    assert_eq!(tail(&record, "stdout"), format!("{}!", "é".repeat(1999)));
    assert_eq!(tail(&record, "stderr"), "é".repeat(2000));
}
