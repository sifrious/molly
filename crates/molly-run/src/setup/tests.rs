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
        let found = find(&options, "t", None).expect("found");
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

/// One hook that Molly does not know used to drop every step without a word.
#[test]
fn a_steps_file_that_cannot_be_read_stops_the_run() {
    let dir = Dir::new("setup-steps");
    let mut process = Process::new(&dir);
    let file = crate::custom_steps::store_path(&process.options.state_root);
    let step = |hook: &str| json!({"id": "s", "name": "Rule", "hook": hook, "scope_kind": "install", "instructions": "Follow it."});
    for text in [
        json!([step("before_implement"), step("before_lunch")]).to_string(),
        "[{".to_owned(),
        String::new(),
    ] {
        std::fs::write(&file, &text).expect("write");
        let inputs = read_inputs(&process.options).expect("inputs");
        let epoch = process.lease.epoch;
        let error = prepare(
            &process.options,
            &process.found,
            inputs,
            epoch,
            &mut process.journal,
        )
        .map(|_| ())
        .expect_err(&text)
        .to_string();
        assert!(
            error.starts_with(&format!("custom_steps_invalid: {}: ", file.display())),
            "{error}"
        );
    }

    std::fs::write(&file, json!([step("before_implement")]).to_string()).expect("write");
    let (plan, _) = process.prepare();
    assert_eq!(plan.custom_steps.len(), 1, "the corrected file is used");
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

#[test]
fn a_flow_approval_needs_a_task_with_a_human_boundary() {
    let dir = Dir::new("setup-flow-approval");
    let mut options = testing::options(&dir.0);
    let refactor = Path::new(env!("CARGO_MANIFEST_DIR")).join("workflows/refactor.yaml");
    options.workflow = dir.0.join("refactor.yaml");
    std::fs::copy(refactor, &options.workflow).expect("copy the flow");
    // The test task approves itself at a fixture boundary, so the approval before `implement`
    // cannot be given.
    let error = read_inputs(&options).expect_err("refused").to_string();
    assert!(
        error.contains("waits for a person's approval before implement"),
        "{error}"
    );
}

#[test]
fn a_flow_approval_passes_read_inputs_with_a_human_boundary() {
    let dir = Dir::new("setup-flow-human");
    let mut options = testing::options(&dir.0);
    let refactor = Path::new(env!("CARGO_MANIFEST_DIR")).join("workflows/refactor.yaml");
    options.workflow = dir.0.join("refactor.yaml");
    std::fs::copy(refactor, &options.workflow).expect("copy the flow");
    // A human boundary can give the approval, so read_inputs accepts the flow. The consent gate
    // itself is the runner's: without `--consent` it stops at `awaiting_approval` before
    // implement, as the Milestone 1 dispatch tests check for the same gate.
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&options.task).expect("task")).expect("json");
    let object = task.as_object_mut().expect("an object");
    object.insert("revision".to_owned(), json!("2".repeat(40)));
    object.insert("required_tests".to_owned(), json!(["tests/cli.rs"]));
    object.insert(
        "workflow".to_owned(),
        json!({
            "id": "wf-setup-flow-human",
            "mode": "red-to-green",
            "contract_sha256": "0".repeat(64),
            "source_revision": "1".repeat(40),
            "stages": ["red", "freeze", "approve", "implement", "green", "receipt"],
            "approval_boundary": "human",
            "protected_tests": [{"path": "tests/cli.rs", "sha256": "0".repeat(64)}],
            "red": {"expect": "fail", "required_tests": ["tests/cli.rs"]},
        }),
    );
    options.task = dir.0.join("task.json");
    std::fs::write(&options.task, task.to_string()).expect("write the task");
    let inputs = read_inputs(&options).expect("a human boundary reads the flow");
    assert!(inputs.workflow.stage("agent.patch").is_some());
    assert!(inputs.consent.is_none());
}

mod commit;
mod left_out;
mod packages;
mod required;
