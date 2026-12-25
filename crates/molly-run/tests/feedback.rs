//! The repair feedback contract: blockers, stdout and stderr tails, the previous candidate, and
//! the no-progress stop.

use std::path::PathBuf;
use std::process::Command;

use molly_run::feedback::{DIFF_CHARS, TAIL_CHARS, no_progress, repair_feedback};
use molly_run::materialize;
use molly_verify::{Outcome, Request, Task, scratch_dir, verify};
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

/// The same record for a gate.
fn gate(mut record: Value) -> Value {
    record["kind"] = json!("gate");
    record
}

/// Every way to fail: the field of the record, and its value.
fn ways_to_fail() -> [(&'static str, Value); 4] {
    [
        ("exit_code", json!(101)),
        ("exit_code", json!(null)),
        ("timed_out", json!(true)),
        ("escaped_group", json!(true)),
    ]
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
    for (field, value) in ways_to_fail() {
        let failed = |name| record(name, field, value.clone());
        let another = || record("another", "exit_code", json!(1));
        assert_shows("a", &[failed("a"), passed("b")]);
        assert_shows("b", &[passed("a"), failed("b")]);
        assert_shows("b", &[passed("a"), failed("b"), another()]);
        assert_shows("another", &[another(), failed("b"), passed("c")]);
    }
}

/// Every command exits 0 and the patch still fails when a protected test was not reported.
#[test]
fn the_last_command_is_shown_when_none_failed() {
    assert_shows("b", &[passed("a"), passed("b")]);
}

/// A gate only has to exit 0, so its output says nothing about a test that was not reported.
#[test]
fn the_output_of_a_gate_is_shown_only_when_the_gate_failed() {
    let (c, d) = (gate(passed("c")), gate(passed("d")));
    assert_shows("b", &[passed("a"), passed("b"), c.clone(), d.clone()]);
    assert_shows("a", &[c.clone(), passed("a"), d]);
    for (field, value) in ways_to_fail() {
        let failed = |name| gate(record(name, field, value.clone()));
        assert_shows("e", &[c.clone(), passed("a"), failed("e")]);
        assert_shows("e", &[failed("e"), passed("a"), c.clone()]);
        assert_shows("e", &[failed("e"), failed("f"), passed("a")]);
    }
}

/// Gates come first in a task, and code that is wrong often needs formatting too. There is one
/// repair, so it gets the reason why the code is wrong.
#[test]
fn a_test_command_that_failed_is_shown_before_a_gate_that_failed() {
    for (field, value) in ways_to_fail() {
        let failed = |name| record(name, field, value.clone());
        let format = || gate(record("format", "exit_code", json!(1)));
        let lints = || gate(failed("lints"));
        assert_shows("a", &[format(), failed("a")]);
        assert_shows("a", &[failed("a"), format()]);
        assert_shows("a", &[lints(), failed("a"), format()]);
        assert_shows("b", &[format(), passed("a"), failed("b"), lints()]);
        assert_shows("a", &[format(), lints(), failed("a"), failed("b")]);
    }
}

/// The directory of one verification. A process that a command left behind ends with it.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Ok(left) = std::fs::read_to_string(self.0.join("verify/left")) {
            let _ = Command::new("kill").args(["-9", &left]).status();
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const NEW_FILE: &[u8] = b"diff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+x\n";

/// Leaves a process behind that is not in the command's group and holds its output open. No
/// `set -m` here: without a terminal, a `sh` on Linux refuses it.
const LEAVE: &str = r#"perl -e 'if ($left = fork) { setpgrp $left, $left; open FILE, ">../left"; print FILE $left } else { sleep 3600 }'"#;

/// The verifier and `repair_feedback` each have the rule for a command that failed. This test
/// holds them together: real commands fail in every way that the verifier knows, and a repair
/// does not show the command after them that passed. A way to fail that is added to the
/// verifier alone is not noticed, so add a case here with it.
#[test]
fn a_command_that_the_verifier_blocks_is_not_passed_over() {
    for (script, timeout_s, blocker) in [
        ("exit 1", 600, "command_failed: "),
        ("kill -9 $$", 600, "command_failed: "),
        ("exec sleep 3600", 1, "timeout: "),
        (LEAVE, 600, "process_escaped_group: "),
    ] {
        let dir = Scratch(scratch_dir("failed"));
        let (repo, scratch) = (dir.0.join("repo"), dir.0.join("verify"));
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/m1/calc");
        let base = materialize(fixture.as_ref(), &repo).expect("repository");
        std::fs::create_dir(&scratch).expect("scratch");
        let task = json!({"id": "t", "authorized_files": ["new.txt"], "protected": [], "verification": [
            {"cmd": ["sh", "-c", script], "timeout_s": timeout_s},
            {"cmd": ["echo", "PASSED"], "timeout_s": 600}
        ]});
        let task: Task = serde_json::from_value(task).expect("task");
        let request = Request {
            repo: &repo,
            frozen_base: &base,
            candidate_base: &base,
            diff: NEW_FILE,
            task: &task,
            scratch: &scratch,
            tools: &molly_verify::NO_TOOLS,
        };
        let verdict = verify(&request);
        assert_eq!(verdict.outcome, Outcome::Fail, "{:?}", verdict.blockers);
        assert!(
            verdict.blockers[0].starts_with(blocker),
            "{script}: {:?}",
            verdict.blockers
        );
        let shown = repair_feedback(&verdict.to_json(&request), "");
        assert!(!shown.contains("PASSED"), "{shown}");
    }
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
