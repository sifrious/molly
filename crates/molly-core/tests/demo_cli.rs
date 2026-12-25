//! `molly-core demo` on fresh Git checkouts: the files `php artisan molly:demo` writes, the
//! `.gitignore` entry, the saved task, the transcript and the JSON payload, a second run that
//! keeps everything, the refusals before anything is written, the Rust target, and `--render`.

mod demo_support;

use std::path::Path;

use demo_support::{
    Temp, checkout, demo_command_source, git, mode, molly, nowdoc_after, php_const, php_runs,
    repo_root, sha256_hex, stderr, stdout,
};
use serde_json::Value;

const KEYS: [&str; 8] = [
    "status",
    "task",
    "task_id",
    "prompt",
    "allowed_write_paths",
    "protected_paths",
    "created",
    "next",
];

fn demo(workspace: &Temp, home: &Temp, extra: &[&str]) -> std::process::Output {
    let mut args = vec!["demo", "--workspace", workspace.text()];
    args.extend_from_slice(extra);
    molly(&workspace.path, &home.path, &args, &[])
}

fn payload(output: &std::process::Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{}", stderr(output));
    serde_json::from_str(&stdout(output)).expect("one JSON document")
}

fn read(workspace: &Temp, relative: &str) -> String {
    std::fs::read_to_string(workspace.join(relative)).expect(relative)
}

fn record(workspace: &Temp) -> Value {
    serde_json::from_str(&read(workspace, ".molly/tasks/demo-greeting.json")).expect("a record")
}

#[test]
fn the_php_target_writes_what_molly_demo_writes_and_saves_the_task_once() {
    let workspace = checkout("demo-php");
    let home = Temp::new("demo-php-home");
    let source = demo_command_source();

    let first = payload(&demo(&workspace, &home, &["--json"]));
    let keys: Vec<&str> = first
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys, KEYS,
        "the keys of MollyDemoCommand's payload, in its order"
    );
    assert_eq!(first["status"], "ready");
    assert_eq!(first["task"], php_const(&source, "TASK_NAME"));
    assert_eq!(first["prompt"], php_const(&source, "PROMPT"));
    assert_eq!(
        first["allowed_write_paths"][0],
        php_const(&source, "IMPLEMENTATION_PATH")
    );
    assert_eq!(first["protected_paths"][0], php_const(&source, "TEST_PATH"));
    assert_eq!(
        first["created"],
        serde_json::json!({"greeting": true, "test": true, "task": true})
    );
    let task_id = first["task_id"].as_str().expect("an ID").to_owned();
    assert_eq!(task_id.len(), 36, "{task_id}");

    // Byte for byte the nowdocs of MollyDemoCommand.
    let greeting = read(&workspace, "app/Greeting.php");
    let test = read(&workspace, "tests/Feature/GreetingTest.php");
    assert_eq!(
        greeting,
        nowdoc_after(&source, "function ensureGreetingStub")
    );
    assert_eq!(test, nowdoc_after(&source, "function ensureGreetingTest"));
    assert_eq!(read(&workspace, ".gitignore"), "/vendor/\n.molly/\n");

    let saved = record(&workspace);
    assert_eq!(saved["schema"], "molly.standalone_task.v1");
    assert_eq!(saved["id"], task_id.as_str());
    assert_eq!(saved["nickname"], "demo-greeting");
    assert_eq!(saved["workspace"], workspace.text());
    assert_eq!(saved["paths"], serde_json::json!(["app/Greeting.php"]));
    assert_eq!(saved["test_path"], "tests/Feature/GreetingTest.php");
    assert_eq!(saved["test_digest"], sha256_hex(test.as_bytes()).as_str());
    assert_eq!(saved["allow_test_edits"], false);
    assert_eq!(mode(&workspace.join(".molly")), 0o700);
    assert_eq!(mode(&workspace.join(".molly/tasks")), 0o700);
    assert_eq!(
        mode(&workspace.join(".molly/tasks/demo-greeting.json")),
        0o600
    );

    // The second run keeps the files and the task.
    std::fs::write(workspace.join("app/Greeting.php"), "<?php // mine\n").expect("edit");
    let second = payload(&demo(&workspace, &home, &["--json"]));
    assert_eq!(
        second["created"],
        serde_json::json!({"greeting": false, "test": false, "task": false})
    );
    assert_eq!(second["task_id"], task_id.as_str());
    assert_eq!(read(&workspace, "app/Greeting.php"), "<?php // mine\n");
    assert_eq!(read(&workspace, ".gitignore"), "/vendor/\n.molly/\n");
    assert_eq!(record(&workspace), saved);
}

#[test]
fn the_transcript_has_molly_demos_notes_then_the_steps_and_outcomes() {
    let workspace = checkout("demo-text");
    let home = Temp::new("demo-text-home");

    let first = demo(&workspace, &home, &[]);
    assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
    let expected = "
 Molly demo task \"demo-greeting\" is ready.

 Request: Return Hello from the greeting helper.

 Molly may change: app/Greeting.php

 Protected Pest test: tests/Feature/GreetingTest.php


What Molly did:
1. Wrote app/Greeting.php and tests/Feature/GreetingTest.php
2. Saved the demo-greeting task in .molly/tasks/demo-greeting.json

Next steps (plain language):
1. Run the protected test. It fails until Molly fills in app/Greeting.php:
   vendor/bin/pest tests/Feature/GreetingTest.php
2. Open an existing Bloom branch, then print the contract (Bloom supplies the three values):
   molly-core bloom-contract demo-greeting --workspace-id=… --branch=… --base-sha=…
Molly never creates a Bloom worktree and never calls cloud from this command.
";
    assert_eq!(stdout(&first), expected);

    // The notes and the blank line after them are what `molly:demo` prints, from its fixture.
    let fixture = std::fs::read_to_string(repo_root().join("tests/Fixtures/tui/demo.txt"))
        .expect("the molly:demo fixture");
    let (php_notes, _) = fixture
        .split_once("Next steps (plain language):")
        .expect("the PHP steps");
    let (rust_notes, _) = expected.split_once("What Molly did:").expect("the steps");
    assert_eq!(rust_notes, php_notes);
    assert!(fixture.ends_with(
        "Molly never creates a Bloom worktree and never calls cloud from this command.\n"
    ));

    let second = stdout(&demo(&workspace, &home, &[]));
    assert!(
        second.contains("1. Kept app/Greeting.php and tests/Feature/GreetingTest.php\n"),
        "{second}"
    );
    assert!(
        second
            .contains("2. Found the saved demo-greeting task in .molly/tasks/demo-greeting.json\n"),
        "{second}"
    );
}

#[test]
fn the_json_next_steps_name_commands_this_binary_can_follow() {
    let workspace = checkout("demo-next");
    let home = Temp::new("demo-next-home");
    let first = payload(&demo(&workspace, &home, &["--json"]));
    assert_eq!(
        first["next"],
        serde_json::json!([
            "vendor/bin/pest tests/Feature/GreetingTest.php",
            format!(
                "In Bloom: Open existing branch… then run molly-core bloom-contract demo-greeting --workspace={} --workspace-id=UUID --branch=BRANCH --base-sha=40CHARSHA",
                workspace.text()
            ),
        ])
    );
    // Non-ASCII is escaped as `writeJson` escapes it.
    assert!(stdout(&demo(&workspace, &home, &["--json"])).contains("branch\\u2026 then"));
}

/// Fails with `code` before writing anything, in both output forms.
fn refuses(workspace: &Path, home: &Temp, envs: &[(&str, &str)], code: &str) -> String {
    let text = workspace.to_str().expect("utf-8 path");
    let plain = molly(&home.path, &home.path, &["demo", "--workspace", text], envs);
    assert_eq!(plain.status.code(), Some(1), "{}", stdout(&plain));
    assert_eq!(stdout(&plain), "");
    assert!(stderr(&plain).contains(code), "{}", stderr(&plain));

    let json = molly(
        &home.path,
        &home.path,
        &["demo", "--workspace", text, "--json"],
        envs,
    );
    assert_eq!(json.status.code(), Some(1));
    let document: Value = serde_json::from_str(&stdout(&json)).expect("an error document");
    assert_eq!(document["status"], "error");
    let message = document["error"].as_str().expect("a message").to_owned();
    assert!(message.starts_with(&format!("{code}: ")), "{message}");
    assert_eq!(stderr(&json).trim_end(), message);
    for written in ["app", "tests", ".molly"] {
        assert!(!workspace.join(written).exists(), "{written} was written");
    }

    message
}

#[test]
fn it_refuses_before_writing_without_git_or_a_commit() {
    let home = Temp::new("demo-refuse-home");

    let plain = Temp::new("demo-not-git");
    let message = refuses(&plain.path, &home, &[], "WORKSPACE_NOT_GIT");
    assert_eq!(
        message,
        format!(
            "WORKSPACE_NOT_GIT: {} is not a Git repository. Run git init and commit your work, then try again.",
            plain.text()
        )
    );
    assert!(!plain.join(".gitignore").exists());

    let empty = Temp::new("demo-no-commit");
    git(&empty.path, &["init", "-q"]);
    let message = refuses(&empty.path, &home, &[], "WORKSPACE_REVISION_MISSING");
    assert_eq!(
        message,
        format!(
            "WORKSPACE_REVISION_MISSING: {} has no commit yet. Commit your work, then try again.",
            empty.text()
        )
    );

    let monorepo = checkout("demo-untracked");
    std::fs::create_dir_all(monorepo.join("backend")).expect("backend");
    let backend = monorepo.join("backend");
    let message = refuses(&backend, &home, &[], "WORKSPACE_REVISION_MISSING");
    assert_eq!(
        message,
        format!(
            "WORKSPACE_REVISION_MISSING: {root}/backend has no files in the HEAD commit of the Git repository at {root}. Run git -C '{root}' add 'backend' && git -C '{root}' commit -m 'Add backend'. Then try again.",
            root = monorepo.text()
        )
    );

    let ignored = checkout("demo-ignored");
    std::fs::create_dir_all(ignored.join("vendor/app")).expect("vendor");
    refuses(&ignored.join("vendor/app"), &home, &[], "WORKSPACE_NOT_GIT");

    let missing = home.join("nowhere");
    let message = refuses(&missing, &home, &[], "WORKSPACE_INVALID");
    assert_eq!(
        message,
        format!(
            "WORKSPACE_INVALID: {} does not exist. Choose an existing project directory.",
            missing.display()
        )
    );

    let committed = checkout("demo-no-git-binary");
    let empty_path = Temp::new("demo-empty-path");
    let message = refuses(
        &committed.path,
        &home,
        &[("PATH", empty_path.text())],
        "GIT_MISSING",
    );
    assert_eq!(
        message,
        format!(
            "GIT_MISSING: Molly needs the git executable, and no git was found on PATH ({}). Install Git or add it to PATH, then run the command again.",
            empty_path.text()
        )
    );
}

#[test]
fn it_adds_molly_to_gitignore_only_when_no_line_names_it() {
    let home = Temp::new("demo-gitignore-home");
    let php = php_runs("it_adds_molly_to_gitignore_only_when_no_line_names_it");
    for (before, after) in [
        ("/vendor/", "/vendor/\n.molly/\n"),
        ("/vendor/\n", "/vendor/\n.molly/\n"),
        ("", "\n.molly/\n"),
        ("/vendor/\n  .molly  \n", "/vendor/\n  .molly  \n"),
        ("\t.molly/\r\n/vendor/\n", "\t.molly/\r\n/vendor/\n"),
        ("a\n\n .molly", "a\n\n .molly"),
        ("x.molly/\n", "x.molly/\n.molly/\n"),
        (".molly/cache\n", ".molly/cache\n.molly/\n"),
        (".molly//\n", ".molly//\n.molly/\n"),
    ] {
        let workspace = checkout("demo-gitignore");
        std::fs::write(workspace.join(".gitignore"), before).expect(".gitignore");
        payload(&demo(&workspace, &home, &["--json"]));
        assert_eq!(read(&workspace, ".gitignore"), after, "{before:?}");
        if php {
            // The pattern of MollyDemoCommand::ensureMollyGitignored, run by PHP.
            let matched = std::process::Command::new("php")
                .args([
                    "-r",
                    r"echo preg_match('/(^|\\n)\\s*\\.molly\\/?\\s*($|\\n)/', $argv[1]);",
                    "--",
                    before,
                ])
                .output()
                .expect("php -r");
            let appended = before != after;
            assert_eq!(
                stdout(&matched),
                if appended { "0" } else { "1" },
                "{before:?}"
            );
        }
    }

    let workspace = checkout("demo-no-gitignore");
    std::fs::remove_file(workspace.join(".gitignore")).expect("removed");
    payload(&demo(&workspace, &home, &["--json"]));
    assert_eq!(read(&workspace, ".gitignore"), ".molly/\n");
}

#[test]
fn a_file_that_cannot_be_written_names_its_path_and_reason() {
    let workspace = checkout("demo-unwritable");
    let home = Temp::new("demo-unwritable-home");
    std::fs::create_dir_all(workspace.join("tests/Feature/GreetingTest.php")).expect("a folder");
    let output = demo(&workspace, &home, &["--json"]);
    assert_eq!(output.status.code(), Some(1));
    let document: Value = serde_json::from_str(&stdout(&output)).expect("an error document");
    let path = workspace.join("tests/Feature/GreetingTest.php");
    assert_eq!(
        document["error"],
        format!(
            "DEMO_FILE_UNWRITABLE: Molly could not write {} (Is a directory). Check free disk space and that {} is writable, then run molly-core demo again.",
            path.display(),
            workspace.join("tests/Feature").display()
        )
    );
    assert!(!workspace.join(".molly/tasks").exists());
}

#[test]
fn the_php_files_are_valid_php_and_the_greeting_starts_empty() {
    if !php_runs("the_php_files_are_valid_php_and_the_greeting_starts_empty") {
        return;
    }
    let workspace = checkout("demo-php-lint");
    let home = Temp::new("demo-php-lint-home");
    payload(&demo(&workspace, &home, &["--json"]));
    for file in ["app/Greeting.php", "tests/Feature/GreetingTest.php"] {
        let lint = std::process::Command::new("php")
            .args(["-l", file])
            .current_dir(&workspace.path)
            .output()
            .expect("php -l");
        assert!(lint.status.success(), "{file}: {}", stdout(&lint));
    }
    let message = std::process::Command::new("php")
        .args([
            "-r",
            "require 'app/Greeting.php'; var_export(App\\Greeting::message());",
        ])
        .current_dir(&workspace.path)
        .output()
        .expect("php -r");
    assert_eq!(stdout(&message), "''");
}

fn cargo_test(workspace: &Temp, target: &Temp) -> std::process::Output {
    std::process::Command::new(env!("CARGO"))
        .args([
            "test",
            "--offline",
            "--quiet",
            "--manifest-path",
            "greeting/Cargo.toml",
        ])
        .current_dir(&workspace.path)
        .env("CARGO_TARGET_DIR", &target.path)
        .output()
        .expect("cargo runs")
}

#[test]
fn the_rust_target_scaffolds_a_crate_whose_protected_test_fails_until_the_greeting_is_written() {
    let workspace = checkout("demo-rust");
    let home = Temp::new("demo-rust-home");
    let build = Temp::new("demo-rust-target");

    let first = payload(&demo(&workspace, &home, &["--target", "rust", "--json"]));
    assert_eq!(
        first["allowed_write_paths"],
        serde_json::json!(["greeting/src/lib.rs"])
    );
    assert_eq!(
        first["protected_paths"],
        serde_json::json!(["greeting/tests/greeting.rs"])
    );
    assert_eq!(
        first["next"],
        serde_json::json!(["cargo test --manifest-path greeting/Cargo.toml"])
    );
    assert_eq!(
        first["created"],
        serde_json::json!({"greeting": true, "test": true, "task": true})
    );
    assert!(read(&workspace, "greeting/Cargo.toml").contains("\n[workspace]\n"));
    assert_eq!(read(&workspace, "greeting/.gitignore"), "/target\n");
    assert_eq!(read(&workspace, ".gitignore"), "/vendor/\n.molly/\n");
    let saved = record(&workspace);
    assert_eq!(
        saved["test_digest"],
        sha256_hex(read(&workspace, "greeting/tests/greeting.rs").as_bytes()).as_str()
    );

    let red = cargo_test(&workspace, &build);
    assert!(
        !red.status.success(),
        "the protected test fails on the stub"
    );
    assert!(
        stdout(&red).contains("returns_hello_from_the_greeting_helper"),
        "{}",
        stdout(&red)
    );
    let stub = read(&workspace, "greeting/src/lib.rs");
    std::fs::write(
        workspace.join("greeting/src/lib.rs"),
        stub.replace("    \"\"\n", "    \"Hello\"\n"),
    )
    .expect("the implementation");
    let green = cargo_test(&workspace, &build);
    assert!(green.status.success(), "{}", stderr(&green));

    let second = payload(&demo(&workspace, &home, &["--target", "rust", "--json"]));
    assert_eq!(
        second["created"],
        serde_json::json!({"greeting": false, "test": false, "task": false})
    );
    assert_eq!(record(&workspace), saved);

    let text = stdout(&demo(&workspace, &home, &["--target", "rust"]));
    assert!(
        text.contains(" Protected test: greeting/tests/greeting.rs\n"),
        "{text}"
    );
    assert!(
        text.contains("so molly-core bloom-contract refuses this task."),
        "{text}"
    );
}

#[test]
fn render_draws_the_steps_and_the_saved_events_replay_to_the_same_frame() {
    let workspace = checkout("demo-render");
    let home = Temp::new("demo-render-home");

    let output = demo(&workspace, &home, &["--render"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    let (transcript, frame) = text
        .split_once("from this command.\n\n")
        .expect("the transcript, then the frame");
    assert!(transcript.contains("What Molly did:"), "{transcript}");
    assert!(
        frame.starts_with(". Evidence DAG  2 queued  2 passed\n"),
        "{frame}"
    );
    assert!(frame.contains("+ files passed"), "{frame}");
    assert!(frame.contains("o contract queued < task"), "{frame}");

    let events = workspace.join(".molly/demo-events.jsonl");
    assert_eq!(mode(&events), 0o600);
    let replay = molly(
        &workspace.path,
        &home.path,
        &[
            "render",
            "--scene",
            "evidence-dag",
            "--events",
            events.to_str().expect("utf-8"),
            "--mode",
            "plain",
            "--width",
            "80",
            "--height",
            "14",
        ],
        &[],
    );
    assert_eq!(stdout(&replay), frame);

    let rust = checkout("demo-render-rust");
    let drawn = stdout(&demo(&rust, &home, &["--target", "rust", "--render"]));
    assert!(drawn.contains("# contract blocked < task"), "{drawn}");

    let both = demo(&workspace, &home, &["--json", "--render"]);
    assert_eq!(both.status.code(), Some(2));
    assert!(stderr(&both).starts_with("Use --json or --render, not both"));
}

#[test]
fn unknown_options_and_targets_are_usage_errors() {
    let workspace = checkout("demo-usage");
    let home = Temp::new("demo-usage-home");
    for args in [&["--target", "go"][..], &["--nope"], &["extra"]] {
        let output = demo(&workspace, &home, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(stderr(&output).contains("Usage:"), "{args:?}");
    }
    assert!(!workspace.join(".molly").exists());
}
