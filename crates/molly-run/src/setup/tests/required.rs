//! What a run says about the tests that its task needs, before it asks the model.

use super::*;

/// A process of a run with this list, whose repository has one file more.
fn with_required_tests(dir: &Dir, more: &str, entries: &[&str]) -> Process {
    let mut process = with_own_repository(dir, more);
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&process.options.task).expect("task.json"))
            .expect("json");
    task["required_tests"] = json!(entries);
    process.options.task = dir.0.join("required.json");
    std::fs::write(&process.options.task, task.to_string()).expect("write");
    process
}

/// What `prepare` says about the inputs of this process.
fn prepared(process: &mut Process) -> Result<Plan, RunError> {
    let inputs = read_inputs(&process.options).expect("inputs");
    let epoch = process.lease.epoch;
    prepare(
        &process.options,
        &process.found,
        inputs,
        epoch,
        &mut process.journal,
    )
    .map(|(plan, _)| plan)
}

/// The base does not have this test, so a verdict would not say that nobody ran it. A second
/// process finds no base and refuses again.
#[test]
fn a_required_test_that_the_copy_leaves_out_is_refused() {
    let dir = Dir::new("setup-test-left-out");
    for epoch in 1..3 {
        let more = "calc/tests/target/aim.rs";
        let mut process = with_required_tests(&dir, more, &["tests/**"]);
        let error = prepared(&mut process).expect_err("refused").to_string();
        assert_eq!(
            error,
            "required_tests selects tests/target/aim.rs. The repository has this file, but the copy that a run works on does not, because it leaves out the target directories. So nothing would run its tests. Name the test files one by one, or give the run a repository without this build output."
        );
        assert_eq!(process.phases(), ["started"], "no base is frozen");
        let candidate = format!("work/candidate-e{epoch}");
        assert!(!process.found.dir.join(candidate).exists());
        process.lease.release().expect("release");
    }
}

/// The same repository with a task that does not ask for these tests.
#[test]
fn a_test_that_the_copy_leaves_out_stops_no_other_run() {
    let more = "calc/tests/target/aim.rs";
    let dir = Dir::new("setup-test-no-list");
    prepared(&mut with_own_repository(&dir, more)).expect("a task without the list");
    let dir = Dir::new("setup-test-by-name");
    let entries = ["tests/arith.rs"];
    let plan = prepared(&mut with_required_tests(&dir, more, &entries)).expect("by name");
    let missing = "required_test_missing: tests/arith.rs (not in the frozen base)";
    assert_eq!(plan.missing_tests, [missing]);
}

/// The verifier asks the same function, so both say the same.
#[test]
fn the_plan_knows_the_tests_that_the_base_does_not_have() {
    let dir = Dir::new("setup-missing");
    let entries = ["tests/arith.rs", "tests/later.rs", "tests/data/**"];
    let mut process = with_required_tests(&dir, "calc/tests/arith.rs", &entries);
    let missing = ["tests/later.rs", "tests/data/**"]
        .map(|entry| format!("required_test_missing: {entry} (not in the frozen base)"));
    assert_eq!(
        prepared(&mut process).expect("prepared").missing_tests,
        missing
    );

    let dir = Dir::new("setup-nothing-missing");
    let (plan, _) = Process::new(&dir).prepare();
    assert_eq!(plan.missing_tests, Vec::<String>::new());
}

/// Git puts such a name in quotes, unless it is asked not to, and then the model would not see
/// the test. The first two names look the same, and each stays as it is on the disk.
#[test]
fn a_test_with_an_unusual_name_is_shown() {
    for (number, name) in [
        "\u{fc}mlaut.rs",
        "u\u{308}mlaut.rs",
        "a space.rs",
        "a \"quote\".rs",
        "two\nlines.rs",
    ]
    .iter()
    .enumerate()
    {
        let dir = Dir::new(&format!("setup-name-{number}"));
        let mut process = with_own_repository(&dir, &format!("calc/tests/{name}"));
        let (plan, _) = process.prepare();
        let paths: Vec<String> = plan.pack.iter().map(|item| item.path.clone()).collect();
        assert_eq!(paths, ["src/lib.rs".to_owned(), format!("tests/{name}")]);
        assert!(plan.dropped.is_empty(), "{name}");
    }
}

/// The run cannot say then which tests are missing, and which files the model has to see.
#[test]
fn a_base_that_git_cannot_list_is_an_error() {
    let dir = Dir::new("setup-no-list");
    let (_, workspace) = Process::new(&dir).prepare();
    let inputs = read_inputs(&testing::options(&dir.0)).expect("inputs");
    let workspace = Workspace {
        base: "0123456789012345678901234567890123456789".to_owned(),
        ..workspace
    };
    let error = plan("run-a", inputs, &workspace).expect_err("no such base");
    assert!(error.to_string().starts_with("list the base: "), "{error}");
}
