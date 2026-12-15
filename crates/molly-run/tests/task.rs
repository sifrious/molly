//! What `load_task` refuses. A task that the verifier would refuse is refused here already,
//! before a model works on it for nothing.

use std::path::{Path, PathBuf};

use molly_run::{Options, RunError, Summary, load_task, run};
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
        "../.git/config",
    ] {
        let expected = format!(
            "{path} is not inside the repository. A path in authorized_files, protected, required_tests or references starts at the top of the repository, like src/lib.rs, without ./ or ../ in it."
        );
        for (key, value) in [
            ("authorized_files", json!([path])),
            ("authorized_files", json!(["src/lib.rs", path])),
            ("protected", json!(["tests/**", path])),
            ("required_tests", json!(["tests/arith.rs", path])),
            ("references", json!([{"path": path}])),
            (
                "references",
                json!([{"path": "tests/a.rs"}, {"path": path, "lines": "1-2"}]),
            ),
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

/// A task without the list is as old as every task before it. An empty list is another thing:
/// it requires no test.
#[test]
fn a_task_can_say_which_of_its_protected_tests_have_to_run() {
    let required = |label: &str, value: &Value| {
        let written = Written::with(label, "required_tests", value);
        load_task(&written.path()).expect("task").0.required_tests
    };
    let some = json!(["tests/arith.rs", "tests/**", "tests/Unit/**", "Cargo.toml"]);
    let given = ["tests/arith.rs", "tests/**", "tests/Unit/**", "Cargo.toml"];
    assert_eq!(
        required("required", &some),
        Some(given.map(str::to_owned).to_vec())
    );
    assert_eq!(required("required-none", &json!([])), Some(Vec::new()));

    let (task, _) = load_task(&fixture().join("task.json")).expect("task");
    assert_eq!(task.required_tests, None);
}

/// Such a test could be changed by a patch, and then it says nothing.
#[test]
fn a_required_test_that_is_not_protected_refuses_the_task() {
    for entry in ["src/lib.rs", "src/**", "testsuite/a.rs", "**"] {
        let expected = format!(
            "required_tests names {entry}, and no entry of protected covers it. A test that has to run must be protected, so that no patch can change it."
        );
        for value in [json!([entry]), json!(["tests/arith.rs", entry])] {
            assert_eq!(message("required_tests", &value), Some(expected.clone()));
        }
    }
}

/// No run has such a file. An empty path names none, and Git keeps nothing of a `.git` directory
/// in a commit, in any case of letters. Before, a run asked the model about a task whose entry
/// protected nothing, or it ended later with a message that had no path in it.
#[test]
fn an_empty_path_or_one_in_git_refuses_the_task() {
    let empty = "A path in authorized_files, protected, required_tests or references is empty. It names a file of the repository from its top, like src/lib.rs.";
    let in_git = |path: &str| {
        format!(
            "{path} names a .git directory, and the frozen base of a run has no file in one. A path in authorized_files, protected, required_tests or references names a file of the repository, like src/lib.rs."
        )
    };
    for (path, expected) in [
        ("", empty.to_owned()),
        (".git", in_git(".git")),
        (".git/config", in_git(".git/config")),
        (".GIT/config", in_git(".GIT/config")),
        ("src/.git/x.rs", in_git("src/.git/x.rs")),
        ("src/.Git/x", in_git("src/.Git/x")),
        ("tests/.Git/hooks/a.rs", in_git("tests/.Git/hooks/a.rs")),
    ] {
        for (key, value) in [
            ("authorized_files", json!([path])),
            ("authorized_files", json!(["src/lib.rs", path])),
            ("protected", json!(["tests/**", path])),
            ("required_tests", json!(["tests/arith.rs", path])),
            ("references", json!([{"path": path}])),
            (
                "references",
                json!([{"path": "tests/a.rs"}, {"path": path, "lines": "1-2"}]),
            ),
        ] {
            assert_eq!(
                message(key, &value),
                Some(expected.clone()),
                "{key} {value}"
            );
        }
    }
    for pattern in [".git/**", "src/.git/**"] {
        for key in ["protected", "required_tests"] {
            assert_eq!(
                message(key, &json!(["tests/**", pattern])),
                Some(in_git(pattern)),
                "{key} {pattern}"
            );
        }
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
        "src/x.git/a.rs",
        "src/a.git",
    ]);
    assert_eq!(message("authorized_files", &files), None);
    let patterns = json!([
        "tests/**",
        "src/a/tests.rs",
        "Cargo.toml",
        ".github/**",
        ".gitignore",
        "src/.gitkeep",
        "src/x.git/**",
        "   ",
    ]);
    assert_eq!(message("protected", &patterns), None);
    let references = json!([
        {"path": ".gitignore"},
        {"path": ".github/workflows/ci.yml"},
        {"path": "src/x.git/a.rs"},
        {"path": ".git.rs"},
    ]);
    assert_eq!(message("references", &references), None);
}

/// Start a run of the task. Port 1 answers nobody, so a run that asked the model would end in
/// `NOT_RUN` and leave a state directory.
fn started(written: &Written, state_root: &Path) -> Result<Summary, RunError> {
    run(&Options {
        task: written.path(),
        workflow: fixture().join("workflow.yaml"),
        evidence_root: written.0.join("evidence"),
        verifier: PathBuf::from("no-verifier"),
        ollama_url: "http://127.0.0.1:1".to_owned(),
        state_root: state_root.to_path_buf(),
        run_id: None,
        lease_ttl_ms: 60_000,
        tracker: None,
    })
}

#[test]
fn a_run_with_a_wrong_gate_ends_before_it_starts() {
    let written = Written::new("run", &json!([test(), gate("cargo test")]));
    let state_root = written.0.join("state");
    let error = started(&written, &state_root)
        .expect_err("refused")
        .to_string();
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

/// These two went on to the model before: the entry of `protected` protected nothing, and the
/// second authorized file was never shown or written.
#[test]
fn a_run_with_an_empty_path_or_one_in_git_ends_before_it_starts() {
    for (key, value, says) in [
        (
            "protected",
            json!(["tests/**", ".git/config"]),
            ".git/config names a .git directory, ",
        ),
        (
            "authorized_files",
            json!(["src/lib.rs", ""]),
            "A path in authorized_files, protected, required_tests or references is empty. ",
        ),
    ] {
        let written = Written::with("run-path", key, &value);
        let error = started(&written, &written.0.join("state")).expect_err("refused");
        assert!(error.to_string().starts_with(says), "{key}: {error}");
        let left: Vec<_> = std::fs::read_dir(&written.0)
            .expect("dir")
            .flatten()
            .collect();
        assert_eq!(left.len(), 1, "{left:?}: only the task");
    }
}

#[test]
fn a_run_with_a_required_test_that_is_not_protected_ends_before_it_starts() {
    let written = Written::with("run-required", "required_tests", &json!(["src/lib.rs"]));
    let state_root = written.0.join("state");
    let error = started(&written, &state_root).expect_err("refused");
    assert!(
        error
            .to_string()
            .starts_with("required_tests names src/lib.rs, "),
        "{error}"
    );
    assert!(!state_root.exists());
}
