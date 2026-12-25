//! A task that names a commit of a real repository.

use molly_verify::git;

use super::*;

/// Make the fixture a real repository with one commit, which has `more` in it too. Then the files
/// on the disk change. Gives a process whose task names the commit and has these `required_tests`.
pub(super) fn of_a_commit(dir: &Dir, more: &str, entries: Option<&[&str]>) -> Process {
    let mut process = with_own_repository(dir, more);
    let repo = dir.0.join("calc");
    if !repo.join(".git").exists() {
        let commit = "-c user.name=p -c user.email=p@localhost commit -q -m work";
        for step in ["init -q", "add -A --force", commit] {
            let step: Vec<&str> = step.split(' ').collect();
            git(&repo, &step).expect("git");
        }
    }
    std::fs::write(repo.join("src/lib.rs"), "not committed yet").expect("write");
    let id = git(&repo, &["rev-parse", "HEAD"]).expect("an id");

    let task = std::fs::read(&process.options.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&task).expect("json");
    task["revision"] = json!(id.trim());
    if let Some(entries) = entries {
        task["required_tests"] = json!(entries);
    }
    process.options.task = dir.0.join("commit.json");
    std::fs::write(&process.options.task, task.to_string()).expect("write");
    process
}

/// The inputs of this process, prepared for its epoch.
fn prepared(process: &mut Process) -> Result<(Plan, Workspace), RunError> {
    let inputs = read_inputs(&process.options).expect("inputs");
    let epoch = process.lease.epoch;
    let (options, found) = (&process.options, &process.found);
    prepare(options, found, inputs, epoch, &mut process.journal)
}

#[test]
fn the_base_is_the_commit_that_the_task_names() {
    let dir = Dir::new("setup-commit");
    let mut process = of_a_commit(&dir, "calc/tests/arith.rs", None);
    let (plan, workspace) = prepared(&mut process).expect("prepared");
    assert_eq!(process.phases(), ["started", "base_frozen"]);
    let frozen = process.journal.entries()[1].clone();
    assert_eq!(frozen["base"], json!(plan.base));
    let keys: Vec<&String> = frozen.as_object().expect("an entry").keys().collect();
    let same = ["phase", "base", "seq", "epoch", "at_ms", "prev_sha256"];
    assert_eq!(keys, same, "the task file has the commit");

    let committed = std::fs::read_to_string(testing::fixture().join("calc/src/lib.rs"));
    assert_eq!(plan.pack[0].content, committed.expect("lib.rs"));
    assert_eq!(workspace.trusted, process.found.dir.join("work/trusted-e1"));
}

/// The disk of the person has other lines, and a file that the commit does not have.
#[test]
fn a_reference_shows_the_lines_of_the_commit() {
    let dir = Dir::new("setup-commit-reference");
    let mut process = of_a_commit(&dir, "calc/.env", None);
    let repo = dir.0.join("calc");
    std::fs::write(repo.join("Cargo.toml"), "not\ncommitted\n").expect("write");
    std::fs::write(repo.join("src/new.rs"), "new").expect("write");
    let text = std::fs::read(&process.options.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&text).expect("json");
    let mut name = |references: Value| {
        task["references"] = references;
        std::fs::write(dir.0.join("commit.json"), task.to_string()).expect("write");
    };
    name(json!([{"path": "Cargo.toml", "lines": "1-2"}, {"path": "src/new.rs"}]));
    let (plan, _) = prepared(&mut process).expect("prepared");

    let committed = std::fs::read_to_string(testing::fixture().join("calc/Cargo.toml"));
    let committed = committed.expect("Cargo.toml");
    let lines: Vec<&str> = committed.split_inclusive('\n').take(2).collect();
    assert_eq!(plan.pack[1].content, lines.concat());
    let missing = json!({"path": "src/new.rs", "reason": "not in the frozen base"});
    assert_eq!(plan.dropped, [missing]);

    name(json!([{"path": ".env"}]));
    let error = read_inputs(&process.options).expect_err("the commit has this file");
    let error = error.to_string();
    assert!(error.starts_with("references names .env. "), "{error}");
}

#[test]
fn a_later_process_does_not_need_the_repository() {
    let dir = Dir::new("setup-commit-later");
    let mut first = of_a_commit(&dir, "calc/tests/arith.rs", None);
    let (plan, _) = prepared(&mut first).expect("prepared");
    first.lease.release().expect("release");
    std::fs::remove_dir_all(dir.0.join("calc")).expect("the repository is gone");

    let mut second = Process::new(&dir);
    second.options.task = first.options.task.clone();
    let (again, _) = prepared(&mut second).expect("prepared");
    assert_eq!((again.base, again.epoch), (plan.base, 2));
    assert_eq!(second.phases(), ["started", "base_frozen"]);
}

/// It is the sentence that a task with a directory gets.
#[test]
fn a_required_test_that_the_copy_of_a_commit_leaves_out_is_refused() {
    let dir = Dir::new("setup-commit-left-out");
    for epoch in 1..3 {
        let more = "calc/tests/target/aim.rs";
        let mut process = of_a_commit(&dir, more, Some(&["tests/**"]));
        let error = prepared(&mut process)
            .map(|_| ())
            .expect_err("refused")
            .to_string();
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

/// Only a pattern can select a test without a word about it. When the list has the name of a file,
/// the verifier says that the file is missing.
#[test]
fn a_test_that_the_copy_of_a_commit_leaves_out_stops_no_other_run() {
    let file = "tests/target/aim.rs";
    let missing = format!("required_test_missing: {file} (not in the frozen base)");
    for (label, entries, expected) in [
        ("no-list", None, vec![]),
        ("by-name", Some(&[file][..]), vec![missing]),
    ] {
        let dir = Dir::new(&format!("setup-commit-{label}"));
        let mut process = of_a_commit(&dir, &format!("calc/{file}"), entries);
        let (plan, workspace) = prepared(&mut process).expect("prepared");
        assert_eq!(plan.missing_tests, expected, "{label}");
        assert!(!workspace.trusted.join("tests/target").exists(), "{label}");
    }
}
