//! The Rust verifier's verdict, laid out as the PHP report that the fingerprint reads.
//!
//! `molly-verify` writes `{outcome, blockers, commands, ...}`. Every blocker is
//! `<code>: <detail>`. [`of_verdict`] keeps the code and the names and drops the detail
//! (exit numbers, wording, output), so a failure that is worded differently keeps its
//! fingerprint:
//!
//! - `command_failed: <name> (exit 1); failing tests: a, b` is a failing verifier
//!   `<name>:FAIL`, with `reason` `tests_failed` and the failing tests.
//! - A `command_failed` that names no failing tests (a build that did not compile) is its
//!   own kind: reason `command_failed`, and the first error line of the command's output,
//!   normalised, so two different compile errors differ and the same one worded again with
//!   other line numbers does not.
//! - Any other blocker is a blocking finding: its code, and the first word after it as the
//!   path. `mode_refused` and `gate_refused` name no path, so their path is empty.
//! - A verdict that is not `PASS` and names no blocker is the verifier `verify:<outcome>`.

use serde_json::{Value, json};

/// Blockers whose text after the code is a sentence, not a path.
const NO_PATH: [&str; 2] = ["mode_refused", "gate_refused"];

const FAILING_TESTS: &str = "; failing tests: ";

/// The report for a verdict, ready for [`super::fingerprint::of_value`].
#[must_use]
pub fn of_verdict(verdict: &Value) -> Value {
    let outcome = verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let mut outcomes = serde_json::Map::new();
    let mut tests: Vec<Value> = Vec::new();
    let mut findings: Vec<Value> = Vec::new();
    let mut no_tests = false;
    let blockers = verdict["blockers"].as_array().cloned().unwrap_or_default();
    for blocker in blockers.iter().filter_map(Value::as_str) {
        let (code, detail) = blocker.split_once(": ").unwrap_or((blocker, ""));
        if code == "command_failed" {
            let (head, names) = detail.split_once(FAILING_TESTS).unwrap_or((detail, ""));
            let name = head.split(" (").next().unwrap_or(head);
            outcomes.insert(name.to_owned(), json!({"state": "FAIL"}));
            let listed: Vec<&str> = names.split(", ").filter(|test| !test.is_empty()).collect();
            tests.extend(
                listed
                    .iter()
                    .map(|test| json!({"file": "", "name": test, "kind": ""})),
            );
            if listed.is_empty() {
                no_tests = true;
                if let Some(line) = first_error_line(verdict, name) {
                    tests.push(json!({"file": "", "name": line, "kind": "error"}));
                }
            }
        } else {
            let path = if NO_PATH.contains(&code) {
                ""
            } else {
                detail.split([' ', '(']).next().unwrap_or("")
            };
            findings.push(json!({"severity": "blocking", "code": code, "path": path}));
        }
    }
    if outcomes.is_empty() && findings.is_empty() && outcome != "PASS" {
        outcomes.insert("verify".to_owned(), json!({"state": outcome}));
    }
    let mut report = json!({
        "verification_outcomes": outcomes,
        "review": {"findings": findings},
    });
    if !tests.is_empty() || blockers.iter().any(is_command_failed) {
        let reason = if no_tests && !tests.iter().any(|test| test["kind"] == "") {
            "command_failed"
        } else {
            "tests_failed"
        };
        report["verification"] = json!({"reason": reason, "failing_tests": tests});
    }
    report
}

fn is_command_failed(blocker: &Value) -> bool {
    blocker
        .as_str()
        .is_some_and(|text| text.starts_with("command_failed: "))
}

/// The first line of the failed command's output that starts with `error`, normalised:
/// lower case, `file:line:col` locations and runs of digits after them dropped, white space
/// collapsed. `name` is the command as the blocker names it (`cargo test --offline`).
fn first_error_line(verdict: &Value, name: &str) -> Option<String> {
    let commands = verdict["commands"].as_array()?;
    let record = commands.iter().find(|record| {
        record["cmd"].as_array().is_some_and(|cmd| {
            cmd.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
                == name
        })
    })?;
    ["stderr_tail", "stdout_tail"].iter().find_map(|field| {
        record[*field]
            .as_str()?
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with("error"))
            .map(normalise)
    })
}

fn normalise(line: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in line.split_whitespace() {
        // `src/lib.rs:12:5` is where, not what.
        let is_location = word
            .rsplit(':')
            .take(2)
            .all(|part| part.chars().all(|c| c.is_ascii_digit()))
            && word.contains(':')
            && word.chars().any(|c| c.is_ascii_digit())
            && word.contains('.');
        if !is_location {
            words.push(word.to_ascii_lowercase());
        }
    }
    words.join(" ")
}
