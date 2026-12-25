//! Gates in the verification list of a task: `cargo fmt … --check` and `cargo clippy …`. They
//! run for real, on candidates that are written by hand.

mod calc;

use calc::{Repo, blockers, set_add, task};
use molly_run::feedback::repair_feedback;
use molly_verify::{Kind, Outcome, Task, Verdict, VerificationCommand, verification_problems};
use serde_json::{Value, json};

fn test() -> Value {
    json!({"cmd": ["cargo", "test", "--offline"], "timeout_s": 180})
}

fn gate(text: &str) -> Value {
    let cmd: Vec<&str> = text.split(' ').collect();
    json!({"cmd": cmd, "timeout_s": 180, "kind": "gate"})
}

/// The task of the fixture with these commands.
fn task_with(commands: &[Value]) -> Task {
    let verification = commands
        .iter()
        .map(|command| serde_json::from_value(command.clone()).expect("command"))
        .collect();
    Task {
        verification,
        ..task()
    }
}

#[test]
fn a_command_is_a_test_unless_it_says_gate() {
    let kind = |kind: Option<Value>| {
        let mut command = test();
        if let Some(kind) = kind {
            command["kind"] = kind;
        }
        serde_json::from_value::<VerificationCommand>(command).map(|command| command.kind)
    };
    assert_eq!(kind(None).ok(), Some(Kind::Test));
    assert_eq!(kind(Some(json!("test"))).ok(), Some(Kind::Test));
    assert_eq!(kind(Some(json!("gate"))).ok(), Some(Kind::Gate));
    for other in [
        json!("Gate"),
        json!("gates"),
        json!(""),
        json!(null),
        json!(true),
        json!(["gate"]),
    ] {
        assert!(kind(Some(other.clone())).is_err(), "{other}");
    }
}

#[test]
fn a_refused_gate_stops_the_task_before_anything_runs() {
    let repo = Repo::new("g-refused");
    let task = task_with(&[test(), gate("cargo fmt")]);
    let problems = verification_problems(&task.verification);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("gate_refused: cargo fmt"));

    let right = repo.candidate(|work| set_add(work, "a + b"));
    for diff in [right.as_slice(), b""] {
        let verdict = repo.verify_task(diff, &task);
        assert_eq!(verdict.outcome, Outcome::NotRun);
        assert_eq!(verdict.blockers, problems);
        assert!(verdict.commands.is_empty(), "no command may run");
        let check = json!({"check": "verification", "result": "NOT_RUN", "detail": problems});
        assert_eq!(verdict.checks, [check], "the task is looked at first");
    }
}

/// The other records are the same as before gates existed.
#[test]
fn only_the_record_of_a_gate_has_a_kind() {
    let repo = Repo::new("g-record");
    let diff = repo.candidate(|work| set_add(work, "a + b"));
    let commands = [
        gate("cargo fmt --all --check"),
        test(),
        gate("cargo fmt --all --check"),
    ];
    let verdict = repo.verify_task(&diff, &task_with(&commands));
    let kinds: Vec<&Value> = verdict
        .commands
        .iter()
        .map(|record| &record["kind"])
        .collect();
    assert_eq!(
        kinds,
        [&json!("gate"), &Value::Null, &json!("gate")],
        "{}",
        blockers(&verdict)
    );
    assert!(verdict.commands[1].get("kind").is_none());
    for record in &verdict.commands {
        assert_eq!(record["exit_code"], 0, "{record}");
    }
}

const FMT: &str = "cargo fmt --all --check";
const CLIPPY: &str = "cargo clippy --offline -- -D warnings";

/// Right, and formatted as rustfmt does it.
const RIGHT: &str = "a + b";
/// Right, with a blank too many.
const NOT_FORMATTED: &str = "a  + b";
/// Right and formatted, with the lint `clippy::let_and_return`.
const WITH_A_LINT: &str = "let sum = a + b;\n    sum";

/// The verdict about a candidate with this body of `add`, and the tails of the output of
/// every command.
fn verdict(label: &str, body: &str, commands: &[Value]) -> Verdict {
    let repo = Repo::new(label);
    let diff = repo.candidate(|work| set_add(work, body));
    repo.verify_task(&diff, &task_with(commands))
}

#[test]
fn gates_that_exit_0_take_no_pass_away() {
    let verdict = verdict("g-pass", RIGHT, &[gate(FMT), test(), gate(CLIPPY)]);
    assert_eq!(verdict.outcome, Outcome::Pass, "{}", blockers(&verdict));
    let check = verdict.checks.last().expect("a check");
    assert_eq!(check["check"], "commands");
    assert_eq!(
        check["detail"],
        json!({
            "commands": 3,
            "files": ["tests/arith.rs"],
            "protected_tests_confirmed": ["add_returns_the_sum", "sub_returns_the_difference"],
        })
    );
}

#[test]
fn a_candidate_that_is_not_formatted_fails_the_gate() {
    let verdict = verdict("g-fmt", NOT_FORMATTED, &[test(), gate(FMT)]);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(
        verdict.blockers,
        ["command_failed: cargo fmt --all --check (exit 1)"]
    );
    assert_eq!(verdict.commands[0]["exit_code"], 0, "the tests pass");
    let shown = verdict.commands[1]["stdout_tail"].as_str().expect("tail");
    assert!(shown.contains("Diff in <workspace>/src/lib.rs"), "{shown}");
    assert!(shown.contains("-    a  + b\n+    a + b\n"), "{shown}");
}

#[test]
fn a_candidate_with_a_lint_fails_the_gate() {
    let verdict = verdict("g-lint", WITH_A_LINT, &[gate(CLIPPY), gate(FMT), test()]);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(
        verdict.blockers,
        ["command_failed: cargo clippy --offline -- -D warnings (exit 101)"]
    );
    let shown = verdict.commands[0]["stderr_tail"].as_str().expect("tail");
    assert!(
        shown.contains("returning the result of a `let` binding"),
        "{shown}"
    );
    assert_eq!(verdict.commands[1]["exit_code"], 0);
    assert_eq!(verdict.commands[2]["exit_code"], 0, "the tests still ran");
}

/// The candidate is wrong, and nobody asked a test.
#[test]
fn gates_alone_need_a_review() {
    let verdict = verdict("g-alone", "a * b", &[gate(FMT), gate(CLIPPY)]);
    assert_eq!(verdict.outcome, Outcome::ReviewRequired);
    assert_eq!(
        verdict.blockers,
        ["no_test_command: every command is a gate, so no command ran the tests"]
    );
    assert_eq!(verdict.commands.len(), 2);
}

#[test]
fn a_gate_that_exits_0_hides_no_wrong_candidate() {
    for (label, body, says) in [
        ("g-wrong", "a * b", "command_failed: cargo test --offline"),
        (
            "g-exit",
            "std::process::exit(0)",
            "tests_not_confirmed: cargo test --offline",
        ),
    ] {
        let verdict = verdict(label, body, &[gate(FMT), test(), gate(FMT)]);
        assert_eq!(verdict.outcome, Outcome::Fail, "{body}");
        assert_eq!(verdict.blockers.len(), 1, "{}", blockers(&verdict));
        assert!(
            verdict.blockers[0].starts_with(says),
            "{}",
            blockers(&verdict)
        );
    }
}

/// The verdict names both commands, and a repair gets the output of the tests.
#[test]
fn a_candidate_that_is_wrong_and_not_formatted_is_repaired_from_its_tests() {
    for (label, commands) in [
        ("g-both-1", [gate(FMT), test()]),
        ("g-both-2", [test(), gate(FMT)]),
    ] {
        let verdict = verdict(label, "a  * b", &commands);
        assert_eq!(verdict.outcome, Outcome::Fail);
        assert_eq!(verdict.blockers.len(), 2, "{}", blockers(&verdict));
        let shown = repair_feedback(
            &json!({"blockers": verdict.blockers, "commands": verdict.commands}),
            "",
        );
        for text in [
            "command_failed: cargo fmt --all --check (exit 1)",
            "command_failed: cargo test --offline (exit 101)",
            "test add_returns_the_sum ... FAILED",
        ] {
            assert!(shown.contains(text), "{text}: {shown}");
        }
        assert!(!shown.contains("Diff in"), "{shown}");
    }
}

/// With this file `cargo fmt --check` exits 0 for every code.
#[test]
fn a_candidate_cannot_turn_a_gate_off_with_a_settings_file() {
    for name in ["rustfmt.toml", ".rustfmt.toml", "src/rustfmt.toml"] {
        let repo = Repo::new("g-settings");
        let diff = repo.candidate(|work| {
            set_add(work, NOT_FORMATTED);
            std::fs::write(work.join(name), "disable_all_formatting = true\n").expect("write");
        });
        let mut task = task_with(&[test(), gate(FMT)]);
        task.authorized_files.push(name.to_owned());
        let verdict = repo.verify_task(&diff, &task);
        assert_eq!(verdict.outcome, Outcome::Fail);
        assert_eq!(verdict.blockers, [format!("build_control_path: {name}")]);
        assert!(verdict.commands.is_empty());
    }
}
