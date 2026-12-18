//! A test that the task needs and that nothing can run. The model would work for nothing, and a
//! `PASS` would hide it.

mod support;

use serde_json::{Value, json};
use support::files::with_own_files;
use support::{FIXED, FakeOllama, Reply, Run, fake_ollama};

const TEST: &str = "#[test]\nfn later() {}\n";

/// A run of its own copy of the fixture, with one more file and these two lists.
fn run_with(
    model: &FakeOllama,
    (file, text): (&str, &str),
    protected: Value,
    required_tests: Value,
) -> Run {
    let run = with_own_files(Run::new("required", &model.url));
    let path = run.task.with_file_name("calc").join(file);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, text).expect(file);
    let bytes = std::fs::read(&run.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&bytes).expect("json");
    task["protected"] = protected;
    if required_tests.is_array() {
        task["required_tests"] = required_tests;
    }
    std::fs::write(&run.task, task.to_string()).expect("task.json");
    run
}

/// The reply is right, so a run that asked would end in `PASS`.
#[test]
fn a_test_that_is_not_in_the_base_ends_the_run_before_the_model_is_asked() {
    let ignored = (".gitignore", "/tests/later.rs\n");
    let target = ("tests/target/later.rs", TEST);
    let other = ("notes.txt", "");
    for (label, more, protected, required, missing) in [
        (
            "ignored",
            ignored,
            json!(["tests/**", "tests/later.rs"]),
            Value::Null,
            "tests/later.rs",
        ),
        (
            "no such file",
            other,
            json!(["tests/arith.rs", "tests/later.rs"]),
            Value::Null,
            "tests/later.rs",
        ),
        (
            "below target",
            target,
            json!(["tests/arith.rs", "tests/target/later.rs"]),
            Value::Null,
            "tests/target/later.rs",
        ),
        (
            "in the list",
            other,
            json!(["tests/**"]),
            json!(["tests/arith.rs", "tests/later.rs"]),
            "tests/later.rs",
        ),
        (
            "nothing selected",
            other,
            json!(["tests/**"]),
            json!(["tests/arith.rs", "tests/later/**"]),
            "tests/later/**",
        ),
    ] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let run = run_with(&model, more, protected, required);
        if more.0 == ".gitignore" {
            let later = run.task.with_file_name("calc/tests/later.rs");
            std::fs::write(later, TEST).expect("later.rs");
        }
        let (code, summary) = run.once();
        assert_eq!(
            (code, &summary["verdict"]),
            (3, &json!("NOT_RUN")),
            "{label}"
        );
        assert_eq!((model.warmups(), model.hits()), (0, 0), "{label}");
        let verdict = run.root.join("evidence/required/verdict.json");
        let verdict = std::fs::read(verdict).expect("verdict.json");
        let verdict: Value = serde_json::from_slice(&verdict).expect("json");
        let blocker = format!("required_test_missing: {missing} (not in the frozen base)");
        assert_eq!(verdict["blockers"], json!([blocker]), "{label}");
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// A pattern selects what the base has, so without this check nobody would hear of the test.
#[test]
fn a_required_test_below_target_refuses_the_run() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let file = ("tests/target/later.rs", TEST);
    let run = run_with(&model, file, json!(["tests/**"]), json!(["tests/**"]));
    let (code, said) = run.once();
    let error = said["stderr"].as_str().expect("no summary");
    let sentence = "required_tests selects tests/target/later.rs. The repository has this file,";
    assert!(error.contains(sentence), "{said}");
    assert_eq!(code, 1);
    assert_eq!((model.warmups(), model.hits()), (0, 0));
    assert!(!run.root.join("evidence/required").exists());
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The list narrows what has to run. The other protected test is never confirmed, and the
/// verdict says which file was.
#[test]
fn a_run_passes_with_the_tests_that_it_needs() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let file = ("fixtures/demo/tests/later.rs", TEST);
    let protected = json!(["tests/**", "fixtures/**", "Cargo.toml"]);
    let run = run_with(&model, file, protected, json!(["tests/**"]));
    let (code, summary) = run.once();
    assert_eq!(
        (code, &summary["verdict"]),
        (0, &json!("PASS")),
        "{summary}"
    );
    let verdict = run.root.join("evidence/required/verdict.json");
    let verdict: Value =
        serde_json::from_slice(&std::fs::read(verdict).expect("verdict.json")).expect("json");
    let last = verdict["checks"]
        .as_array()
        .and_then(|checks| checks.last());
    assert_eq!(
        last.expect("a check")["detail"]["files"],
        json!(["tests/arith.rs"])
    );
    let _ = std::fs::remove_dir_all(&run.root);
}
