//! What a process works from, and that it is frozen once for all processes of a run.

use serde_json::{Value, json};

use super::*;
use crate::found::find;
use crate::testing::{self, Dir};

/// A run directory and the process that holds its lease.
struct Process {
    options: Options,
    found: Found,
    lease: Lease,
    journal: Journal,
}

impl Process {
    fn new(dir: &Dir) -> Self {
        let mut options = testing::options(&dir.0);
        options.run_id = Some("run-a".to_owned());
        let found = find(&options, "t").expect("found");
        let (lease, _) = Lease::acquire(&found.dir, "run-a", 60_000).expect("lease");
        let journal = Journal::open(&found.dir, "run-a", &lease).expect("journal");
        Self {
            options,
            found,
            lease,
            journal,
        }
    }

    fn prepare(&mut self) -> (Plan, Workspace) {
        let inputs = read_inputs(&self.options).expect("inputs");
        let epoch = self.lease.epoch;
        prepare(&self.options, &self.found, inputs, epoch, &mut self.journal).expect("prepared")
    }

    fn phases(&self) -> Vec<&str> {
        self.journal
            .entries()
            .iter()
            .map(|entry| entry["phase"].as_str().expect("phase"))
            .collect()
    }
}

#[test]
fn the_first_process_freezes_the_inputs_and_the_base() {
    let dir = Dir::new("setup-first");
    let mut process = Process::new(&dir);
    let (plan, workspace) = process.prepare();
    assert_eq!(process.phases(), ["started", "base_frozen"]);
    let entries = process.journal.entries();
    assert_eq!(
        entries[0]["task_sha256"],
        json!(sha256_hex(&plan.inputs.task_file))
    );
    assert_eq!(
        entries[0]["workflow_sha256"],
        json!(sha256_hex(&plan.inputs.workflow_file))
    );
    assert_eq!(entries[1]["base"], json!(plan.base));
    for (name, bytes) in [
        ("task.json", &plan.inputs.task_file),
        ("workflow.yaml", &plan.inputs.workflow_file),
    ] {
        let frozen = std::fs::read(process.found.dir.join(name)).expect("frozen");
        assert_eq!(&frozen, bytes, "{name}");
    }
    assert_eq!(workspace.trusted, process.found.dir.join("work/trusted-e1"));
    assert_eq!((workspace.base, workspace.epoch), (plan.base.clone(), 1));
    assert!(
        process
            .found
            .dir
            .join("work/candidate-e1/src/lib.rs")
            .is_file()
    );
}

#[test]
fn the_plan_holds_what_the_model_gets_to_see() {
    let dir = Dir::new("setup-plan");
    let (plan, _) = Process::new(&dir).prepare();
    assert_eq!((plan.run_id.as_str(), plan.epoch), ("run-a", 1));
    let paths: Vec<&str> = plan.pack.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(paths, ["src/lib.rs", "tests/arith.rs"]);
    assert!(plan.dropped.is_empty());
}

#[test]
fn a_later_process_works_on_the_same_base() {
    let dir = Dir::new("setup-later");
    let mut first = Process::new(&dir);
    let (plan, _) = first.prepare();
    first.lease.release().expect("release");

    let mut second = Process::new(&dir);
    let (again, workspace) = second.prepare();
    assert_eq!(second.phases(), ["started", "base_frozen"], "nothing twice");
    assert_eq!((again.base, again.epoch), (plan.base, 2));
    assert_eq!(workspace.trusted, second.found.dir.join("work/trusted-e1"));
    assert!(second.found.dir.join("work/candidate-e2").is_dir());
}

#[test]
fn a_base_whose_repository_is_gone_is_frozen_again() {
    let dir = Dir::new("setup-gone");
    let mut first = Process::new(&dir);
    first.prepare();
    first.lease.release().expect("release");
    std::fs::remove_dir_all(first.found.dir.join("work")).expect("remove");

    let mut second = Process::new(&dir);
    let (_, workspace) = second.prepare();
    assert_eq!(second.phases(), ["started", "base_frozen", "base_frozen"]);
    assert_eq!(workspace.trusted, second.found.dir.join("work/trusted-e2"));
}

/// Earlier versions copied the `.git` entry of the repository, and in a linked worktree that is
/// a file that leads to the real one. Without any entry, Git takes the next repository above.
#[test]
fn a_base_that_is_no_repository_of_its_own_is_refused_before_git_runs() {
    for (label, real) in [("file", "real"), ("link", "real"), ("none", ".git")] {
        let dir = Dir::new(&format!("setup-{label}"));
        let mut first = Process::new(&dir);
        first.prepare();
        first.lease.release().expect("release");
        let entry = first.found.dir.join("work/trusted-e1/.git");
        let real = dir.0.join(real);
        std::fs::rename(&entry, &real).expect("rename");
        match label {
            "file" => {
                std::fs::write(&entry, format!("gitdir: {}\n", real.display())).expect("write");
            }
            "link" => std::os::unix::fs::symlink(&real, &entry).expect("link"),
            _ => {}
        }

        let mut second = Process::new(&dir);
        let inputs = read_inputs(&second.options).expect("inputs");
        let error = prepare(
            &second.options,
            &second.found,
            inputs,
            2,
            &mut second.journal,
        )
        .map(|_| ())
        .expect_err(label)
        .to_string();
        assert_eq!(
            error,
            "the frozen copy work/trusted-e1 has no .git directory of its own, so Git could work in another repository. Start a new run.",
            "{label}"
        );
        assert!(!second.found.dir.join("work/candidate-e2").exists());
        let worktrees = std::fs::read_dir(real.join("worktrees")).expect("worktrees");
        assert_eq!(worktrees.count(), 1, "{label}: only the one of the first");
    }
}

/// A process of a run whose repository is below `dir`, with one file more than the first time.
fn with_own_repository(dir: &Dir, more: &str) -> Process {
    for file in ["task.json", "calc/Cargo.toml", "calc/src/lib.rs", more] {
        let to = dir.0.join(file);
        std::fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
        let text = std::fs::read(testing::fixture().join(file)).unwrap_or_default();
        std::fs::write(to, text).expect("write");
    }
    let mut process = Process::new(dir);
    process.options.task = dir.0.join("task.json");
    process
}

/// `load_task` refuses these names before. Here it is the repository that says that the file is
/// there, so this holds for every name that the disk takes for the same one.
#[test]
fn an_authorized_file_that_only_the_given_repository_has_is_refused() {
    let dir = Dir::new("setup-not-copied");
    for epoch in 1..3 {
        let mut process = with_own_repository(&dir, "calc/src/target/aim.rs");
        if epoch == 2 {
            // A link is there too, also one that leads nowhere.
            let file = dir.0.join("calc/src/target/aim.rs");
            std::fs::remove_file(&file).expect("remove");
            std::os::unix::fs::symlink("nowhere.rs", &file).expect("link");
        }
        let mut inputs = read_inputs(&process.options).expect("inputs");
        inputs.task.authorized_files = ["src/new.rs", "src/lib.rs", "src/target/aim.rs"]
            .map(str::to_owned)
            .to_vec();
        let error = prepare(
            &process.options,
            &process.found,
            inputs,
            epoch,
            &mut process.journal,
        )
        .map(|_| ())
        .expect_err("refused")
        .to_string();
        assert_eq!(
            error,
            "authorized_files names src/target/aim.rs. The repository has this file, but the copy that a run works on does not, because it leaves out the .env files and the target directories. So the run cannot change it."
        );
        assert_eq!(process.phases(), ["started"], "no base is frozen");
        let candidate = format!("work/candidate-e{epoch}");
        assert!(!process.found.dir.join(candidate).exists());
        process.lease.release().expect("release");
    }
}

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
/// the test. A Mac writes the two characters of the second name as the one of the first.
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
        let paths: Vec<String> = plan
            .pack
            .iter()
            .map(|item| item.path.replace("u\u{308}", "\u{fc}"))
            .collect();
        let expected = format!("tests/{}", name.replace("u\u{308}", "\u{fc}"));
        assert_eq!(paths, ["src/lib.rs".to_owned(), expected]);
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

/// The base says which files there are. What happens to the given repository after it was frozen
/// is nothing that a run knows.
#[test]
fn a_file_that_appears_after_the_base_was_frozen_stops_no_run() {
    let dir = Dir::new("setup-appears");
    let authorized = |process: &mut Process| {
        let mut inputs = read_inputs(&process.options).expect("inputs");
        inputs.task.authorized_files = vec!["src/new.rs".to_owned()];
        let epoch = process.lease.epoch;
        prepare(
            &process.options,
            &process.found,
            inputs,
            epoch,
            &mut process.journal,
        )
        .expect("prepared")
        .0
    };
    let mut first = with_own_repository(&dir, "calc/src/lib.rs");
    let base = authorized(&mut first).base;
    first.lease.release().expect("release");

    let mut second = with_own_repository(&dir, "calc/src/new.rs");
    let plan = authorized(&mut second);
    assert_eq!((plan.base, plan.epoch), (base, 2));
    assert_eq!(second.phases(), ["started", "base_frozen"]);
    assert!(plan.dropped.is_empty(), "it is still a new file");
}

#[test]
fn a_lease_is_recorded_with_the_program_and_the_holder_it_was_taken_from() {
    let dir = Dir::new("setup-lease");
    let process = Process::new(&dir);
    let holder = json!({"pid": std::process::id(), "node": "local"});
    let program = std::env::current_exe().expect("this program");
    let program = sha256_hex(&std::fs::read(program).expect("program"));
    let acquired = json!({"phase": "lease_acquired", "holder": holder, "program_sha256": program, "ttl_ms": 60_000});
    assert_eq!(leased(&process.lease, &Previous::None), acquired);
    assert_eq!(
        leased(&process.lease, &Previous::Released { epoch: 1 }),
        acquired
    );
    let expired = Previous::Expired {
        epoch: 1,
        holder: json!({"pid": 7, "node": "local"}),
        expired_at_ms: 99,
    };
    assert_eq!(
        leased(&process.lease, &expired).to_string(),
        format!(
            r#"{{"phase":"lease_recovered","holder":{holder},"program_sha256":"{program}","ttl_ms":60000,"previous_holder":{{"pid":7,"node":"local"}},"expired_at_ms":99}}"#
        )
    );
}

#[test]
fn relative_roots_are_resolved_once() {
    let mut options = testing::options(std::path::Path::new("relative"));
    options.run_id = Some("run-a".to_owned());
    let absolute = absolute(&options).expect("absolute");
    let here = std::env::current_dir().expect("cwd");
    assert_eq!(absolute.state_root, here.join("relative/state"));
    assert_eq!(absolute.evidence_root, here.join("relative/evidence"));
    assert_eq!(absolute.task, options.task);
    assert_eq!(absolute.run_id, options.run_id);
}

#[test]
fn the_inputs_are_kept_as_they_were_written() {
    let dir = Dir::new("setup-inputs");
    let options = testing::options(&dir.0);
    let inputs = read_inputs(&options).expect("inputs");
    assert_eq!(inputs.task.id, "m1-fix-add");
    assert_eq!(
        inputs.task_file,
        std::fs::read(&options.task).expect("task")
    );
    assert_eq!(
        inputs.workflow_file,
        std::fs::read(&options.workflow).expect("workflow")
    );
}

#[test]
fn a_workflow_that_asks_for_no_patch_is_refused() {
    let dir = Dir::new("setup-no-patch");
    let mut options = testing::options(&dir.0);
    let text = std::fs::read_to_string(&options.workflow).expect("workflow");
    let text: Vec<&str> = text
        .lines()
        .filter(|line| !line.contains("uses: agent."))
        .collect();
    options.workflow = dir.0.join("workflow.yaml");
    std::fs::write(&options.workflow, text.join("\n")).expect("write");
    let error = read_inputs(&options).expect_err("refused").to_string();
    assert!(error.contains("no agent.patch stage"), "{error}");
}
