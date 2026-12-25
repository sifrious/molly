//! Only a person's command writes a decision. These run the real `molly-gate` binary the way
//! an agent with a shell would, and read the sources the way a reviewer would.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_molly-gate"))
}

fn stdout_json(output: &std::process::Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

fn has_terminal() -> bool {
    std::fs::File::open("/dev/tty").is_ok()
}

#[test]
fn an_agent_environment_cannot_record_a_decision() {
    let output = binary()
        .args(["decide", "--item", "ask:1", "--choice", "accepted"])
        .env("CLAUDECODE", "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(8), "{output:?}");
    assert_eq!(stdout_json(&output)["code"], "AGENT_ENVIRONMENT");
}

#[test]
fn an_agent_environment_cannot_land() {
    // Refused before the task, the gate home or the repository is read.
    let output = binary()
        .args([
            "approve-and-land",
            "--task",
            "/nonexistent/task.json",
            "--run-id",
            "run-1",
            "--message",
            "Land",
            "--author-name",
            "Agent",
            "--author-email",
            "agent@example.invalid",
        ])
        .env("CLAUDECODE", "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(8), "{output:?}");
    assert_eq!(stdout_json(&output)["code"], "AGENT_ENVIRONMENT");
}

#[test]
fn a_land_without_a_message_or_author_is_a_usage_error() {
    for missing in ["--message", "--author-name", "--author-email"] {
        let mut words = vec![
            "approve-and-land",
            "--task",
            "/nonexistent/task.json",
            "--run-id",
            "run-1",
        ];
        for (flag, value) in [
            ("--message", "Land"),
            ("--author-name", "Mary"),
            ("--author-email", "mary@example.invalid"),
        ] {
            words.extend([flag, if flag == missing { "" } else { value }]);
        }
        let output = binary().args(&words).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{missing}: {output:?}");
    }
}

#[test]
fn setting_the_refuse_variable_only_takes_authority_away() {
    let output = binary()
        .args(["decide", "--item", "ask:1", "--choice", "accepted"])
        .env("MOLLY_GATE_REFUSE", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(8));
}

#[test]
fn a_process_without_a_terminal_cannot_record_a_decision() {
    if has_terminal() {
        // In a person's terminal the command would ask, and wait for the answer.
        return;
    }
    let output = binary()
        .args(["decide", "--item", "ask:1", "--choice", "accepted"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(8), "{output:?}");
    let code = stdout_json(&output)["code"].clone();
    // Who started the tests decides which check refuses first: an agent, no terminal app (a detached
    // run, such as `nohup`), or no terminal when the settings of the gate relax the second check.
    assert!(
        ["AGENT_ANCESTRY", "NOT_FROM_TERMINAL_APP", "NO_TERMINAL"]
            .iter()
            .any(|refusal| code == *refusal),
        "{code}"
    );
}

#[test]
fn home_variables_do_not_move_the_decisions_log() {
    let fake = std::env::temp_dir().join(format!("molly-gate-fake-home-{}", std::process::id()));
    let output = binary()
        .arg("audit")
        .env("HOME", &fake)
        .env("MOLLY_HOME", &fake)
        .output()
        .unwrap();
    let document = stdout_json(&output);
    let home = document["gate_home"].as_str().unwrap_or_default();
    assert!(!home.is_empty(), "{output:?}");
    assert!(!home.starts_with(fake.to_str().unwrap()), "{home}");
}

#[test]
fn writing_commands_take_no_gate_home() {
    for command in [
        "decide",
        "pin-tier",
        "confirm-mapping",
        "approve",
        "lock-test",
        "project-decision",
        "check",
        "approve-and-land",
    ] {
        let output = binary()
            .args([command, "--gate-home", "/tmp/elsewhere"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{command}");
    }
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|name| name == "target" || name == "fixtures")
            {
                continue;
            }
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn no_other_crate_reaches_the_person_commands() {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&crates).unwrap().flatten() {
        if entry.file_name() != "molly-gate" {
            rust_files(&entry.path(), &mut files);
        }
    }
    assert!(!files.is_empty());
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        for forbidden in [
            "molly_gate::cli",
            "molly_gate::commands",
            "molly_gate::Person",
        ] {
            assert!(
                !text.contains(forbidden),
                "{} uses {forbidden}: only a person's command records a decision",
                file.display()
            );
        }
    }
}

/// `molly_gate::testing` records decisions as the tests' person. Only a test may use it: no crate
/// turns the `testing` feature on outside `[dev-dependencies]`, and no file outside a `tests`
/// folder names the module.
#[test]
fn testing_is_only_a_dev_dependency() {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    for entry in std::fs::read_dir(&crates).unwrap().flatten() {
        let manifest = std::fs::read_to_string(entry.path().join("Cargo.toml")).unwrap_or_default();
        let mut section = String::new();
        for line in manifest.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                section = line.to_owned();
                continue;
            }
            if line.starts_with("molly-gate") && line.contains("testing") {
                assert_eq!(
                    section,
                    "[dev-dependencies]",
                    "{} turns on molly-gate/testing outside dev-dependencies",
                    entry.path().display()
                );
            }
        }
        if entry.file_name() == "molly-gate" {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&entry.path(), &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if text.contains("molly_gate::testing") {
                assert!(
                    file.components().any(|part| part.as_os_str() == "tests"),
                    "{} uses molly_gate::testing outside a tests folder",
                    file.display()
                );
            }
        }
    }
}

#[test]
fn the_check_modules_write_nothing() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    for module in [
        "gate.rs",
        "red.rs",
        "junit.rs",
        "digest.rs",
        "witness.rs",
        "php_lexer.rs",
        "choice.rs",
        "php_json.rs",
    ] {
        let text = std::fs::read_to_string(src.join(module)).unwrap();
        for write in [
            "fs::write",
            "OpenOptions",
            "create_dir",
            "remove_file",
            "rename(",
            "set_permissions",
            "append(",
        ] {
            assert!(!text.contains(write), "{module} contains {write}");
        }
    }
}
