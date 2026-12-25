//! The packages of a PHP project, for a task that names a commit of it.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use molly_verify::{VerificationCommand, git};

use super::*;

const LIST: &str = r#"{"packages": [{"name": "acme/tool", "version": "1.2.0"}]}"#;
const INSTALLED: &str = "vendor/composer/installed.json";
const TOOL: &str = "vendor/acme/tool/src/Tool.php";

/// A repository of a person, and the process of a run that works on it.
struct Project {
    process: Process,
    repo: PathBuf,
    /// The last commit.
    id: String,
}

impl Project {
    /// One commit with `composer.lock` and these files, and the package of that lock in the
    /// `vendor/` of the folder.
    fn new(dir: &Dir, committed: &[&str]) -> Self {
        let process = with_own_repository(dir, "calc/tests/arith.rs");
        let repo = dir.0.join("calc");
        let mut project = Self {
            process,
            repo,
            id: String::new(),
        };
        project.write("composer.lock", LIST);
        for path in committed {
            let text = if *path == INSTALLED { LIST } else { "commit" };
            project.write(path, text);
        }
        for step in [
            "init -q",
            "add -A --force",
            "-c user.name=p -c user.email=p@localhost commit -q -m work",
        ] {
            let step: Vec<&str> = step.split(' ').collect();
            git(&project.repo, &step).expect("git");
        }
        let id = git(&project.repo, &["rev-parse", "HEAD"]).expect("an id");
        id.trim().clone_into(&mut project.id);
        project.write(INSTALLED, LIST);
        project.write(TOOL, "folder");
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.repo.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }

    /// What a run says about this project. Its task names the commit and runs these programs.
    fn prepared(
        &mut self,
        with_revision: bool,
        programs: &[&str],
    ) -> Result<(Plan, Workspace), RunError> {
        let process = &mut self.process;
        let mut inputs = read_inputs(&process.options).expect("inputs");
        inputs.task.revision = with_revision.then(|| self.id.clone());
        inputs.task.verification = programs
            .iter()
            .map(|program| -> VerificationCommand {
                let command = json!({"cmd": [program, "test"], "timeout_s": 1});
                serde_json::from_value(command).expect("a command")
            })
            .collect();
        let (options, found, epoch) = (&process.options, &process.found, process.lease.epoch);
        prepare(options, found, inputs, epoch, &mut process.journal)
    }

    /// The next process of the same run.
    fn next(self, dir: &Dir) -> Self {
        let task = self.process.options.task.clone();
        self.process.lease.release().expect("release");
        let mut process = Process::new(dir);
        process.options.task = task;
        Self { process, ..self }
    }
}

fn read(workspace: &Workspace, path: &str) -> Option<String> {
    std::fs::read_to_string(workspace.trusted.join(path)).ok()
}

/// The task names a commit, a command runs a program of Composer, and the commit does not have
/// the packages itself. The plan says that `vendor/` is from the folder exactly when it is.
#[test]
fn the_plan_and_the_copy_follow_the_same_three_facts() {
    for n in 0..8 {
        let (with_revision, php, own) = (n & 1 > 0, n & 2 > 0, n & 4 > 0);
        let label = format!("revision {with_revision}, php {php}, own {own}");
        let dir = Dir::new(&format!("setup-packages-{n}"));
        let committed = if own { &[INSTALLED, TOOL][..] } else { &[] };
        let mut project = Project::new(&dir, committed);
        if !with_revision {
            std::fs::remove_dir_all(project.repo.join(".git")).expect("a plain directory");
        }
        let programs = if php {
            &["cargo", "vendor/bin/pint"][..]
        } else {
            &["cargo"]
        };
        let (plan, workspace) = project.prepared(with_revision, programs).expect(&label);

        let from_folder = with_revision && php && !own;
        assert_eq!(plan.vendor_from_folder, from_folder, "{label}");
        let tool = read(&workspace, TOOL);
        let expected = match (with_revision, own) {
            // A copy of a directory has all its files, as ever.
            (false, _) => Some("folder"),
            (true, true) => Some("commit"),
            (true, false) => php.then_some("folder"),
        };
        assert_eq!(tool.as_deref(), expected, "{label}");
        assert_eq!(project.process.phases(), ["started", "base_frozen"]);
    }
}

/// The packages lie beside the commit, so the base has the same files with them and without.
#[test]
fn the_packages_are_no_part_of_the_base() {
    let dir = Dir::new("setup-packages-base");
    let mut project = Project::new(&dir, &[]);
    let (plan, workspace) = project.prepared(true, &["vendor/bin/pint"]).expect("ready");
    assert_eq!(read(&workspace, TOOL).as_deref(), Some("folder"));
    let files = base_files(&workspace.trusted, &plan.base).expect("the base");
    assert!(files.contains(&"composer.lock".to_owned()));
    assert!(!files.iter().any(|path| path.starts_with("vendor/")));
    assert!(!workspace.candidate().join("vendor").exists());
}

/// Such a file is no list of packages, so the folder has to have the right ones.
#[test]
fn a_commit_with_only_some_file_in_vendor_gets_the_packages_too() {
    let dir = Dir::new("setup-packages-some");
    let mut project = Project::new(&dir, &["vendor/acme/patch.php"]);
    let (plan, workspace) = project.prepared(true, &["vendor/bin/pint"]).expect("ready");
    assert!(plan.vendor_from_folder);
    let patch = read(&workspace, "vendor/acme/patch.php");
    assert_eq!(patch.as_deref(), Some("commit"));
    assert_eq!(read(&workspace, TOOL).as_deref(), Some("folder"));
}

#[test]
fn a_later_process_does_not_need_the_folder() {
    let dir = Dir::new("setup-packages-later");
    let mut project = Project::new(&dir, &[]);
    let (plan, _) = project.prepared(true, &["vendor/bin/pint"]).expect("ready");
    std::fs::remove_dir_all(&project.repo).expect("the repository is gone");

    let mut project = project.next(&dir);
    let (again, workspace) = project.prepared(true, &["vendor/bin/pint"]).expect("ready");
    assert_eq!((again.base, again.epoch), (plan.base, 2));
    assert!(again.vendor_from_folder);
    assert_eq!(read(&workspace, TOOL).as_deref(), Some("folder"));
    assert_eq!(project.process.phases(), ["started", "base_frozen"]);
}

/// The disk ends the first process between two files, as a person who kills it does.
#[test]
fn a_copy_that_was_not_finished_is_never_used() {
    let dir = Dir::new("setup-packages-half");
    let mut project = Project::new(&dir, &[]);
    let tool = project.repo.join(TOOL);
    let mode = |mode| std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(mode));
    mode(0o000).expect("mode");
    let error = project.prepared(true, &["vendor/bin/pint"]);
    let error = error.map(|_| ()).expect_err("no copy").to_string();
    assert!(error.contains("vendor/ cannot be copied: "), "{error}");
    assert_eq!(project.process.phases(), ["started"]);
    let half = project.process.found.dir.join("work/trusted-e1/vendor");
    assert!(half.is_dir(), "the copy began");
    mode(0o644).expect("mode");

    let mut project = project.next(&dir);
    let (_, workspace) = project.prepared(true, &["vendor/bin/pint"]).expect("ready");
    let work = project.process.found.dir.join("work");
    assert_eq!(workspace.trusted, work.join("trusted-e2"));
    assert_eq!(read(&workspace, TOOL).as_deref(), Some("folder"));
    assert_eq!(read(&workspace, INSTALLED).as_deref(), Some(LIST));
    assert_eq!(project.process.phases(), ["started", "base_frozen"]);
}

/// The task is wrong then, whatever the folder has. The packages would be copied for nothing.
#[test]
fn a_test_that_the_copy_leaves_out_is_refused_before_the_packages() {
    let dir = Dir::new("setup-packages-required");
    let mut project = Project::new(&dir, &["tests/target/aim.rs"]);
    let task = std::fs::read(&project.process.options.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&task).expect("json");
    task["required_tests"] = json!(["tests/**"]);
    std::fs::write(&project.process.options.task, task.to_string()).expect("write");
    let error = project.prepared(true, &["vendor/bin/pint"]);
    let error = error.map(|_| ()).expect_err("refused").to_string();
    let begin = "required_tests selects tests/target/aim.rs. ";
    assert!(error.starts_with(begin), "{error}");
    let copy = project.process.found.dir.join("work/trusted-e1/vendor");
    assert!(!copy.exists(), "nothing was copied");
}
