//! A task that protects more than it wants to run: `required_tests` says which of the protected
//! tests have to run. Cargo runs for real, on candidates that are written by hand.

mod calc;

use calc::{Repo, blockers, fixture, set_add};
use molly_run::materialize;
use molly_verify::{Outcome, Task, Verdict, scratch_dir};
use serde_json::json;

/// The test of a crate that the project only keeps as data. No command of the task runs it.
const DEMO: &str = "#[test]\nfn the_demo_works() {}\n";

/// The crate of the fixture with more files: a crate among its test data, a test that is still
/// marked as ignored, and one that always passes.
fn project(label: &str) -> Repo {
    let root = scratch_dir(label);
    let plain = root.join("plain");
    let calc = fixture().join("calc");
    for (file, text) in [
        ("Cargo.toml", read(&calc.join("Cargo.toml"))),
        ("src/lib.rs", read(&calc.join("src/lib.rs"))),
        ("tests/arith.rs", read(&calc.join("tests/arith.rs"))),
        (
            "tests/later.rs",
            "#[test]\n#[ignore]\nfn adds_more() {}\n".to_owned(),
        ),
        (
            "tests/zero.rs",
            "#[test]\nfn zero_is_zero() {}\n".to_owned(),
        ),
        (
            "fixtures/demo/Cargo.toml",
            "[package]\nname = \"demo\"\n".to_owned(),
        ),
        ("fixtures/demo/tests/demo.rs", DEMO.to_owned()),
    ] {
        let path = plain.join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
    let trusted = root.join("trusted");
    let base = materialize(&plain, &trusted).expect("a repository");
    Repo {
        root,
        trusted,
        base,
    }
}

fn read(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).expect("a file of the fixture")
}

/// A task that protects all tests and the test data.
fn task(required_tests: Option<&[&str]>) -> Task {
    let mut task = json!({
        "id": "t",
        "authorized_files": ["src/lib.rs"],
        "protected": ["tests/**", "fixtures/**", "Cargo.toml"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}],
    });
    if let Some(entries) = required_tests {
        task["required_tests"] = json!(entries);
    }
    serde_json::from_value(task).expect("a task")
}

/// The verdict about a candidate with this body of `add`.
fn verdict(repo: &Repo, body: &str, required_tests: Option<&[&str]>) -> Verdict {
    let diff = repo.candidate(|work| set_add(work, body));
    repo.verify_task(&diff, &task(required_tests))
}

/// The first task of this kind had to leave the test data out of `protected`. Without the list
/// that is still so.
#[test]
fn a_task_can_protect_tests_that_it_does_not_run() {
    let repo = project("required-data");
    let all = verdict(&repo, "a + b", None);
    assert_eq!(all.outcome, Outcome::Fail);
    assert_eq!(
        blockers(&all),
        "tests_not_confirmed: cargo test --offline exited 0 but did not report these protected tests as ok: adds_more, the_demo_works"
    );

    let required = &["tests/arith.rs"][..];
    let right = verdict(&repo, "a + b", Some(required));
    assert_eq!(right.outcome, Outcome::Pass, "{}", blockers(&right));
    let detail = json!({
        "commands": 1,
        "files": ["tests/arith.rs"],
        "protected_tests_confirmed": ["add_returns_the_sum", "sub_returns_the_difference"],
    });
    assert_eq!(right.checks.last().expect("a check")["detail"], detail);

    let wrong = verdict(&repo, "a * b", Some(required));
    assert_eq!(wrong.outcome, Outcome::Fail);
    assert!(
        blockers(&wrong).starts_with("command_failed: cargo test --offline (exit 101)"),
        "{}",
        blockers(&wrong)
    );
}

/// The candidate has no say about the tests, also not about those that do not have to run.
#[test]
fn a_file_that_is_only_protected_stays_as_it_is() {
    let repo = project("required-protected");
    let diff = repo.candidate(|work| {
        set_add(work, "a + b");
        std::fs::write(work.join("fixtures/demo/tests/demo.rs"), "").expect("write");
    });
    let verdict = repo.verify_task(&diff, &task(Some(&["tests/arith.rs"])));
    assert_eq!(verdict.outcome, Outcome::Fail);
    let blocker = "protected_path: fixtures/demo/tests/demo.rs";
    assert_eq!(blockers(&verdict), blocker);
}

/// A required test that is ignored did not run, whatever Cargo says about the others.
#[test]
fn a_required_test_that_is_ignored_is_not_confirmed() {
    let repo = project("required-ignored");
    let verdict = verdict(&repo, "a + b", Some(&["tests/**"]));
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(
        blockers(&verdict),
        "tests_not_confirmed: cargo test --offline exited 0 but did not report these protected tests as ok: adds_more"
    );
}

/// The `cargo test` commands of a task confirm the required tests together. A test that one
/// command runs and passes counts, also when the other command does not run it. A command that
/// runs only one file still gives FAIL for the other file.
#[test]
fn cargo_commands_confirm_the_required_tests_together() {
    let repo = project("required-commands");
    let mut task = task(Some(&["tests/arith.rs", "tests/zero.rs"]));
    let diff = repo.candidate(|work| set_add(work, "a + b"));
    assert_eq!(repo.verify_task(&diff, &task).outcome, Outcome::Pass);

    let mut half = task.verification[0].clone();
    half.cmd.extend(["--test", "arith"].map(str::to_owned));
    task.verification.push(half.clone());
    let verdict = repo.verify_task(&diff, &task);
    assert_eq!(verdict.outcome, Outcome::Pass, "{}", blockers(&verdict));

    task.verification.reverse();
    let verdict = repo.verify_task(&diff, &task);
    assert_eq!(verdict.outcome, Outcome::Pass, "{}", blockers(&verdict));

    task.verification = vec![half];
    let verdict = repo.verify_task(&diff, &task);
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(
        blockers(&verdict),
        "tests_not_confirmed: cargo test --offline --test arith exited 0 but did not report these protected tests as ok: zero_is_zero"
    );
}
