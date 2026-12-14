//! What `load_task` refuses. A task that the verifier would refuse is refused here already,
//! before a model works on it for nothing.

use std::path::{Path, PathBuf};

use molly_run::{Options, RunError, load_task, run};
use molly_verify::{Kind, scratch_dir, verification_problems};
use serde_json::{Value, json};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1")
}

/// A directory with the fixture task in it, changed in one place.
struct Written(PathBuf);

impl Written {
    fn new(label: &str, verification: &Value) -> Self {
        Self::with(label, "verification", verification)
    }

    /// The fixture task with another value for this key.
    fn with(label: &str, key: &str, value: &Value) -> Self {
        let dir = scratch_dir(&format!("task-{label}"));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let text = std::fs::read(fixture().join("task.json")).expect("task.json");
        let mut task: Value = serde_json::from_slice(&text).expect("json");
        task[key] = value.clone();
        std::fs::write(dir.join("task.json"), task.to_string()).expect("write");
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        self.0.join("task.json")
    }

    /// The message of the error, without the path of the file that begins it.
    fn refused(&self) -> String {
        let error = match load_task(&self.path()) {
            Err(RunError::Task(message)) => message,
            other => panic!("{other:?}"),
        };
        let path = format!("{}: ", self.path().display());
        error.strip_prefix(&path).expect(&error).to_owned()
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test() -> Value {
    json!({"cmd": ["cargo", "test", "--offline"], "timeout_s": 180})
}

fn gate(text: &str) -> Value {
    let cmd: Vec<&str> = text.split(' ').collect();
    json!({"cmd": cmd, "timeout_s": 180, "kind": "gate"})
}

#[test]
fn a_task_with_tests_and_known_gates_is_loaded() {
    let list = json!([
        gate("cargo fmt --all --check"),
        test(),
        gate("cargo clippy -- -D warnings")
    ]);
    let (task, _) = load_task(&Written::new("gates", &list).path()).expect("task");
    let kinds: Vec<Kind> = task.verification.iter().map(|entry| entry.kind).collect();
    assert_eq!(kinds, [Kind::Gate, Kind::Test, Kind::Gate]);
    assert_eq!(task.verification[1].cmd, ["cargo", "test", "--offline"]);
    assert_eq!(task.verification[1].timeout_s, 180);
}

/// Its verdict is REVIEW_REQUIRED at best, which the verifier says and not the loader.
#[test]
fn a_task_with_only_gates_is_loaded() {
    let list = json!([gate("cargo fmt --check")]);
    assert!(load_task(&Written::new("only-gates", &list).path()).is_ok());
}

/// The text is the one of the verifier, so there is one rule.
#[test]
fn a_wrong_gate_refuses_the_task_with_every_reason() {
    let gates = json!([gate("cargo fmt"), gate("cargo clippy --fix")]);
    let problems = verification_problems(&serde_json::from_value::<Vec<_>>(gates).expect("list"));
    assert_eq!(problems.len(), 2);
    let list = json!([test(), gate("cargo fmt"), gate("cargo clippy --fix")]);
    assert_eq!(Written::new("wrong", &list).refused(), problems.join("; "));
}

/// The verifier cannot read such an entry. Without this check that came out only after the
/// model had worked.
#[test]
fn an_entry_that_is_no_command_refuses_the_task() {
    for (entry, says) in [
        (json!("cargo test"), "expected struct VerificationCommand"),
        (json!({"timeout_s": 1}), "missing field `cmd`"),
        (json!({"cmd": ["cargo"]}), "missing field `timeout_s`"),
        (json!({"cmd": "cargo test", "timeout_s": 1}), "a sequence"),
        (json!({"cmd": ["cargo"], "timeout_s": -1}), "expected u64"),
        (
            json!({"cmd": ["cargo"], "timeout_s": 1, "kind": "gates"}),
            "unknown variant `gates`",
        ),
        (
            json!({"cmd": ["cargo"], "timeout_s": 1, "type": "gate"}),
            "unknown field `type`",
        ),
    ] {
        let message = Written::new("entry", &json!([test(), entry])).refused();
        assert!(message.contains(says), "{entry}: {message}");
    }
}

/// What `load_task` says about the fixture task with this value. Several tests ask this at the
/// same moment, so the directory has the name of the test.
fn message(key: &str, value: &Value) -> Option<String> {
    let test = std::thread::current();
    let label = test.name().unwrap_or("paths");
    match load_task(&Written::with(label, key, value).path()) {
        Ok(_) => None,
        Err(RunError::Task(message)) => Some(message),
        Err(other) => panic!("{other:?}"),
    }
}

/// The model sees the file that it rewrites, and a run writes the reply before it asks the
/// verifier. A pattern of `protected` with such a path matches nothing and protects nothing.
#[test]
fn a_path_that_leaves_the_repository_refuses_the_task() {
    for path in [
        "/etc/hosts",
        "../other/notes.rs",
        "src/../../notes.rs",
        "src/../src/lib.rs",
        "./src/lib.rs",
    ] {
        let expected = format!(
            "{path} is not inside the repository. A path in authorized_files or protected starts at the top of the repository, like src/lib.rs, without ./ or ../ in it."
        );
        for (key, value) in [
            ("authorized_files", json!([path])),
            ("authorized_files", json!(["src/lib.rs", path])),
            ("protected", json!(["tests/**", path])),
        ] {
            assert_eq!(
                message(key, &value),
                Some(expected.clone()),
                "{key} {value}"
            );
        }
    }
}

/// The verifier refuses every patch for these, also when the task names them. A `.git` that a
/// run writes would lead Git to another repository. A file in the `vendor/` at the root gets
/// this answer too, and not that the copy leaves it out: nobody has looked at the disk yet.
#[test]
fn an_authorized_file_that_decides_how_the_code_is_built_refuses_the_task() {
    for path in [
        "build.rs",
        "crates/a/Cargo.toml",
        ".git",
        ".GIT/config",
        "vendor/acme/linked/Tool.php",
        "Vendor/acme/target/Tool.php",
        "vendor/acme/.env",
    ] {
        let expected = format!(
            "authorized_files names {path}. It decides how the code is built or checked out, so the verifier refuses every patch for it."
        );
        for value in [json!([path]), json!(["src/lib.rs", path])] {
            assert_eq!(message("authorized_files", &value), Some(expected.clone()));
        }
        assert_eq!(message("protected", &json!([path])), None, "{path}");
    }
}

/// The copy of the repository has no such file, so a run would take an old one for a new one.
/// The name alone decides it: a directory named `target`, and a file named `.env`.
#[test]
fn an_authorized_file_that_the_copy_leaves_out_refuses_the_task() {
    for path in [
        "target/a.rs",
        "src/target/aim.rs",
        "src/target/deep/aim.rs",
        ".env",
        "config/.env",
    ] {
        let expected = format!(
            "authorized_files names {path}. A run works without the .env files and the target directories of its repository, so it cannot change this one."
        );
        for value in [json!([path]), json!(["src/lib.rs", path])] {
            assert_eq!(message("authorized_files", &value), Some(expected.clone()));
        }
        assert_eq!(message("protected", &json!([path])), None, "{path}");
    }
}

#[test]
fn a_task_with_paths_inside_the_repository_is_loaded() {
    let files = json!(["src/new/file.rs", "app/..rs", ".github/a.rs/b.rs"]);
    assert!(message("authorized_files", &files).is_some(), ".github");
    let files = json!([
        "src/new/file.rs",
        "app/..rs",
        "src/target",
        "src/target.rs",
        "src/targets/a.rs",
        ".env/a.rs",
        ".env.example",
    ]);
    assert_eq!(message("authorized_files", &files), None);
    let patterns = json!(["tests/**", "src/a/tests.rs", "Cargo.toml", ".github/**"]);
    assert_eq!(message("protected", &patterns), None);
}

/// Port 1 answers nobody, so a run that asked the model would end in `NOT_RUN` and leave a
/// state directory.
#[test]
fn a_run_with_a_wrong_gate_ends_before_it_starts() {
    let written = Written::new("run", &json!([test(), gate("cargo test")]));
    let state_root = written.0.join("state");
    let result = run(&Options {
        task: written.path(),
        workflow: fixture().join("workflow.yaml"),
        evidence_root: written.0.join("evidence"),
        verifier: PathBuf::from("no-verifier"),
        ollama_url: "http://127.0.0.1:1".to_owned(),
        state_root: state_root.clone(),
        run_id: None,
        lease_ttl_ms: 60_000,
        tracker: None,
    });
    let error = result.expect_err("refused").to_string();
    assert!(error.contains("gate_refused: cargo test ("), "{error}");
    assert!(!state_root.exists());
}

#[test]
fn the_tasks_of_the_fixtures_are_loaded() {
    for name in ["task.json", "words-task.json", "locked-task.json"] {
        let (task, _) = load_task(&fixture().join(name)).expect(name);
        assert!(
            task.verification
                .iter()
                .all(|entry| entry.kind == Kind::Test)
        );
    }
}
