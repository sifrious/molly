//! Gates in the verification list of a task: `cargo fmt … --check` and `cargo clippy …`. They
//! run for real, on candidates that are written by hand.

mod calc;

use calc::{Repo, blockers, set_add, task};
use molly_verify::{Kind, Outcome, Task, VerificationCommand, verification_problems};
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
