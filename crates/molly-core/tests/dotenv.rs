//! A run never has a `.env` of its repository. So no check can print a value from one, and
//! none reaches the model, the journal or the evidence.

mod support;

use std::path::Path;
use std::process::Stdio;

use molly_run::materialize;
use molly_verify::{Outcome, Request, Task, scratch_dir, verify};
use serde_json::{Value, json};
use support::files::with_own_files;
use support::{
    FIXED, FIXED_FILES, FakeOllama, Reply, Run, WRONG, fake_ollama, fixtures, kill_9, wait_until,
};

/// No name of a variable and no shape gives this value away.
const VALUE: &str = "only-in-the-dotenv-file";

/// What a run writes to stderr when it left out these files.
fn warning(files: &str) -> String {
    format!(
        "repo.warn: left out {files}. A run works without the .env files of its repository, so that no value in them reaches the model or the evidence, and without the links in its vendor/. A check that needs one of them fails.\n"
    )
}

/// A run of its own copy of the fixture, with a `.env` at each path and these changes to
/// its task.
fn run_with(
    run_id: &'static str,
    model: &FakeOllama,
    files: &[&str],
    change: impl FnOnce(&mut Value),
) -> Run {
    let run = with_own_files(Run::new(run_id, &model.url));
    for file in files {
        let path = run.task.with_file_name("calc").join(file);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, format!("APP_NAME=calc\nDB_USER={VALUE}\n")).expect("write");
    }
    let task = std::fs::read(&run.task).expect("task.json");
    let mut task: Value = serde_json::from_slice(&task).expect("json");
    change(&mut task);
    std::fs::write(&run.task, task.to_string()).expect("task.json");
    run
}

/// The exit code of the run and what it writes to stderr.
fn finish(run: &Run) -> (Option<i32>, String) {
    let output = run.command().output().expect("molly-core run");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.code(), after_notice(&stderr))
}

/// Stderr after the line every run without a hand-off starts with.
fn after_notice(stderr: &str) -> String {
    let (first, rest) = stderr.split_once('\n').unwrap_or((stderr, ""));
    assert!(
        first.starts_with("molly-core run: no gate ran."),
        "{stderr}"
    );
    rest.to_owned()
}

/// No file below `dir` holds the value.
fn assert_without_value(dir: &Path) {
    for entry in std::fs::read_dir(dir).expect("directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            assert_without_value(&path);
        } else {
            let bytes = std::fs::read(&path).expect("file");
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains(VALUE), "{} {text}", path.display());
        }
    }
}

/// The check always fails, so both repair prompts show its output, also the one after a patch
/// that passes the other check.
#[test]
fn a_check_that_prints_a_dotenv_file_finds_none() {
    for file in [".env", "config/.env"] {
        let model = fake_ollama(vec![Reply::Answer(WRONG), Reply::Answer(FIXED)]);
        let run = run_with("printed", &model, &[file], |task| {
            let checks = task["verification"].as_array_mut().expect("checks");
            checks.insert(0, json!({"cmd": ["cat", file], "timeout_s": 10}));
        });
        assert_eq!(finish(&run), (Some(1), warning(file)));

        let prompts = model.prompts.lock().expect("lock").join("\n");
        assert_eq!(model.hits(), 3, "{prompts}");
        let missing = format!("cat: {file}: No such file or directory");
        assert_eq!(prompts.matches(&missing).count(), 2, "{prompts}");
        assert!(!prompts.contains(VALUE), "{prompts}");
        assert!(!prompts.contains("repo.warn"), "{prompts}");

        let path = run.root.join("evidence/printed/verdict.json");
        let verdict = std::fs::read_to_string(path).expect("verdict.json");
        assert!(verdict.contains(&missing), "{verdict}");
        assert!(!verdict.contains("repo.warn"), "{verdict}");
        assert_without_value(&run.state());
        assert_without_value(&run.root.join("evidence"));
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// The line comes when the repository is copied. The next process finds the copy. Build
/// output is left out too, but that is no news.
#[test]
fn the_files_that_were_left_out_are_said_once() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let files = ["tests/.env", ".env", "a/b/.env", "target/.env"];
    let run = run_with("said-once", &model, &files, |_| {});
    let mut first = run.command();
    first.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut first = first.spawn().expect("spawn molly-core");
    wait_until("the first request", || model.hits() == 1);
    kill_9(&mut first);
    let stderr = std::io::read_to_string(first.stderr.take().expect("stderr"));
    assert_eq!(
        after_notice(&stderr.expect("text")),
        warning(".env, a/b/.env, tests/.env"),
        "before the model answers"
    );

    run.expire_lease();
    assert_eq!(finish(&run), (Some(0), String::new()), "the next process");
    assert_eq!(finish(&run), (Some(0), String::new()), "a replay");
    let _ = std::fs::remove_dir_all(&run.root);
}

/// The links in the `vendor/` at the root are left out and said like a `.env`.
#[test]
fn a_link_in_vendor_is_said_too() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = run_with("linked", &model, &["vendor/a/.env", ".env"], |_| {});
    let link = run.task.with_file_name("calc/vendor/linked");
    std::os::unix::fs::symlink("a", link).expect("link");
    let said = warning(".env, vendor/a/.env, vendor/linked");
    assert_eq!(finish(&run), (Some(0), said));
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn a_task_that_may_change_a_file_that_the_copy_leaves_out_is_refused() {
    for (files, named) in [
        (vec![".env"], ".env"),
        (vec!["src/lib.rs", "config/.env"], "config/.env"),
        (vec!["src/target/aim.rs"], "src/target/aim.rs"),
    ] {
        let model = fake_ollama(vec![Reply::Answer(FIXED)]);
        let run = run_with("refused", &model, &[named], |task| {
            task["authorized_files"] = json!(files);
        });
        let message = format!(
            "authorized_files names {named}. A run works without the .env files and the target directories of its repository, so it cannot change this one.\n"
        );
        assert_eq!(finish(&run), (Some(1), message));
        assert_eq!((model.hits(), model.warmups()), (0, 0));
        assert!(!run.state().exists());
        let _ = std::fs::remove_dir_all(&run.root);
    }
}

/// The task may name a pattern that could match a `.env`, and it may protect one.
#[test]
fn a_task_that_only_protects_a_dotenv_file_runs() {
    // Three authorized entries: the reply is the files envelope (R3).
    let model = fake_ollama(vec![Reply::Answer(FIXED_FILES)]);
    let run = run_with("protected", &model, &[".env"], |task| {
        task["authorized_files"] = json!(["src/lib.rs", "config/**", ".env.example"]);
        task["protected"] = json!(["tests/**", ".env"]);
    });
    assert_eq!(finish(&run), (Some(0), warning(".env")));
    let _ = std::fs::remove_dir_all(&run.root);
}

#[test]
fn a_patch_that_makes_a_protected_dotenv_file_is_refused() {
    let root = scratch_dir("dotenv-patch");
    let repo = root.join("repo");
    let base = materialize(&fixtures().join("calc"), &repo).expect("base");
    let task = Task {
        id: "t".to_owned(),
        authorized_files: vec![".env".to_owned()],
        protected: vec![".env".to_owned()],
        required_tests: None,
        verification: Vec::new(),
    };
    let verdict = verify(&Request {
        repo: &repo,
        frozen_base: &base,
        candidate_base: &base,
        diff: b"diff --git a/.env b/.env\nnew file mode 100644\n--- /dev/null\n+++ b/.env\n@@ -0,0 +1 @@\n+A=b\n",
        task: &task,
        scratch: &root,
        tools: &molly_verify::NO_TOOLS,
    });
    assert_eq!(verdict.outcome, Outcome::Fail);
    assert_eq!(verdict.blockers, ["protected_path: .env"]);
    let _ = std::fs::remove_dir_all(&root);
}
