//! The repair feedback contract: blockers, stdout and stderr tails, the previous candidate, and
//! the no-progress stop.

use molly_run::feedback::{DIFF_CHARS, TAIL_CHARS, no_progress, repair_feedback};
use serde_json::{Value, json};

#[test]
fn blockers_come_first_as_compact_json() {
    let verdict = json!({"outcome": "FAIL", "blockers": ["command_failed: cargo test (exit 101)"]});
    assert_eq!(
        repair_feedback(&verdict, ""),
        "Blockers: [\"command_failed: cargo test (exit 101)\"]"
    );
}

#[test]
fn missing_blockers_are_an_empty_list() {
    assert_eq!(
        repair_feedback(&json!({"outcome": "FAIL"}), ""),
        "Blockers: []"
    );
}

#[test]
fn includes_stderr_so_compile_errors_reach_the_model() {
    let verdict = json!({
        "blockers": ["command_failed: cargo test (exit 101)"],
        "commands": [
            {"exit_code": 0, "stdout_tail": "old", "stderr_tail": "old"},
            {"exit_code": 101, "stdout_tail": "", "stderr_tail": "error[E0282]: type annotations needed for `Vec<_>`\n"}
        ]
    });
    assert_eq!(
        repair_feedback(&verdict, ""),
        "Blockers: [\"command_failed: cargo test (exit 101)\"]\n\n<stderr>\nerror[E0282]: type annotations needed for `Vec<_>`\n</stderr>"
    );
}

#[test]
fn includes_stdout_then_stderr() {
    let verdict = json!({
        "blockers": [],
        "commands": [{"stdout_tail": "test a ... FAILED\n", "stderr_tail": "warning: x\n"}]
    });
    assert_eq!(
        repair_feedback(&verdict, ""),
        "Blockers: []\n\n<stdout>\ntest a ... FAILED\n</stdout>\n\n<stderr>\nwarning: x\n</stderr>"
    );
}

/// The record of a command that printed its name and passed, with one field changed.
fn record(name: &str, field: &str, value: Value) -> Value {
    let mut record = json!({
        "exit_code": 0,
        "timed_out": false,
        "escaped_group": false,
        "stdout_tail": format!("out of {name}"),
        "stderr_tail": format!("err of {name}")
    });
    record[field] = value;
    record
}

fn passed(name: &str) -> Value {
    record(name, "exit_code", json!(0))
}

/// The feedback about these commands has the output of `name` and of no other command.
fn assert_shows(name: &str, commands: &[Value]) {
    assert_eq!(
        repair_feedback(&json!({"blockers": [], "commands": commands}), ""),
        format!(
            "Blockers: []\n\n<stdout>\nout of {name}\n</stdout>\n\n<stderr>\nerr of {name}\n</stderr>"
        ),
        "{commands:?}"
    );
}

/// A command can fail with exit code 0: it ended just when its time was up, or it left a
/// process behind. A command that was killed has no exit code.
#[test]
fn the_first_command_that_failed_is_shown() {
    for (field, value) in [
        ("exit_code", json!(101)),
        ("exit_code", json!(null)),
        ("timed_out", json!(true)),
        ("escaped_group", json!(true)),
    ] {
        let failed = |name| record(name, field, value.clone());
        let another = || record("another", "exit_code", json!(1));
        assert_shows("a", &[failed("a"), passed("b")]);
        assert_shows("b", &[passed("a"), failed("b")]);
        assert_shows("b", &[passed("a"), failed("b"), another(), passed("d")]);
        assert_shows("another", &[another(), failed("b"), passed("c")]);
    }
}

/// Every command exits 0 and the patch still fails when a protected test was not reported.
#[test]
fn the_last_command_is_shown_when_none_failed() {
    assert_shows("b", &[passed("a"), passed("b")]);
}

#[test]
fn whitespace_only_tails_are_left_out() {
    let verdict =
        json!({"blockers": [], "commands": [{"stdout_tail": " \n", "stderr_tail": "\n"}]});
    assert_eq!(repair_feedback(&verdict, ""), "Blockers: []");
}

#[test]
fn tails_keep_the_last_characters() {
    let long = format!("{}{}", "é".repeat(10), "x".repeat(TAIL_CHARS));
    let verdict = json!({"blockers": [], "commands": [{"stderr_tail": long}]});
    assert_eq!(
        repair_feedback(&verdict, ""),
        format!(
            "Blockers: []\n\n<stderr>\n{}\n</stderr>",
            "x".repeat(TAIL_CHARS)
        )
    );
}

#[test]
fn includes_the_previous_candidate() {
    let verdict = json!({"blockers": ["b"]});
    assert_eq!(
        repair_feedback(&verdict, "diff --git a/x b/x\n+fn f() {}\n"),
        "Blockers: [\"b\"]\n\n<previous_attempt>\ndiff --git a/x b/x\n+fn f() {}\n</previous_attempt>"
    );
}

#[test]
fn previous_candidate_keeps_the_first_characters() {
    let diff = format!("{}{}", "d".repeat(DIFF_CHARS), "é".repeat(10));
    assert_eq!(
        repair_feedback(&json!({"blockers": []}), &diff),
        format!(
            "Blockers: []\n\n<previous_attempt>\n{}\n</previous_attempt>",
            "d".repeat(DIFF_CHARS)
        )
    );
}

#[test]
fn identical_prompt_hashes_are_no_progress() {
    assert!(no_progress(Some("abc"), "abc"));
    assert!(!no_progress(Some("abc"), "abd"));
    assert!(!no_progress(None, "abc"));
}
