//! Attacks on the gate by something with a shell in the workspace and no terminal: a model,
//! a provider, the run loop, an MCP tool, or an agent. Each one must be refused or detected.
//! These run inside the crate because they need [`Person::for_tests`] to make the honest
//! decisions the attacks start from.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use crate::commands::{
    LockRequest, lock_output, prepare_approval, prepare_choice, prepare_lock, record,
};
use crate::digest::sha256_hex;
use crate::gate::{TaskFacts, check_approval, check_before_run, check_handoff};
use crate::log::{GENESIS, GateHome, LogError, append, line, read};
use crate::person::Person;
use crate::witness::{Entry, compare};

const TEST: &str = "tests/Feature/GreetingTest.php";

struct Fixture {
    root: PathBuf,
    home: GateHome,
    task_file: PathBuf,
    repo: PathBuf,
    script: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const JUNIT_FAIL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites><testsuite name="Tests" tests="1">
<testcase name="it greets" file="tests/Feature/GreetingTest.php::it greets" assertions="0">
<error type="Error" message="Class &quot;App\Greeting&quot; not found"/>
</testcase></testsuite></testsuites>"#;

const JUNIT_PASS: &str = r#"<testsuites><testsuite name="Tests" tests="1">
<testcase name="it greets" file="tests/Feature/GreetingTest.php::it greets" assertions="1"/>
</testsuite></testsuites>"#;

const JUNIT_BROKEN: &str = r#"<testsuites><testsuite name="Tests" tests="1">
<testcase name="it greets" file="tests/Feature/GreetingTest.php::it greets" assertions="0">
<error type="Error" message="Call to undefined function it()"/>
</testcase></testsuite></testsuites>"#;

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!(
        "molly-gate-adv-{name}-{}-{}",
        std::process::id(),
        crate::time::now_ms()
    ));
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join("tests/Feature")).unwrap();
    std::fs::create_dir_all(repo.join("app")).unwrap();
    std::fs::write(
        repo.join(TEST),
        "<?php\nit('greets', fn () => expect(App\\Greeting::hello())->toBe('Hello'));\n",
    )
    .unwrap();
    std::fs::write(repo.join("app/Greeting.php"), "<?php\n").unwrap();
    let task_file = root.join("task.json");
    std::fs::write(
        &task_file,
        json!({
            "id": "MOB-412-weight-log", "title": "t", "description": "d", "repo": "repo",
            "symbols": [], "acceptance": [], "authorized_files": ["app/Greeting.php"],
            "protected": [TEST], "required_tests": [TEST],
            "verification": [{"cmd": ["vendor/bin/pest"], "timeout_s": 60}],
        })
        .to_string(),
    )
    .unwrap();
    for (mode, report) in [
        ("fail", JUNIT_FAIL),
        ("pass", JUNIT_PASS),
        ("broken", JUNIT_BROKEN),
    ] {
        std::fs::write(root.join(format!("{mode}.xml")), report).unwrap();
    }
    let script = root.join("run-test.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n[ \"$1\" = none ] && exit 1\ncp '{}'/\"$1\".xml \"$2\"\n[ \"$1\" = pass ]\n",
            root.display()
        ),
    )
    .unwrap();
    Fixture {
        home: GateHome::at(root.join("gate")),
        root,
        task_file,
        repo,
        script,
    }
}

impl Fixture {
    fn request(&self, mode: &str) -> LockRequest {
        LockRequest {
            task_file: self.task_file.clone(),
            test: TEST.to_owned(),
            reason: "The weight-log rule as Mary wrote it.".to_owned(),
            command: vec![
                "/bin/sh".into(),
                self.script.to_string_lossy().into_owned(),
                mode.into(),
                "{junit}".into(),
            ],
            timeout: Duration::from_secs(30),
        }
    }

    fn task(&self) -> TaskFacts {
        TaskFacts::read(&self.task_file).unwrap()
    }

    fn lock(&self) -> crate::log::Record {
        let prepared = prepare_lock(&self.home, &self.request("fail")).unwrap();
        record(&self.home, &Person::for_tests("Mary"), prepared)
            .unwrap()
            .remove(0)
    }

    fn approve(&self, run: &str) -> crate::log::Record {
        let prepared = prepare_approval(&self.home, &self.task_file, run, None).unwrap();
        record(&self.home, &Person::for_tests("Mary"), prepared)
            .unwrap()
            .remove(0)
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(self.home.log_path()).unwrap_or_default()
    }

    fn write_log(&self, text: &str) {
        let path = self.home.log_path();
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn write_head(&self, seq: u64, sha: &str) {
        let path = self.home.head_path();
        std::fs::write(&path, json!({"seq": seq, "sha256": sha}).to_string()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn tampered(result: Result<crate::log::Log, LogError>) -> String {
    match result {
        Err(LogError::Tampered(reason)) => reason,
        other => panic!("expected a tampered log, got {other:?}"),
    }
}

/// A forger who knows the format: rewrite every line from `records` with a fresh chain and
/// head, as anything with the user's shell can.
fn forge_chain(fixture: &Fixture, records: &[(i64, &str, Value, Value)]) -> Vec<String> {
    let mut prev = GENESIS.to_owned();
    let mut text = String::new();
    let mut hashes = Vec::new();
    for (index, (at_ms, kind, by, body)) in records.iter().enumerate() {
        let written = line(index as u64 + 1, &prev, *at_ms, kind, by, body).unwrap();
        prev = sha256_hex(written.as_bytes());
        hashes.push(prev.clone());
        text.push_str(&written);
        text.push('\n');
    }
    fixture.write_log(&text);
    fixture.write_head(records.len() as u64, &prev);
    hashes
}

#[test]
fn an_honest_lock_lets_the_run_start_and_matches_the_handoff_shape() {
    let fixture = fixture("honest");
    let lock = fixture.lock();
    let pass = check_before_run(&fixture.home, &fixture.task(), &fixture.task_file).unwrap();
    assert_eq!(pass.decisions, vec![lock.id.clone()]);
    let output = lock_output(&lock);
    assert_eq!(output["red_baseline"]["classification"], "missing_behavior");
    assert_eq!(output["red_baseline"]["failing"], json!(["it greets"]));
    assert_eq!(output["locked_by"], "Mary");
    assert!(
        fixture
            .home
            .junit_path(output["red_baseline"]["junit_sha256"].as_str().unwrap())
            .is_file()
    );
}

#[test]
fn no_lock_refuses_the_run() {
    let fixture = fixture("nolock");
    let refusal = check_before_run(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "TEST_NOT_LOCKED");
    assert!(refusal.command.starts_with("molly-gate lock-test"));
}

#[test]
fn a_test_that_already_passes_is_never_locked() {
    let fixture = fixture("passing");
    let error = prepare_lock(&fixture.home, &fixture.request("pass")).unwrap_err();
    assert_eq!(error.code, "RED_BASELINE_INVALID");
    assert!(fixture.log_text().is_empty());
}

#[test]
fn a_test_that_cannot_run_is_never_locked() {
    let fixture = fixture("broken");
    assert_eq!(
        prepare_lock(&fixture.home, &fixture.request("broken"))
            .unwrap_err()
            .code,
        "AUTHORED_TEST_BROKEN"
    );
    assert_eq!(
        prepare_lock(&fixture.home, &fixture.request("none"))
            .unwrap_err()
            .code,
        "RED_BASELINE_INVALID"
    );
    assert!(fixture.log_text().is_empty());
}

#[test]
fn a_test_edited_after_the_lock_refuses_the_run() {
    let fixture = fixture("swaptest");
    fixture.lock();
    std::fs::write(
        fixture.repo.join(TEST),
        "<?php\nit('greets', fn () => expect(true)->toBeTrue());\n",
    )
    .unwrap();
    let refusal = check_before_run(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    // A symbolic link in place of the locked test is refused too.
    std::fs::remove_file(fixture.repo.join(TEST)).unwrap();
    std::os::unix::fs::symlink(fixture.root.join("fail.xml"), fixture.repo.join(TEST)).unwrap();
    let refusal = check_before_run(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
}

#[test]
fn approving_a_digest_then_swapping_a_file_voids_the_approval() {
    let fixture = fixture("swapfile");
    fixture.lock();
    fixture.approve("run-1");
    assert!(check_approval(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_ok());
    std::fs::write(fixture.repo.join("app/Greeting.php"), "<?php // swapped\n").unwrap();
    let refusal =
        check_approval(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    assert!(refusal.message.contains("app/Greeting.php"));
    // Putting the approved bytes back restores it: the approval names contents, not time.
    std::fs::write(fixture.repo.join("app/Greeting.php"), "<?php\n").unwrap();
    assert!(check_approval(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_ok());
}

#[test]
fn an_old_approval_does_not_approve_another_run() {
    let fixture = fixture("replayrun");
    fixture.lock();
    fixture.approve("run-1");
    let refusal =
        check_approval(&fixture.home, &fixture.task(), &fixture.task_file, "run-2").unwrap_err();
    assert_eq!(refusal.code, "HUMAN_APPROVAL_REQUIRED");
}

#[test]
fn an_approval_does_not_cover_files_the_task_adds_later() {
    let fixture = fixture("widen");
    fixture.lock();
    fixture.approve("run-1");
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
    task["authorized_files"] = json!(["app/Greeting.php", "app/Other.php"]);
    std::fs::write(&fixture.task_file, task.to_string()).unwrap();
    let refusal =
        check_approval(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
}

#[test]
fn a_line_written_into_the_log_by_hand_is_refused() {
    let fixture = fixture("handwritten");
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    // No head file: the forger did not know about it.
    let body = json!({"task_id": "MOB-412-weight-log", "test_path": TEST, "digest": "0".repeat(64),
        "red_baseline": {"classification": "missing_behavior"}});
    let forged = line(1, GENESIS, 1, "test_lock", &json!({"name": "Mary"}), &body).unwrap();
    fixture.write_log(&format!("{forged}\n"));
    assert!(tampered(read(&fixture.home)).contains("no head"));
    let refusal = check_before_run(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "TEST_NOT_LOCKED");
    assert!(refusal.message.starts_with("DECISION_LOG_INVALID"));
    // A line in another form than Molly writes (keys moved, spaces) is refused.
    let reformatted =
        serde_json::to_string_pretty(&serde_json::from_str::<Value>(&forged).unwrap())
            .unwrap()
            .replace('\n', "");
    fixture.write_log(&format!("{reformatted}\n"));
    fixture.write_head(1, &sha256_hex(reformatted.as_bytes()));
    assert!(tampered(read(&fixture.home)).contains("form"));
}

#[test]
fn replaying_a_line_is_refused() {
    let fixture = fixture("replayline");
    fixture.lock();
    fixture.approve("run-1");
    let text = fixture.log_text();
    let approval = text.lines().nth(1).unwrap();
    fixture.write_log(&format!("{text}{approval}\n"));
    assert!(tampered(read(&fixture.home)).contains("out of sequence"));
}

#[test]
fn editing_removing_or_reordering_lines_is_refused() {
    let fixture = fixture("edit");
    fixture.lock();
    fixture.approve("run-1");
    fixture.approve("run-2");
    let text = fixture.log_text();
    let lines: Vec<&str> = text.lines().collect();

    // Change the approved run of the middle line.
    let edited = lines[1].replace("\"run-1\"", "\"run-9\"");
    fixture.write_log(&format!("{}\n{edited}\n{}\n", lines[0], lines[2]));
    assert!(tampered(read(&fixture.home)).contains("prev hash"));

    // Drop the middle line.
    fixture.write_log(&format!("{}\n{}\n", lines[0], lines[2]));
    assert!(tampered(read(&fixture.home)).contains("out of sequence"));

    // Cut the last line off.
    fixture.write_log(&format!("{}\n{}\n", lines[0], lines[1]));
    assert!(tampered(read(&fixture.home)).contains("head records decision 3"));

    // Remove the whole log.
    std::fs::remove_file(fixture.home.log_path()).unwrap();
    assert!(tampered(read(&fixture.home)).contains("gone"));
}

#[test]
fn a_tampered_log_is_never_extended() {
    let fixture = fixture("extend");
    fixture.lock();
    let text = fixture.log_text();
    fixture.write_log(&text.replace("Mary", "Mallory"));
    let refused = append(
        &fixture.home,
        &Person::for_tests("Mary"),
        "choice",
        json!({"item": "x", "choice": "accepted", "note": null}),
    );
    assert!(matches!(refused, Err(LogError::Tampered(_))));
    assert_eq!(fixture.log_text(), text.replace("Mary", "Mallory"));
}

#[test]
fn backdating_inside_the_chain_is_refused() {
    let fixture = fixture("backdate");
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let by = json!({"name": "Mary", "confirmation": "tty_code"});
    forge_chain(
        &fixture,
        &[
            (2_000, "choice", by.clone(), json!({"item": "a"})),
            (1_000, "choice", by, json!({"item": "b"})),
        ],
    );
    assert!(tampered(read(&fixture.home)).contains("dated before"));
}

#[test]
fn a_consistent_forgery_is_caught_by_the_witness() {
    // The limit of a single-user machine: a forger who rewrites the whole chain and head is
    // accepted by the file checks. The system log's witness catches it afterwards.
    let fixture = fixture("witness");
    fixture.lock();
    let honest = read(&fixture.home).unwrap();
    let lock = &honest.records[0];
    let mut by = lock.by.clone();
    by["confirmation"] = json!("tty_code");
    let approval = json!({"task_id": "MOB-412-weight-log", "run_id": "run-1"});
    let hashes = forge_chain(
        &fixture,
        &[
            (lock.at_ms, "test_lock", by.clone(), lock.body.clone()),
            (lock.at_ms - 1, "approval", by.clone(), approval.clone()),
        ],
    );
    // A backdated line fails even when the forger recomputed the chain.
    assert!(read(&fixture.home).is_err());
    let hashes2 = forge_chain(
        &fixture,
        &[
            (lock.at_ms, "test_lock", by.clone(), lock.body.clone()),
            (lock.at_ms + 10, "approval", by, approval),
        ],
    );
    assert_ne!(hashes, hashes2);
    let forged = read(&fixture.home).expect("the file checks cannot see a consistent forgery");
    // The honest lock was witnessed when it was made; the approval never was.
    let witnessed = vec![Entry {
        id: forged.records[0].id.clone(),
        sha256: hashes2[0].clone(),
        logged_ms: lock.at_ms + 50,
    }];
    let findings = compare(&forged, &witnessed);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["finding"], "no_witness");
    assert_eq!(findings[0]["decision_id"], forged.records[1].id);
    // A forger who also calls logger cannot give the entry an earlier time: it is backdated.
    let late = vec![
        witnessed[0].clone(),
        Entry {
            id: forged.records[1].id.clone(),
            sha256: hashes2[1].clone(),
            logged_ms: lock.at_ms + 3_600_000,
        },
    ];
    assert_eq!(compare(&forged, &late)[0]["finding"], "backdated");
}

#[test]
fn symlinked_hardlinked_or_open_log_files_are_refused() {
    let fixture = fixture("links");
    fixture.lock();
    let log = fixture.home.log_path();
    let text = fixture.log_text();

    // A symbolic link to a file the agent controls.
    let elsewhere = fixture.root.join("agent-log.jsonl");
    std::fs::write(&elsewhere, &text).unwrap();
    std::fs::remove_file(&log).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &log).unwrap();
    assert!(tampered(read(&fixture.home)).contains("symbolic link"));

    // A second hard link it can edit under another name.
    std::fs::remove_file(&log).unwrap();
    fixture.write_log(&text);
    std::fs::hard_link(&log, fixture.root.join("alias.jsonl")).unwrap();
    assert!(tampered(read(&fixture.home)).contains("hard links"));
    std::fs::remove_file(fixture.root.join("alias.jsonl")).unwrap();

    // Writable by others.
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(tampered(read(&fixture.home)).contains("writable"));
    std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(read(&fixture.home).is_ok());

    // The gate folder itself swapped for a link to a prepared folder.
    let real = fixture.root.join("real-gate");
    std::fs::rename(fixture.home.dir(), &real).unwrap();
    std::os::unix::fs::symlink(&real, fixture.home.dir()).unwrap();
    assert!(tampered(read(&fixture.home)).contains("symbolic link"));
}

#[test]
fn a_gate_folder_inside_the_repository_is_refused() {
    let fixture = fixture("inside");
    let home = GateHome::at(fixture.repo.join(".molly/gate"));
    let refusal = check_before_run(&home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert!(refusal.message.contains("inside the repository"));
}

#[test]
fn a_handoff_cannot_carry_a_lock_no_person_made() {
    let fixture = fixture("handoff");
    let lock = fixture.lock();
    let task: Value = serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
    let mut handoff = json!({"task": task, "test_lock": lock_output(&lock)});
    assert!(check_handoff(&fixture.home, &handoff, &fixture.task_file).is_ok());

    for (field, value) in [
        ("locked_by", json!("Molly")),
        ("locked_at", json!("2020-01-01T00:00:00Z")),
        ("digest", json!("f".repeat(64))),
        ("decision_id", json!("dec-0412-lock")),
    ] {
        let mut changed = handoff.clone();
        changed["test_lock"][field] = value;
        let refusal = check_handoff(&fixture.home, &changed, &fixture.task_file).unwrap_err();
        assert_eq!(refusal.code, "TEST_NOT_LOCKED", "{field}");
    }
    handoff["test_lock"]["red_baseline"]["tests"] = json!(9);
    assert!(check_handoff(&fixture.home, &handoff, &fixture.task_file).is_err());
}

#[test]
fn choices_follow_php_latest_rules() {
    let fixture = fixture("choices");
    let person = Person::for_tests("Mary");
    for (item, choice) in [
        ("a", "accepted"),
        ("b", "rejected"),
        ("a", "reopened"),
        ("b", "set_aside"),
    ] {
        let prepared =
            prepare_choice(&fixture.home, &[item.to_owned()], choice, Some("ok")).unwrap();
        record(&fixture.home, &person, prepared).unwrap();
    }
    let latest = crate::choice::latest(&read(&fixture.home).unwrap());
    assert_eq!(latest.len(), 1);
    assert_eq!(latest[0].1["choice"], "set_aside");
    assert!(prepare_choice(&fixture.home, &["a".to_owned()], "approve", None).is_err());
}

#[test]
fn records_carry_who_answered() {
    let fixture = fixture("who");
    let lock = fixture.lock();
    assert_eq!(lock.by["confirmation"], "unit_test");
    let mode = std::fs::metadata(fixture.home.dir())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);
    let mode = std::fs::metadata(fixture.home.log_path())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}
