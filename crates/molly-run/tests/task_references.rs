//! What `load_task` says about the parts of the repository that a task names for the model.

use std::path::{Path, PathBuf};

use molly_run::{Options, RunError, Task, load_task, run};
use molly_verify::scratch_dir;
use serde_json::{Value, json};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1")
}

/// A directory with the fixture task and these references in it.
fn written(label: &str, references: Option<&Value>) -> PathBuf {
    let dir = scratch_dir(&format!("task-reference-{label}"));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let text = std::fs::read(fixture().join("task.json")).expect("task.json");
    let mut task: Value = serde_json::from_slice(&text).expect("json");
    if let Some(references) = references {
        task["references"] = references.clone();
    }
    std::fs::write(dir.join("task.json"), task.to_string()).expect("write");
    dir
}

fn load(label: &str, references: Option<&Value>) -> Result<Task, RunError> {
    let dir = written(label, references);
    let loaded = load_task(&dir.join("task.json"));
    std::fs::remove_dir_all(dir).expect("remove");
    loaded.map(|(task, _)| task)
}

fn refused(label: &str, references: &Value) -> String {
    match load(label, Some(references)) {
        Err(RunError::Task(message)) => message,
        other => panic!("{references}: {other:?}"),
    }
}

/// The base decides later whether it has these lines. Two ranges can overlap.
#[test]
fn a_task_can_name_what_the_model_has_to_look_at() {
    let value = json!([
        {"path": "src/run.rs", "lines": "10-42"},
        {"path": "src/run.rs", "lines": "40-50"},
        {"path": "src/other/run.rs", "lines": "10-42"},
        {"path": "tests/arith.rs", "lines": "1-3"},
        {"path": "docs/a \u{fc}.md"},
        {"path": ".env.example"},
    ]);
    let task = load("named", Some(&value)).expect("task");
    let names: Vec<String> = task.references.iter().map(ToString::to_string).collect();
    assert_eq!(
        names,
        [
            "src/run.rs:10-42",
            "src/run.rs:40-50",
            "src/other/run.rs:10-42",
            "tests/arith.rs:1-3",
            "docs/a \u{fc}.md",
            ".env.example",
        ]
    );

    for (label, value) in [("none", None), ("empty", Some(json!([])))] {
        let task = load(label, value.as_ref()).expect("task");
        assert!(task.references.is_empty(), "{label}");
    }
}

#[test]
fn a_reference_to_a_file_that_the_copy_leaves_out_refuses_the_task() {
    for path in ["target/a.rs", "src/target/deep/aim.rs", ".env", "a/.env"] {
        let expected = format!(
            "references names {path}. A run works without the .env files and the target directories of its repository, so the model cannot see this one."
        );
        for value in [
            json!([{"path": path}]),
            json!([{"path": "src/run.rs"}, {"path": path, "lines": "1-2"}]),
        ] {
            assert_eq!(refused("left-out", &value), expected);
        }
    }
}

/// The same text a second time only costs tokens.
#[test]
fn a_reference_to_what_the_model_sees_anyway_refuses_the_task() {
    let authorized = |name: &str| {
        format!(
            "references names {name}, but the model gets src/lib.rs whole, because authorized_files names it. Take this entry out."
        )
    };
    let again = |name: &str| {
        format!(
            "references names {name}, but another entry of references shows these lines already. Take this entry out."
        )
    };
    let (whole, part) = (
        json!({"path": "src/run.rs"}),
        json!({"path": "src/run.rs", "lines": "1-2"}),
    );
    for (value, expected) in [
        (json!([{"path": "src/lib.rs"}]), authorized("src/lib.rs")),
        (
            json!([part, {"path": "src/lib.rs", "lines": "1-2"}]),
            authorized("src/lib.rs:1-2"),
        ),
        (json!([whole, whole]), again("src/run.rs")),
        (json!([part, part]), again("src/run.rs:1-2")),
        (json!([whole, part]), again("src/run.rs:1-2")),
        (json!([part, whole]), again("src/run.rs:1-2")),
        (
            json!([part, {"path": "a.rs"}, {"path": "b.rs"}, whole]),
            again("src/run.rs:1-2"),
        ),
    ] {
        assert_eq!(refused("again", &value), expected, "{value}");
    }
}

/// The lines are refused with the place in the task file.
#[test]
fn a_run_with_a_wrong_reference_ends_before_it_starts() {
    for (value, says) in [
        (
            json!([{"path": "src/run.rs", "lines": "5-2"}]),
            "and not like \"5-2\" at line 1 column ",
        ),
        (
            json!([{"path": "src/run.rs", "url": "x"}]),
            "unknown field `url`",
        ),
        (json!([{"path": "../run.rs"}]), "../run.rs is not inside "),
        (json!([{"path": ".env"}]), "references names .env. "),
        (
            json!([{"path": ""}]),
            "A path in authorized_files, protected, required_tests or references is empty. ",
        ),
        (
            json!([{"path": ".git/config"}]),
            ".git/config names a .git directory, ",
        ),
    ] {
        let dir = written("run", Some(&value));
        // Port 1 answers nobody, so a run that asked the model would leave a state directory.
        let options = Options {
            task: dir.join("task.json"),
            workflow: fixture().join("workflow.yaml"),
            evidence_root: dir.join("evidence"),
            verifier: PathBuf::from("no-verifier"),
            ollama_url: "http://127.0.0.1:1".to_owned(),
            state_root: dir.join("state"),
            run_id: None,
            lease_ttl_ms: 60_000,
            tracker: None,
            consent: None,
        };
        let error = run(&options).expect_err("refused").to_string();
        assert!(error.contains(says), "{value}: {error}");
        let left: Vec<_> = std::fs::read_dir(&dir).expect("dir").flatten().collect();
        assert_eq!(left.len(), 1, "{left:?}: only the task");
        std::fs::remove_dir_all(dir).expect("remove");
    }
}
