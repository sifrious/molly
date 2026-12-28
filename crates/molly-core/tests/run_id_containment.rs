//! A task id is untrusted input and must not choose where a run writes (MME-9517).
//!
//! The run id derived from the task id names a directory under `--evidence`. A task id
//! such as `../../escaped` used to be joined into that path as written. These tests run
//! the real binary on a task file with a hostile `id` and check that it refuses, exits
//! non-zero, and creates nothing outside the evidence root or inside an existing
//! directory the id points at. No model is needed: the refusal comes first.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1")
}

struct Sandbox {
    root: PathBuf,
    tag: String,
}

impl Sandbox {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let tag = format!("{label}{}x{nanos}", std::process::id());
        let root = std::env::temp_dir().join(format!("molly-contain-{tag}"));
        std::fs::create_dir_all(root.join("evidence")).expect("evidence root");
        Self { root, tag }
    }

    fn evidence(&self) -> PathBuf {
        self.root.join("evidence")
    }

    /// Write a task file whose `id` is `id`, pointing at the real fixture repository.
    fn task(&self, id: &str) -> PathBuf {
        let mut task: Value = serde_json::from_slice(
            &std::fs::read(fixtures().join("task.json")).expect("read task"),
        )
        .expect("task json");
        task["id"] = Value::String(id.to_owned());
        task["repo"] = Value::String(fixtures().join("calc").to_string_lossy().into_owned());
        let path = self.root.join("task.json");
        std::fs::write(&path, serde_json::to_vec(&task).expect("json")).expect("write task");
        path
    }

    fn state(&self) -> PathBuf {
        self.root.join("state")
    }

    fn run(&self, id: &str) -> Output {
        self.run_with(id, &[])
    }

    fn run_with(&self, id: &str, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_molly-core"))
            .env("MOLLY_HOME", self.root.join("molly-home")) // ledger of this test only, not ~/.molly
            .args(["run", "--task"])
            .arg(self.task(id))
            .arg("--workflow")
            .arg(fixtures().join("workflow.yaml"))
            .arg("--evidence")
            .arg(self.evidence())
            .arg("--state")
            .arg(self.state())
            .args(extra)
            // Nothing listens here; a refusal must come before any model request.
            .args(["--ollama", "http://127.0.0.1:9"])
            // Not created: `assert_refused` lists this folder, and a refusal comes before the
            // task is bound.
            .env("MOLLY_HOME", self.root.join("molly-home"))
            .output()
            .expect("molly-core runs")
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn assert_refused(&self, output: &Output, what: &str) {
        assert!(
            !output.status.success(),
            "{what}: must exit non-zero\n{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("task id"),
            "{what}: says why\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            Self::names(&self.evidence()).is_empty(),
            "{what}: nothing in the evidence root: {:?}",
            Self::names(&self.evidence())
        );
        // The state root is never made for a refused run, and nothing is made beside it.
        let mut expected = vec!["evidence".to_owned(), "task.json".to_owned()];
        if self.root.join("victim").exists() {
            expected.push("victim".to_owned());
        }
        expected.sort();
        assert_eq!(
            Self::names(&self.root),
            expected,
            "{what}: nothing beside the evidence root"
        );
    }
}

#[test]
fn a_task_id_that_climbs_out_of_the_root_is_refused() {
    let sandbox = Sandbox::new("climb");
    let id = format!("../../escaped-by-task-id-{}", sandbox.tag);
    let output = sandbox.run(&id);
    sandbox.assert_refused(&output, "../../escaped");

    // The old behaviour wrote to <evidence>/../../escaped-<tag>-<hash>.
    let temp = std::env::temp_dir();
    let leaked: Vec<String> = Sandbox::names(&temp)
        .into_iter()
        .filter(|name| name.starts_with(&format!("escaped-by-task-id-{}", sandbox.tag)))
        .collect();
    assert!(leaked.is_empty(), "escaped the root: {leaked:?}");
}

#[test]
fn a_task_id_with_a_parent_segment_is_refused() {
    let sandbox = Sandbox::new("parent");
    let output = sandbox.run("../x");
    sandbox.assert_refused(&output, "../x");
}

#[test]
fn a_task_id_with_a_separator_is_refused() {
    let sandbox = Sandbox::new("sep");
    let output = sandbox.run("a/b");
    sandbox.assert_refused(&output, "a/b");
}

#[test]
fn a_task_id_with_a_trailing_slash_is_refused() {
    let sandbox = Sandbox::new("trail");
    let output = sandbox.run("m1-fix-add/");
    sandbox.assert_refused(&output, "trailing slash");
}

#[test]
fn a_task_id_pointing_into_an_existing_directory_is_refused_and_leaves_it_untouched() {
    let sandbox = Sandbox::new("victim");
    let victim = sandbox.root.join("victim");
    std::fs::create_dir_all(&victim).expect("victim dir");
    std::fs::write(victim.join("keep.txt"), "mine").expect("sentinel");

    let output = sandbox.run("../victim/");
    sandbox.assert_refused(&output, "../victim/");

    assert_eq!(
        Sandbox::names(&victim),
        ["keep.txt"],
        "victim directory untouched"
    );
    assert_eq!(
        std::fs::read_to_string(victim.join("keep.txt")).expect("read"),
        "mine"
    );
}

#[test]
fn an_awkward_but_harmless_task_id_is_made_safe_and_stays_in_the_root() {
    let sandbox = Sandbox::new("safe");
    let output = sandbox.run("Fix Add!");
    // No model is reachable, so the verdict is NOT_RUN. What matters is where it wrote.
    let summary: Value = serde_json::from_slice(&output.stdout).expect("summary json");
    assert_eq!(summary["verdict"], "NOT_RUN");

    let names = Sandbox::names(&sandbox.evidence());
    assert_eq!(names.len(), 1, "one bundle: {names:?}");
    // The state root holds the run's folder and the per-task leases (integration decision 16),
    // nothing else.
    let mut state = Sandbox::names(&sandbox.state());
    assert_eq!(
        state.first().map(String::as_str),
        Some(".task-leases"),
        "{state:?}"
    );
    state.remove(0);
    assert_eq!(state, names, "state matches the bundle");
    assert!(names[0].starts_with("fix-add-"), "{names:?}");
    assert!(
        names[0]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "{names:?}"
    );
}

#[test]
fn an_explicit_run_id_that_is_a_path_is_refused_and_creates_nothing() {
    for bad in ["../x", "a/b", "../victim/", "..", "UPPER", ""] {
        let sandbox = Sandbox::new("explicit");
        let victim = sandbox.root.join("victim");
        std::fs::create_dir_all(&victim).expect("victim dir");

        let output = sandbox.run_with("m1-fix-add", &["--run-id", bad]);

        assert!(!output.status.success(), "{bad:?} must exit non-zero");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("run id"),
            "{bad:?}: says why\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(Sandbox::names(&sandbox.evidence()).is_empty(), "{bad:?}");
        assert!(!sandbox.state().exists(), "{bad:?}: no state root made");
        assert!(
            Sandbox::names(&victim).is_empty(),
            "{bad:?}: victim untouched"
        );
    }
}

#[test]
fn an_explicit_run_id_naming_a_directory_that_is_not_a_run_is_refused() {
    let sandbox = Sandbox::new("notarun");
    let other = sandbox.state().join("precious");
    std::fs::create_dir_all(&other).expect("directory");
    std::fs::write(other.join("keep.txt"), "mine").expect("sentinel");

    let output = sandbox.run_with("m1-fix-add", &["--run-id", "precious"]);

    assert!(!output.status.success(), "must exit non-zero");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("holds no run"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(Sandbox::names(&other), ["keep.txt"], "directory untouched");
    assert!(Sandbox::names(&sandbox.evidence()).is_empty());
}

#[test]
fn an_explicit_run_id_cannot_write_into_an_existing_evidence_directory() {
    let sandbox = Sandbox::new("evidence");
    let taken = sandbox.evidence().join("fresh-run");
    std::fs::create_dir_all(&taken).expect("directory");
    std::fs::write(taken.join("keep.txt"), "mine").expect("sentinel");

    let output = sandbox.run_with("m1-fix-add", &["--run-id", "fresh-run"]);

    assert!(!output.status.success(), "must exit non-zero");
    assert_eq!(Sandbox::names(&taken), ["keep.txt"], "directory untouched");
    assert!(
        !sandbox.state().join("fresh-run").exists(),
        "refused before state was made"
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_run_directory_is_refused() {
    let sandbox = Sandbox::new("symlink");
    let elsewhere = sandbox.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("target");
    std::fs::create_dir_all(sandbox.state()).expect("state root");
    std::os::unix::fs::symlink(&elsewhere, sandbox.state().join("linked")).expect("symlink");

    let output = sandbox.run_with("m1-fix-add", &["--run-id", "linked"]);

    assert!(!output.status.success(), "must exit non-zero");
    assert!(
        Sandbox::names(&elsewhere).is_empty(),
        "link target untouched"
    );
}

#[test]
fn a_stray_write_atomic_tmp_does_not_block_resume() {
    let sandbox = Sandbox::new("straytmp");
    // First start creates a real run (no model, so NOT_RUN) under an explicit id.
    let first = sandbox.run_with("m1-fix-add", &["--run-id", "fresh-run"]);
    let summary: Value = serde_json::from_slice(&first.stdout).expect("summary");
    assert_eq!(summary["verdict"], "NOT_RUN");
    let dir = sandbox.state().join("fresh-run");
    assert!(
        dir.join("journal.jsonl").is_file(),
        "the journal was written"
    );
    std::fs::write(dir.join(".lease.json.4242.tmp"), "leftover").expect("plant tmp");

    let output = sandbox.run_with("m1-fix-add", &["--run-id", "fresh-run"]);

    assert_eq!(
        output.status.code(),
        Some(3),
        "resume must not be refused\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let replay: Value = serde_json::from_slice(&output.stdout).expect("replay");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["verdict"], "NOT_RUN");
}

#[test]
fn a_directory_that_holds_only_run_file_names_is_refused() {
    let sandbox = Sandbox::new("onlynames");
    let dir = sandbox.state().join("fresh-run");
    std::fs::create_dir_all(&dir).expect("directory");
    std::fs::write(dir.join("task.json"), "{\"id\":\"leave-me\"}").expect("task");
    std::fs::write(dir.join("workflow.yaml"), "name: leave-me\n").expect("workflow");

    let output = sandbox.run_with("m1-fix-add", &["--run-id", "fresh-run"]);

    assert!(!output.status.success(), "must exit non-zero");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("holds no run"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("task.json")).expect("task"),
        "{\"id\":\"leave-me\"}",
        "task.json was not overwritten"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("workflow.yaml")).expect("workflow"),
        "name: leave-me\n",
        "workflow.yaml was not overwritten"
    );
    assert!(Sandbox::names(&sandbox.evidence()).is_empty());
}

#[test]
fn a_planted_tmp_without_a_journal_is_treated_as_an_empty_start() {
    let sandbox = Sandbox::new("tmponly");
    let dir = sandbox.state().join("fresh-run");
    std::fs::create_dir_all(&dir).expect("directory");
    std::fs::write(dir.join(".lease.json.4242.tmp"), "leftover").expect("plant tmp");

    let output = sandbox.run_with("m1-fix-add", &["--run-id", "fresh-run"]);

    let summary: Value = serde_json::from_slice(&output.stdout).expect("summary");
    assert_eq!(summary["verdict"], "NOT_RUN", "{summary}");
    assert!(
        dir.join("journal.jsonl").is_file(),
        "the run was allowed to start"
    );
}
