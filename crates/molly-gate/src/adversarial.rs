//! Attacks on the gate by something with a shell in the workspace and no terminal: a model,
//! a provider, the run loop, an MCP tool, or an agent. Most are refused. Some are only detected
//! afterwards, and `a_forger_who_appends_and_logs_now_is_not_caught` shows one that is neither:
//! against a same-user agent that means to forge, the gate is an honest-agent control
//! (`docs/rust/wave1/decisions/r5.md`).
//! These run inside the crate because they need [`Person::for_tests`] to make the honest
//! decisions the attacks start from.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use crate::commands::{
    LandingError, LandingPlan, LockRequest, VerdictAt, land, lock_output, prepare_approval,
    prepare_choice, prepare_landing_in, prepare_lock, record,
};
use crate::digest::sha256_hex;
use crate::gate::{
    TaskFacts, check_approval_in, check_approval_record_in, check_before_run_in, check_handoff_in,
    resolve_pin_in,
};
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
    // A git work tree with no commit: every file is untracked, and approvals snapshot it.
    let init = std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&repo)
        .status()
        .unwrap();
    assert!(init.success());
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
        Err(LogError::Tampered(reason) | LogError::Interrupted(reason)) => reason,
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
    let pass = check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap();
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
    let refusal =
        check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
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
    let refusal =
        check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    // A symbolic link in place of the locked test is refused too.
    std::fs::remove_file(fixture.repo.join(TEST)).unwrap();
    std::os::unix::fs::symlink(fixture.root.join("fail.xml"), fixture.repo.join(TEST)).unwrap();
    let refusal =
        check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
}

#[test]
fn approving_a_digest_then_swapping_a_file_voids_the_approval() {
    let fixture = fixture("swapfile");
    fixture.lock();
    fixture.approve("run-1");
    assert!(check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_ok());
    std::fs::write(fixture.repo.join("app/Greeting.php"), "<?php // swapped\n").unwrap();
    let refusal =
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    assert!(refusal.message.contains("app/Greeting.php"));
    // Putting the approved bytes back restores it: the approval names contents, not time.
    std::fs::write(fixture.repo.join("app/Greeting.php"), "<?php\n").unwrap();
    assert!(check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_ok());
}

#[test]
fn an_old_approval_does_not_approve_another_run() {
    let fixture = fixture("replayrun");
    fixture.lock();
    fixture.approve("run-1");
    let refusal =
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-2").unwrap_err();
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
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
}

#[test]
fn a_careless_hand_written_line_is_refused() {
    let fixture = fixture("handwritten");
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    // No head file: the forger did not know about it.
    let body = json!({"task_id": "MOB-412-weight-log", "test_path": TEST, "digest": "0".repeat(64),
        "red_baseline": {"classification": "missing_behavior"}});
    let forged = line(1, GENESIS, 1, "test_lock", &json!({"name": "Mary"}), &body).unwrap();
    fixture.write_log(&format!("{forged}\n"));
    assert!(tampered(read(&fixture.home)).contains("no head"));
    let refusal =
        check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "DECISION_LOG_INVALID");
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

/// A crash between the log's two writes. Before, every read and every decision was refused and no
/// command repaired it.
#[test]
fn the_next_decision_completes_a_write_that_did_not_finish() {
    let choice = |item: &str| json!({"item": item, "choice": "accepted", "note": null});
    for earlier in [1_u64, 2] {
        let fixture = fixture(&format!("unfinished-{earlier}"));
        let person = Person::for_tests("Ada");
        let mut head = None;
        for number in 1..=earlier {
            head = std::fs::read_to_string(fixture.home.head_path()).ok();
            append(
                &fixture.home,
                &person,
                "choice",
                choice(&format!("item-{number}")),
            )
            .unwrap();
        }
        // The state after the crash: the line is there and head is the one from before it.
        match &head {
            Some(text) => std::fs::write(fixture.home.head_path(), text).unwrap(),
            None => std::fs::remove_file(fixture.home.head_path()).unwrap(),
        }
        let text = fixture.log_text();

        // Nothing is read from it, and the refusal says what completes it.
        let refused = read(&fixture.home).unwrap_err();
        assert!(matches!(refused, LogError::Interrupted(_)), "{refused}");
        assert!(refused.to_string().starts_with("DECISION_LOG_INVALID: "));
        let refusal =
            check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
        assert_eq!(refusal.code, "DECISION_LOG_INVALID");
        assert_eq!(fixture.log_text(), text, "reading changes nothing");

        // The person sees the unfinished decision before they confirm the next one.
        let prepared =
            prepare_choice(&fixture.home, &["next".to_owned()], "accepted", None).unwrap();
        let shown = crate::cli::summary(&fixture.home, &prepared).unwrap();
        assert!(
            shown.contains(&format!("dec-{earlier:06}-choice by Ada")),
            "{shown}"
        );
        assert!(shown.contains(&format!("item-{earlier}")), "{shown}");

        record(&fixture.home, &person, prepared).unwrap();
        let log = read(&fixture.home).unwrap();
        assert_eq!(log.records.len() as u64, earlier + 1);
        assert!(fixture.log_text().starts_with(&text), "no line changed");
        let prepared =
            prepare_choice(&fixture.home, &["later".to_owned()], "accepted", None).unwrap();
        assert_eq!(
            crate::cli::summary(&fixture.home, &prepared).unwrap(),
            prepared.summary
        );
    }
}

/// `head` is one behind and names another line, or two behind: not what a crash leaves.
#[test]
fn a_log_that_is_ahead_in_another_way_is_never_extended() {
    let fixture = fixture("ahead");
    let person = Person::for_tests("Ada");
    let body = json!({"item": "x", "choice": "accepted", "note": null});
    let first = append(&fixture.home, &person, "choice", body.clone()).unwrap();
    append(&fixture.home, &person, "choice", body.clone()).unwrap();
    append(&fixture.home, &person, "choice", body.clone()).unwrap();
    let text = fixture.log_text();
    for (seq, sha) in [(1, first.sha256.as_str()), (2, first.sha256.as_str())] {
        fixture.write_head(seq, sha);
        let refused = append(&fixture.home, &person, "choice", body.clone());
        assert!(matches!(refused, Err(LogError::Tampered(_))), "{refused:?}");
        assert!(prepare_choice(&fixture.home, &["x".to_owned()], "accepted", None).is_err());
        assert_eq!(fixture.log_text(), text);
    }
}

/// A reader that arrives between the two writes of another molly-gate waits for the second.
#[test]
fn a_read_during_a_write_is_tried_once_more() {
    let fixture = fixture("reread");
    let person = Person::for_tests("Ada");
    let body = json!({"item": "x", "choice": "accepted", "note": null});
    let written = append(&fixture.home, &person, "choice", body).unwrap();
    std::fs::remove_file(fixture.home.head_path()).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(10));
            fixture.write_head(1, &written.sha256);
        });
        assert_eq!(read(&fixture.home).unwrap().records.len(), 1);
    });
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
fn a_rewrite_after_the_fact_is_caught_by_the_witness() {
    // A forger who rewrites the chain and head later is accepted by the file checks. The
    // witness catches the record that never had an entry, and an entry logged later than the
    // record claims. It does not catch a forger who logs at the moment of the forgery: see
    // a_forger_who_appends_and_logs_now_is_not_caught.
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
    let refusal = check_before_run_in(&home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert!(refusal.message.contains("inside the repository"));
}

#[test]
fn a_handoff_cannot_carry_a_lock_no_person_made() {
    let fixture = fixture("handoff");
    let lock = fixture.lock();
    let task: Value = serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
    let mut handoff = json!({"task": task, "test_lock": lock_output(&lock)});
    assert!(check_handoff_in(&fixture.home, &handoff, &fixture.task_file).is_ok());

    for (field, value) in [
        ("locked_by", json!("Molly")),
        ("locked_at", json!("2020-01-01T00:00:00Z")),
        ("digest", json!("f".repeat(64))),
        ("decision_id", json!("dec-0412-lock")),
    ] {
        let mut changed = handoff.clone();
        changed["test_lock"][field] = value;
        let refusal = check_handoff_in(&fixture.home, &changed, &fixture.task_file).unwrap_err();
        assert_eq!(refusal.code, "TEST_NOT_LOCKED", "{field}");
    }
    handoff["test_lock"]["red_baseline"]["tests"] = json!(9);
    assert!(check_handoff_in(&fixture.home, &handoff, &fixture.task_file).is_err());
}

#[test]
fn a_handoff_cannot_bring_its_own_task() {
    // The hand-off's task narrows protected and required_tests to nothing it must lock; the
    // check reads the task file, and a hand-off whose task differs from it is refused.
    let fixture = fixture("handofftask");
    let lock = fixture.lock();
    let task: Value = serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
    let mut own = task.clone();
    own["required_tests"] = json!(["tests/Feature/OtherTest.php"]);
    own["authorized_files"] = json!(["app/Greeting.php", "tests/Feature/GreetingTest.php"]);
    let handoff = json!({"task": own, "test_lock": lock_output(&lock)});
    let refusal = check_handoff_in(&fixture.home, &handoff, &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "TEST_NOT_LOCKED");
    assert!(
        refusal.message.contains("is not the task in"),
        "{}",
        refusal.message
    );
}

#[test]
fn hand_off_fixtures_carry_locks_no_person_recorded_here() {
    // The wave 0 fixtures name decisions (dec-0412-lock, ...) that are not in this empty log.
    let fixture = fixture("wave0handoff");
    let contracts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/wave0");
    for name in ["minimal", "full", "parity"] {
        let path = contracts.join(format!("fixtures/handoff/{name}.json"));
        let mut handoff: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        // The fixtures name an absolute Merry worktree; point it at this fixture's folder.
        handoff["task"]["repo"] = json!("repo");
        std::fs::write(&fixture.task_file, handoff["task"].to_string()).unwrap();
        let refusal = check_handoff_in(&fixture.home, &handoff, &fixture.task_file).unwrap_err();
        assert_eq!(
            refusal.code, "TEST_NOT_LOCKED",
            "{name}: {}",
            refusal.message
        );
        assert!(
            refusal.message.contains("not in the decisions log"),
            "{name}: {}",
            refusal.message
        );
    }
}

#[test]
fn a_test_dropped_from_protected_is_refused() {
    let fixture = fixture("unprotected");
    fixture.lock();
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
    task["protected"] = json!([]);
    std::fs::write(&fixture.task_file, task.to_string()).unwrap();
    let refusal =
        check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(refusal.code, "TEST_NOT_LOCKED");
    assert!(
        refusal.message.contains("no longer protects"),
        "{}",
        refusal.message
    );
}

#[test]
fn another_files_failure_cannot_stand_in_for_the_locked_test() {
    // The locked test passes; a second file in the same report fails. Not a RED baseline.
    let fixture = fixture("mixed");
    let mixed = r#"<testsuites><testsuite name="Tests">
<testcase name="it greets" file="tests/Feature/GreetingTest.php::it greets" assertions="1"/>
<testcase name="it waves" file="tests/Feature/WaveTest.php::it waves" assertions="0">
<error type="Error" message="Class &quot;App\Wave&quot; not found"/></testcase>
</testsuite></testsuites>"#;
    std::fs::write(fixture.root.join("mixed.xml"), mixed).unwrap();
    let refused = prepare_lock(&fixture.home, &fixture.request("mixed")).unwrap_err();
    assert_eq!(refused.code, "RED_BASELINE_INVALID", "{}", refused.message);
    assert!(
        refused.message.contains("from files other than"),
        "{}",
        refused.message
    );
    // Only the locked file, passing: refused as already passing.
    let refused = prepare_lock(&fixture.home, &fixture.request("pass")).unwrap_err();
    assert_eq!(refused.code, "RED_BASELINE_INVALID");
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

#[test]
fn a_forger_who_appends_and_logs_now_is_not_caught() {
    // Documented limit (decisions/r5.md): appending one well-formed line, rewriting head, and
    // calling /usr/bin/logger with the same text at the same moment passes every check here.
    // Only a secret the agent cannot read would stop it ("Needs Mary").
    let fixture = fixture("forgenow");
    fixture.lock();
    let honest = read(&fixture.home).unwrap();
    let last = honest.records.last().unwrap();
    let now = last.at_ms + 1_000;
    let by = json!({"name": "Mary", "user": "test", "tty": "/dev/ttys003",
        "ancestry": [], "confirmation": "tty_code"});
    let body = json!({"task_id": "MOB-412-weight-log", "run_id": "run-forged"});
    let forged = line(last.seq + 1, &last.sha256, now, "approval", &by, &body).unwrap();
    let mut text = fixture.log_text();
    text.push_str(&forged);
    text.push('\n');
    fixture.write_log(&text);
    let sha = sha256_hex(forged.as_bytes());
    fixture.write_head(last.seq + 1, &sha);
    let log = read(&fixture.home).expect("the file checks accept a well-formed append");
    let witnessed = vec![
        Entry {
            id: last.id.clone(),
            sha256: last.sha256.clone(),
            logged_ms: last.at_ms,
        },
        Entry {
            id: log.records.last().unwrap().id.clone(),
            sha256: sha,
            logged_ms: now + 20,
        },
    ];
    // The honest lock is a unit-test record and skipped; the forged approval has a witness.
    assert!(
        compare(&log, &witnessed).is_empty(),
        "this forgery is NOT caught"
    );
}

#[test]
fn a_path_added_or_made_executable_after_approval_voids_it() {
    let fixture = fixture("worktree");
    fixture.lock();
    fixture.approve("run-1");
    assert!(check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_ok());
    // A file outside authorized_files, added after the approval.
    std::fs::create_dir_all(fixture.repo.join("routes")).unwrap();
    std::fs::write(fixture.repo.join("routes/web.php"), "<?php\n").unwrap();
    let refusal =
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    assert!(
        refusal
            .message
            .contains("routes/web.php is new since approval"),
        "{}",
        refusal.message
    );
    std::fs::remove_file(fixture.repo.join("routes/web.php")).unwrap();
    assert!(check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_ok());
    // The same bytes with another mode.
    let path = fixture.repo.join("app/Greeting.php");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let refusal =
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap_err();
    assert!(
        refusal.message.contains("changed mode"),
        "{}",
        refusal.message
    );
}

#[test]
fn the_red_run_does_not_inherit_the_callers_environment() {
    // An agent's marker or key in the caller's environment never reaches the test command.
    assert!(!crate::commands::RED_RUN_ENVIRONMENT.contains(&"CLAUDECODE"));
    assert!(
        !crate::commands::RED_RUN_ENVIRONMENT
            .iter()
            .any(|name| name.contains("KEY") || name.contains("TOKEN"))
    );
}

#[test]
fn a_verdict_must_be_the_runs_own_pass_of_this_task_and_diff() {
    let fixture = fixture("verdict");
    let revision = commit_all_first(&fixture.repo);
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
    task["revision"] = json!(revision);
    std::fs::write(&fixture.task_file, task.to_string()).unwrap();
    fixture.lock();
    // The change the run verified, applied to the work tree.
    std::fs::write(fixture.repo.join("app/Greeting.php"), "<?php\n// Hello\n").unwrap();
    let diff = git_raw(&fixture.repo, &["diff", &revision]);
    let evidence = fixture.root.join("evidence");
    let write = |folder: &str, document: Value, diff: &[u8]| {
        let dir = evidence.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("candidate.diff"), diff).unwrap();
        let path = dir.join("verdict.json");
        std::fs::write(&path, document.to_string()).unwrap();
        path
    };
    let verdict = |outcome: &str, task: &str, diff: &[u8]| {
        json!({"verifier": "molly-verify", "task": task, "outcome": outcome, "run_id": "run-1",
            "diff_sha256": sha256_hex(diff), "source_revision": revision})
    };
    fn at<'a>(evidence: &'a std::path::Path, file: &'a std::path::Path) -> VerdictAt<'a> {
        VerdictAt { evidence, file }
    }
    let code = |path: &std::path::Path| {
        prepare_approval(
            &fixture.home,
            &fixture.task_file,
            "run-1",
            Some(at(&evidence, path)),
        )
        .map(|_| ())
        .unwrap_err()
        .code
    };
    let own = write("run-1", verdict("PASS", "MOB-412-weight-log", &diff), &diff);
    let prepared = prepare_approval(
        &fixture.home,
        &fixture.task_file,
        "run-1",
        Some(at(&evidence, &own)),
    )
    .unwrap();
    assert!(
        prepared.summary.contains("// Hello"),
        "{}",
        prepared.summary
    );
    assert!(prepared.summary.contains(crate::commands::PASS_MEANS));
    assert_eq!(prepared.bodies[0]["without_pass"], false);
    assert_eq!(prepared.bodies[0]["diff_sha256"], json!(sha256_hex(&diff)));
    // A verdict that does not name its run, and a run id that is not one folder name.
    let unnamed_root = fixture.root.join("unnamed-evidence");
    let unnamed = unnamed_root.join("run-1");
    std::fs::create_dir_all(&unnamed).unwrap();
    std::fs::write(unnamed.join("candidate.diff"), &diff).unwrap();
    let mut document = verdict("PASS", "MOB-412-weight-log", &diff);
    document.as_object_mut().unwrap().remove("run_id");
    std::fs::write(unnamed.join("verdict.json"), document.to_string()).unwrap();
    let refusal = prepare_approval(
        &fixture.home,
        &fixture.task_file,
        "run-1",
        Some(at(&unnamed_root, &unnamed.join("verdict.json"))),
    )
    .map(|_| ())
    .unwrap_err();
    assert_eq!(refusal.code, "VERDICT_INVALID", "{}", refusal.message);
    for bad in ["run-1/../run-1", "a/b", "..", "."] {
        let refusal = prepare_approval(
            &fixture.home,
            &fixture.task_file,
            bad,
            Some(at(&evidence, &own)),
        )
        .map(|_| ())
        .unwrap_err();
        assert_eq!(refusal.code, "RUN_ID_INVALID", "{bad}");
    }
    // The verdict the run writes says outcome, never verdict.
    let failed_root = fixture.root.join("failed-evidence");
    let failed_dir = failed_root.join("run-1");
    std::fs::create_dir_all(&failed_dir).unwrap();
    std::fs::write(failed_dir.join("candidate.diff"), &diff).unwrap();
    std::fs::write(
        failed_dir.join("verdict.json"),
        verdict("FAIL", "MOB-412-weight-log", &diff).to_string(),
    )
    .unwrap();
    assert_eq!(
        prepare_approval(
            &fixture.home,
            &fixture.task_file,
            "run-1",
            Some(VerdictAt {
                evidence: &failed_root,
                file: &failed_dir.join("verdict.json")
            })
        )
        .map(|_| ())
        .unwrap_err()
        .code,
        "APPROVAL_NOT_REQUESTED"
    );
    // Another run's PASS, a PASS in a folder named after the run anywhere but directly in the
    // evidence root (the reviewer's probe), a link, another task.
    let other = write("run-2", verdict("PASS", "MOB-412-weight-log", &diff), &diff);
    assert_eq!(code(&other), "VERDICT_INVALID");
    let again = write(
        "again/run-1",
        verdict("PASS", "MOB-412-weight-log", &diff),
        &diff,
    );
    assert_eq!(code(&again), "VERDICT_INVALID");
    let elsewhere_root = fixture.root.join("scratch");
    let elsewhere = elsewhere_root.join("run-1");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("candidate.diff"), &diff).unwrap();
    std::fs::write(
        elsewhere.join("verdict.json"),
        verdict("PASS", "MOB-412-weight-log", &diff).to_string(),
    )
    .unwrap();
    assert_eq!(code(&elsewhere.join("verdict.json")), "VERDICT_INVALID");
    let nested = write(
        "run-1/verify",
        verdict("PASS", "MOB-412-weight-log", &diff),
        &diff,
    );
    assert_eq!(code(&nested), "VERDICT_INVALID");
    let link = evidence.join("linked/run-1");
    std::fs::create_dir_all(&link).unwrap();
    std::os::unix::fs::symlink(&other, link.join("verdict.json")).unwrap();
    assert!(code(&link.join("verdict.json")).starts_with("VERDICT_"));
    let foreign = write("t/run-1", verdict("PASS", "another-task", &diff), &diff);
    assert_eq!(code(&foreign), "VERDICT_INVALID");
    // A diff that is not the one the verdict names.
    let swapped = write(
        "s/run-1",
        verdict("PASS", "MOB-412-weight-log", &diff),
        b"other",
    );
    assert_eq!(code(&swapped), "VERDICT_INVALID");
    // The same bytes with an execute bit the diff did not set (the reviewer's probe).
    let greeting = fixture.repo.join("app/Greeting.php");
    std::fs::set_permissions(&greeting, std::fs::Permissions::from_mode(0o755)).unwrap();
    let refusal = prepare_approval(
        &fixture.home,
        &fixture.task_file,
        "run-1",
        Some(at(&evidence, &own)),
    )
    .map(|_| ())
    .unwrap_err();
    assert_eq!(
        refusal.code, "APPROVAL_DIGEST_MISMATCH",
        "{}",
        refusal.message
    );
    assert!(
        refusal
            .message
            .contains("app/Greeting.php (mode 100755, the diff makes 100644)"),
        "{}",
        refusal.message
    );
    std::fs::set_permissions(&greeting, std::fs::Permissions::from_mode(0o644)).unwrap();
    // The work tree holds more than the run verified.
    std::fs::write(
        fixture.repo.join("app/Greeting.php"),
        "<?php\n// Hello\nevil();\n",
    )
    .unwrap();
    assert_eq!(code(&own), "APPROVAL_DIGEST_MISMATCH");
}

/// A diff that sets the execute bit is approved with that bit, and only with it.
#[test]
fn an_approval_binds_the_mode_the_diff_sets() {
    let fixture = fixture("verdict-mode");
    let revision = commit_all_first(&fixture.repo);
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
    task["revision"] = json!(revision);
    std::fs::write(&fixture.task_file, task.to_string()).unwrap();
    fixture.lock();
    let greeting = fixture.repo.join("app/Greeting.php");
    std::fs::set_permissions(&greeting, std::fs::Permissions::from_mode(0o755)).unwrap();
    let diff = git_raw(&fixture.repo, &["diff", &revision]);
    assert!(String::from_utf8_lossy(&diff).contains("new mode 100755"));
    let evidence = fixture.root.join("evidence");
    let dir = evidence.join("run-1");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("candidate.diff"), &diff).unwrap();
    std::fs::write(
        dir.join("verdict.json"),
        json!({"task": "MOB-412-weight-log", "outcome": "PASS", "run_id": "run-1",
            "diff_sha256": sha256_hex(&diff), "source_revision": revision})
        .to_string(),
    )
    .unwrap();
    let file = dir.join("verdict.json");
    let at = VerdictAt {
        evidence: &evidence,
        file: &file,
    };
    let prepared = prepare_approval(&fixture.home, &fixture.task_file, "run-1", Some(at)).unwrap();
    assert_eq!(
        prepared.bodies[0]["file_modes"]["app/Greeting.php"],
        "100755"
    );
    std::fs::set_permissions(&greeting, std::fs::Permissions::from_mode(0o644)).unwrap();
    let refusal = prepare_approval(&fixture.home, &fixture.task_file, "run-1", Some(at))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(
        refusal.code, "APPROVAL_DIGEST_MISMATCH",
        "{}",
        refusal.message
    );
}

#[test]
fn an_approval_without_a_pass_lands_only_when_the_person_says_so() {
    let (fixture, branch, first) = approved_change("withoutpass");
    let refusal = refused(prepare_landing_in(
        &fixture.home,
        &fixture.task_file,
        "run-1",
        "Greet the patient",
        AUTHOR,
        false,
    ));
    assert_eq!(refusal.code, "HUMAN_APPROVAL_REQUIRED");
    assert!(
        refusal.message.contains("without Molly's PASS"),
        "{}",
        refusal.message
    );
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), first);
    assert!(plan(&fixture).is_ok());
}

/// Commit the whole work tree as the first commit, with plumbing; give its id.
fn commit_all_first(dir: &std::path::Path) -> String {
    git(dir, &["add", "-A"]);
    let tree = git(dir, &["write-tree"]);
    let first = git(dir, &["commit-tree", &tree, "-m", "one"]);
    git(dir, &["update-ref", "HEAD", &first]);
    first
}

/// Git's stdout as bytes, untrimmed.
fn git_raw(dir: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success());
    output.stdout
}

#[test]
fn the_person_check_setting_is_strict_unless_written_exactly() {
    use crate::log::person_check_relaxed;
    let fixture = fixture("settings");
    assert!(
        !person_check_relaxed(&fixture.home).unwrap(),
        "no folder: strict"
    );
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        !person_check_relaxed(&fixture.home).unwrap(),
        "no file: strict"
    );
    let path = fixture.home.dir().join("settings.json");
    let write = |text: &str, mode: u32| {
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    write(r#"{"person_check": "relaxed"}"#, 0o600);
    assert!(person_check_relaxed(&fixture.home).unwrap());
    write(r#"{"person_check": "strict"}"#, 0o600);
    assert!(!person_check_relaxed(&fixture.home).unwrap());
    write(r#"{"person_check": "relax"}"#, 0o600);
    assert!(
        person_check_relaxed(&fixture.home).is_err(),
        "a typo refuses"
    );
    write(r#"{"person_check": "relaxed"}"#, 0o664);
    assert!(
        person_check_relaxed(&fixture.home).is_err(),
        "a group-writable file refuses"
    );
}

#[test]
fn audit_flags_a_record_without_ancestry() {
    let fixture = fixture("unattested");
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let by = json!({"name": "Mary", "user": "mme", "tty": "/dev/ttys001",
        "ancestry": [], "confirmation": "tty_code"});
    let body = json!({"task_id": "MOB-412-weight-log", "run_id": "run-1"});
    forge_chain(&fixture, &[(1_797_885_954_989, "approval", by, body)]);
    let outcome = crate::cli::run(&[
        "audit".to_owned(),
        "--gate-home".to_owned(),
        fixture.home.dir().to_string_lossy().into_owned(),
    ]);
    let document = outcome.stdout.unwrap();
    assert_eq!(document["status"], "flagged", "{document}");
    assert_eq!(document["flags"][0]["finding"], "not_attested");
    assert_eq!(outcome.code, 7);
}

#[test]
fn an_approval_keeps_its_snapshot_aside_and_a_changed_side_file_refuses() {
    let fixture = fixture("sidefile");
    fixture.lock();
    let approval = fixture.approve("run-1");
    let sha = approval.body["worktree_sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        approval.body.get("worktree").is_none(),
        "no inline snapshot"
    );
    assert!(check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_ok());
    let path = fixture.home.snapshot_path(&sha);
    let mut tree: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    tree["files"] = json!({});
    std::fs::write(&path, tree.to_string()).unwrap();
    let refusal =
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap_err();
    assert!(
        refusal.message.contains("does not hash to its name"),
        "{}",
        refusal.message
    );
    std::fs::remove_file(&path).unwrap();
    assert!(
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").is_err()
    );
}

#[test]
fn show_prints_one_verified_record_by_id() {
    let fixture = fixture("showid");
    let lock = fixture.lock();
    let run = |id: &str| {
        crate::cli::run(&[
            "show".to_owned(),
            "--gate-home".to_owned(),
            fixture.home.dir().to_string_lossy().into_owned(),
            "--id".to_owned(),
            id.to_owned(),
        ])
    };
    // A lock recorded by a test person carries no terminal code, so show flags it as audit does.
    let outcome = run(&lock.id);
    assert_eq!(outcome.code, 7);
    let document = outcome.stdout.unwrap();
    assert_eq!(document["status"], "flagged");
    assert_eq!(document["decision"]["flags"], json!(["not_attested"]));
    assert_eq!(document["decision"]["id"], json!(lock.id));
    assert_eq!(document["test_lock"], lock_output(&lock));
    let missing = run("dec-999999-test_lock");
    assert_eq!(missing.code, 1);
    assert_eq!(missing.stdout.unwrap()["status"], "not_found");
}

/// The reviewer's finding: `show` listed a record that `audit` flags, with exit 0.
#[test]
fn show_flags_what_audit_flags() {
    let fixture = fixture("showflags");
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let attested = json!({"name": "Mary", "user": "mme", "tty": "/dev/ttys001",
        "ancestry": ["zsh"], "confirmation": "tty_code"});
    let bare = json!({"name": "Mary", "user": "mme", "tty": "/dev/ttys001"});
    let body = json!({"task_id": "MOB-412-weight-log", "run_id": "run-1"});
    let gate = fixture.home.dir().to_string_lossy().into_owned();
    let show = |extra: &[&str]| {
        let mut args = vec!["show".to_owned(), "--gate-home".to_owned(), gate.clone()];
        args.extend(extra.iter().map(|arg| (*arg).to_owned()));
        crate::cli::run(&args)
    };

    forge_chain(
        &fixture,
        &[(
            1_797_885_954_989,
            "approval",
            attested.clone(),
            body.clone(),
        )],
    );
    let outcome = show(&[]);
    assert_eq!(outcome.code, 0);
    let document = outcome.stdout.unwrap();
    assert_eq!(document["status"], "ok");
    assert_eq!(document["decisions"][0]["flags"], json!([]));

    forge_chain(
        &fixture,
        &[
            (1_797_885_954_989, "approval", attested, body.clone()),
            (1_797_885_954_990, "approval", bare, body),
        ],
    );
    let outcome = show(&[]);
    assert_eq!(outcome.code, 7);
    let document = outcome.stdout.unwrap();
    assert_eq!(document["status"], "flagged", "{document}");
    assert_eq!(document["decisions"][0]["flags"], json!([]));
    assert_eq!(document["decisions"][1]["flags"], json!(["not_attested"]));
    let second = document["decisions"][1]["id"].as_str().unwrap().to_owned();
    let one = show(&["--id", &second]);
    assert_eq!(one.code, 7);
    assert_eq!(one.stdout.unwrap()["status"], "flagged");
    let audit = crate::cli::run(&["audit".to_owned(), "--gate-home".to_owned(), gate.clone()]);
    assert_eq!(audit.code, 7);

    // Every form validates against contracts/wave0/schemas/gate-show.schema.json.
    let schema: Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../contracts/wave0/schemas/gate-show.schema.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    for document in [
        show(&[]).stdout.unwrap(),
        show(&["--id", &second]).stdout.unwrap(),
        show(&["--id", "dec-999999-approval"]).stdout.unwrap(),
    ] {
        let errors: Vec<String> = validator
            .iter_errors(&document)
            .map(|error| format!("{error} at {}", error.instance_path()))
            .collect();
        assert!(errors.is_empty(), "{errors:?}\n{document}");
    }
}

/// The reviewer's finding: `show` said ok for a record `audit --witness` flags.
#[test]
fn show_with_the_witness_flags_what_audit_witness_flags() {
    let fixture = fixture("showwitness");
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let attested = json!({"name": "Mary", "user": "mme", "tty": "/dev/ttys001",
        "ancestry": ["zsh"], "confirmation": "tty_code"});
    let body = json!({"task_id": "MOB-412-weight-log", "run_id": "run-1"});
    forge_chain(&fixture, &[(1_797_885_954_989, "approval", attested, body)]);
    let gate = fixture.home.dir().to_string_lossy().into_owned();
    let args = |extra: &[&str]| {
        let mut args = vec!["--gate-home".to_owned(), gate.clone()];
        args.extend(extra.iter().map(|arg| (*arg).to_owned()));
        crate::cli::parse(&args).unwrap()
    };
    let rewritten = |log: &crate::log::Log| {
        vec![
            json!({"decision_id": log.records[0].id, "finding": "witness_names_another_line",
            "at": log.records[0].at}),
        ]
    };
    let unread = |_: &crate::log::Log| vec![json!({"finding": "witness_unreadable"})];
    let clean = |_: &crate::log::Log| Vec::new();

    // Without --witness the witness is not read, as before.
    let outcome = crate::cli::show(&args(&[]), rewritten).unwrap();
    assert_eq!(outcome.code, 0);
    let outcome = crate::cli::show(&args(&["--witness"]), clean).unwrap();
    assert_eq!(outcome.code, 0);
    assert_eq!(outcome.stdout.unwrap()["witness"], json!([]));

    let outcome = crate::cli::show(&args(&["--witness"]), rewritten).unwrap();
    assert_eq!(outcome.code, 7);
    let document = outcome.stdout.unwrap();
    assert_eq!(document["status"], "flagged", "{document}");
    assert_eq!(
        document["decisions"][0]["flags"],
        json!(["witness_mismatch"])
    );
    let id = document["decisions"][0]["id"].as_str().unwrap().to_owned();
    let one = crate::cli::show(&args(&["--id", &id, "--witness"]), rewritten).unwrap();
    assert_eq!(one.code, 7);
    let one = one.stdout.unwrap();
    assert_eq!(one["decision"]["flags"], json!(["witness_mismatch"]));

    let outcome = crate::cli::show(&args(&["--witness"]), unread).unwrap();
    assert_eq!(outcome.code, 7);
    let unread_document = outcome.stdout.unwrap();
    assert_eq!(unread_document["status"], "flagged");

    let schema: Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../contracts/wave0/schemas/gate-show.schema.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    for document in [document, one, unread_document] {
        let errors: Vec<String> = validator
            .iter_errors(&document)
            .map(|error| format!("{error} at {}", error.instance_path()))
            .collect();
        assert!(errors.is_empty(), "{errors:?}\n{document}");
    }
}

#[test]
fn an_approval_records_what_landing_needs() {
    let fixture = fixture("landingfiles");
    fixture.lock();
    let approval = fixture.approve("run-1");
    let files = crate::worktree::approved_files(&approval.body).unwrap();
    let greeting = files["app/Greeting.php"].as_ref().unwrap();
    assert_eq!(greeting.mode, "100644");
    assert_eq!(greeting.sha256, sha256_hex(b"<?php\n"));
}

#[test]
fn a_pin_resolves_only_to_a_persons_pin_of_this_task_and_tier() {
    let fixture = fixture("pin");
    let task = "MOB-412-weight-log";
    let pinned = record(
        &fixture.home,
        &Person::for_tests("Mary"),
        crate::commands::prepare_pin(&fixture.home, &fixture.task_file, "opus", None).unwrap(),
    )
    .unwrap()
    .remove(0);
    let pin = |tier: &str, by: &str, id: &str| json!({"tier": tier, "pinned_by": by, "decision_id": id, "reason": "r"});
    assert_eq!(
        resolve_pin_in(
            &fixture.home,
            &pin("opus", "Mary", &pinned.id),
            &fixture.repo,
            task
        ),
        Ok(pinned.id.clone())
    );
    // Another tier, another person, an id that is not there, another task: refused.
    for refused in [
        pin("haiku", "Mary", &pinned.id),
        pin("opus", "Mallory", &pinned.id),
        pin("opus", "Mary", "dec-000999-choice"),
        pin("opus", "Mary", ""),
    ] {
        assert!(
            resolve_pin_in(&fixture.home, &refused, &fixture.repo, task).is_err(),
            "{refused}"
        );
    }
    assert!(
        resolve_pin_in(
            &fixture.home,
            &pin("opus", "Mary", &pinned.id),
            &fixture.repo,
            "other"
        )
        .is_err()
    );
    // A choice record, even one written straight to the log with a tier as its choice, and a
    // lock record are not pins.
    let chosen = append(
        &fixture.home,
        &Person::for_tests("Mary"),
        "choice",
        json!({"item": "route MOB-412", "choice": "opus", "note": null}),
    )
    .unwrap();
    assert!(
        resolve_pin_in(
            &fixture.home,
            &pin("opus", "Mary", &chosen.id),
            &fixture.repo,
            task
        )
        .is_err()
    );
    let lock = fixture.lock();
    assert!(
        resolve_pin_in(
            &fixture.home,
            &pin("opus", "Mary", &lock.id),
            &fixture.repo,
            task
        )
        .is_err()
    );
    // The person command takes only a tier.
    assert_eq!(
        crate::commands::prepare_pin(&fixture.home, &fixture.task_file, "accepted", None)
            .map(|_| ())
            .unwrap_err()
            .code,
        "DECISION_INVALID"
    );
}

#[test]
fn the_approval_check_returns_the_record_it_verified() {
    let fixture = fixture("approvedrecord");
    fixture.lock();
    let approval = fixture.approve("run-1");
    let approved =
        check_approval_record_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1")
            .unwrap();
    assert_eq!(approved.approval, approval);
    assert_eq!(approved.pass.decisions.last(), Some(&approval.id));
    assert_eq!(
        approved.pass,
        check_approval_in(&fixture.home, &fixture.task(), &fixture.task_file, "run-1").unwrap()
    );
    // The fixture has no commit yet: HEAD names a branch with no commit on it.
    assert_eq!(approved.head, None);
    assert!(
        approved
            .head_ref
            .as_deref()
            .is_some_and(|name| name.starts_with("refs/heads/")),
        "{approved:?}"
    );
}

// approve-and-land (r5.md decision 9 "Landing"): check the approval, build the commit from the
// approved bytes, then `git update-ref <branch> <commit> <parent>`.

const AUTHOR: (&str, &str) = ("Mary", "mary@example.invalid");

/// Run git in a fixture repository with no user or system configuration, as plumbing only.
fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Commit the whole work tree on the current branch with plumbing, so no hook runs.
fn commit_all(dir: &std::path::Path, message: &str) -> String {
    git(dir, &["add", "-A"]);
    let tree = git(dir, &["write-tree"]);
    let parent = git(dir, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]);
    let made = git(dir, &["commit-tree", &tree, "-p", &parent, "-m", message]);
    git(dir, &["update-ref", "HEAD", &made]);
    made
}

/// A fixture whose branch has one commit, with an approved change to `app/Greeting.php` (made
/// executable, so the mode lands too) on top. Returns the fixture, the branch and its commit.
fn approved_change(name: &str) -> (Fixture, String, String) {
    let fixture = fixture(name);
    git(&fixture.repo, &["add", "-A"]);
    let tree = git(&fixture.repo, &["write-tree"]);
    let first = git(&fixture.repo, &["commit-tree", &tree, "-m", "one"]);
    git(&fixture.repo, &["update-ref", "HEAD", &first]);
    let branch = git(&fixture.repo, &["symbolic-ref", "HEAD"]);
    let greeting = fixture.repo.join("app/Greeting.php");
    std::fs::write(&greeting, "<?php\nclass Greeting {}\n").unwrap();
    std::fs::set_permissions(&greeting, std::fs::Permissions::from_mode(0o755)).unwrap();
    fixture.lock();
    fixture.approve("run-1");
    (fixture, branch, first)
}

fn plan(fixture: &Fixture) -> Result<LandingPlan, LandingError> {
    prepare_landing_in(
        &fixture.home,
        &fixture.task_file,
        "run-1",
        "Greet the patient",
        AUTHOR,
        true,
    )
}

fn refused(result: Result<LandingPlan, LandingError>) -> crate::gate::Refusal {
    match result {
        Err(LandingError::Refused(refusal)) => refusal,
        other => panic!("expected a gate refusal, got {other:?}"),
    }
}

#[test]
fn a_clean_land_moves_the_branch_to_exactly_the_approved_bytes() {
    let (fixture, branch, first) = approved_change("landclean");
    let log_before = fixture.log_text();
    let plan = plan(&fixture).unwrap();
    assert_eq!(plan.branch, branch);
    assert_eq!(plan.parent.as_deref(), Some(first.as_str()));
    // Building the commit moves nothing.
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), first);
    let landed = land(&Person::for_tests("Mary"), &plan).unwrap();
    assert_eq!(landed["status"], "landed");
    assert_eq!(landed["commit"], json!(plan.commit));
    assert_eq!(landed["parent"], json!(first));
    assert_eq!(landed["branch"], json!(branch));
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), plan.commit);
    assert_eq!(
        git(&fixture.repo, &["rev-parse", &format!("{}^", plan.commit)]),
        first
    );
    // The only path the commit changes is the approved file, with its approved bytes and mode.
    assert_eq!(
        git(
            &fixture.repo,
            &["diff-tree", "-r", "--name-only", &first, &plan.commit]
        ),
        "app/Greeting.php"
    );
    let entry = git(
        &fixture.repo,
        &["ls-tree", &plan.commit, "--", "app/Greeting.php"],
    );
    assert!(entry.starts_with("100755 blob "), "{entry}");
    let blob = git(
        &fixture.repo,
        &[
            "cat-file",
            "blob",
            &format!("{}:app/Greeting.php", plan.commit),
        ],
    );
    assert_eq!(format!("{blob}\n"), "<?php\nclass Greeting {}\n");
    let message = git(&fixture.repo, &["log", "-1", "--format=%B", &plan.commit]);
    assert!(message.starts_with("Greet the patient\n"), "{message}");
    assert!(message.contains(&format!("Molly-Approval: {}", plan.approval_id)));
    assert_eq!(
        git(
            &fixture.repo,
            &["log", "-1", "--format=%an <%ae>", &plan.commit]
        ),
        "Mary <mary@example.invalid>"
    );
    // Landing writes no decision.
    assert_eq!(fixture.log_text(), log_before);
}

#[test]
fn a_first_commit_lands_on_a_branch_with_no_commit() {
    let fixture = fixture("landroot");
    fixture.lock();
    fixture.approve("run-1");
    let plan = plan(&fixture).unwrap();
    assert_eq!(plan.parent, None);
    land(&Person::for_tests("Mary"), &plan).unwrap();
    assert_eq!(
        git(&fixture.repo, &["rev-parse", &plan.branch]),
        plan.commit
    );
    // Only the approved files are in it: the locked test and the authorized file.
    assert_eq!(
        git(
            &fixture.repo,
            &["ls-tree", "-r", "--name-only", &plan.commit]
        ),
        "app/Greeting.php\ntests/Feature/GreetingTest.php"
    );
}

#[test]
fn a_commit_added_after_approval_refuses_the_land() {
    let (fixture, branch, _) = approved_change("landhead");
    std::fs::write(fixture.repo.join("README.md"), "later\n").unwrap();
    let later = commit_all(&fixture.repo, "later");
    std::fs::remove_file(fixture.repo.join("README.md")).unwrap();
    let refusal = refused(plan(&fixture));
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    assert!(refusal.message.contains("HEAD"), "{}", refusal.message);
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), later);
}

#[test]
fn a_mode_changed_after_approval_refuses_the_land() {
    let (fixture, branch, first) = approved_change("landmode");
    std::fs::set_permissions(
        fixture.repo.join("app/Greeting.php"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let refusal = refused(plan(&fixture));
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    assert!(refusal.message.contains("mode"), "{}", refusal.message);
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), first);
}

#[test]
fn bytes_changed_after_approval_refuse_the_land() {
    let (fixture, branch, first) = approved_change("landbytes");
    std::fs::write(
        fixture.repo.join("app/Greeting.php"),
        "<?php\nclass Evil {}\n",
    )
    .unwrap();
    let refusal = refused(plan(&fixture));
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    assert!(
        refusal.message.contains("app/Greeting.php"),
        "{}",
        refusal.message
    );
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), first);
}

#[test]
fn no_approval_refuses_the_land() {
    let fixture = fixture("landnone");
    fixture.lock();
    let refusal = refused(plan(&fixture));
    assert_eq!(refusal.code, "HUMAN_APPROVAL_REQUIRED");
    assert!(refusal.command.starts_with("molly-gate approve --task"));
    // Another run's approval does not land this one.
    fixture.approve("run-2");
    assert_eq!(refused(plan(&fixture)).code, "HUMAN_APPROVAL_REQUIRED");
}

#[test]
fn a_tampered_decisions_log_refuses_the_land() {
    let (fixture, branch, first) = approved_change("landtamper");
    fixture.write_log(&fixture.log_text().replace("\"Mary\"", "\"Mallory\""));
    let refusal = refused(plan(&fixture));
    assert_eq!(refusal.code, "DECISION_LOG_INVALID");
    assert_eq!(refusal.command, "molly-gate audit");
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), first);
}

#[test]
fn a_branch_moved_after_the_check_is_left_where_it_is() {
    let (fixture, branch, first) = approved_change("landrace");
    let plan = plan(&fixture).unwrap();
    // Something commits on the branch between the check and update-ref.
    let tree = git(&fixture.repo, &["write-tree"]);
    let other = git(
        &fixture.repo,
        &["commit-tree", &tree, "-p", &first, "-m", "x"],
    );
    git(&fixture.repo, &["update-ref", &branch, &other]);
    match land(&Person::for_tests("Mary"), &plan) {
        Err(LandingError::Refused(refusal)) => {
            assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
            assert!(refusal.message.contains("moved"), "{}", refusal.message);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), other);
}

#[test]
fn a_detached_head_has_no_branch_to_land_on() {
    let fixture = fixture("landdetached");
    git(&fixture.repo, &["add", "-A"]);
    let tree = git(&fixture.repo, &["write-tree"]);
    let first = git(&fixture.repo, &["commit-tree", &tree, "-m", "one"]);
    git(&fixture.repo, &["update-ref", "--no-deref", "HEAD", &first]);
    fixture.lock();
    fixture.approve("run-1");
    match plan(&fixture) {
        Err(LandingError::Failed(failure)) => assert_eq!(failure.code, "LANDING_BRANCH_UNKNOWN"),
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn a_land_needs_a_message_and_an_author() {
    let (fixture, branch, first) = approved_change("landtext");
    for (message, author) in [
        (" ", AUTHOR),
        ("Greet", ("", "mary@example.invalid")),
        ("Greet", ("Mary", " ")),
        ("Greet", ("Mary\nEvil", "mary@example.invalid")),
        ("Greet", ("Mary", "<x>")),
    ] {
        match prepare_landing_in(
            &fixture.home,
            &fixture.task_file,
            "run-1",
            message,
            author,
            true,
        ) {
            Err(LandingError::Failed(failure)) => assert_eq!(failure.code, "LANDING_INVALID"),
            other => panic!("expected a failure for {message:?} {author:?}, got {other:?}"),
        }
    }
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), first);
}

/// The reviewer's probe: a revision that adds `phpunit.dist.xml` and a `composer.json` whose
/// `autoload-dev` loads a file before every test passed the check, though either changes how the
/// locked test runs. Every file of the test bootstrap is compared at the revision; one absent at
/// both times is fine.
#[test]
fn a_revision_that_adds_test_configuration_is_refused() {
    let fixture = fixture("bootstrap-revision");
    let first = commit_all_first(&fixture.repo);
    let set_revision = |revision: &str| {
        let mut task: Value =
            serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
        task["revision"] = json!(revision);
        std::fs::write(&fixture.task_file, task.to_string()).unwrap();
    };
    set_revision(&first);
    fixture.lock();
    assert!(check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).is_ok());

    // A second commit with the configuration, while the work tree stays as it was locked.
    std::fs::write(
        fixture.repo.join("phpunit.dist.xml"),
        "<phpunit bootstrap=\"x.php\"/>\n",
    )
    .unwrap();
    std::fs::write(
        fixture.repo.join("composer.json"),
        r#"{"autoload-dev": {"files": ["tests/always.php"]}}"#,
    )
    .unwrap();
    git(&fixture.repo, &["add", "-A"]);
    let tree = git(&fixture.repo, &["write-tree"]);
    let second = git(
        &fixture.repo,
        &["commit-tree", &tree, "-p", &first, "-m", "two"],
    );
    git(&fixture.repo, &["read-tree", &first]);
    std::fs::remove_file(fixture.repo.join("phpunit.dist.xml")).unwrap();
    std::fs::remove_file(fixture.repo.join("composer.json")).unwrap();

    set_revision(&second);
    let refusal =
        check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(
        refusal.code, "APPROVAL_DIGEST_MISMATCH",
        "{}",
        refusal.message
    );
    assert!(
        refusal.message.contains("composer.json, phpunit.dist.xml"),
        "{}",
        refusal.message
    );
}

/// The reviewer's list: toolchain files, `.cargo/config` and a member's or package's files
/// change how the locked test runs. The work tree and the revision are both compared, and a
/// lock made before this list is refused with a reason.
#[test]
fn every_file_the_verifier_protects_is_part_of_the_lock() {
    for (index, extra) in [
        "rust-toolchain.toml",
        ".cargo/config",
        "crates/a/build.rs",
        "packages/p/phpunit.xml",
        "packages/p/tests/Pest.php",
    ]
    .iter()
    .enumerate()
    {
        let fixture = fixture(&format!("bootstrap-depth-{index}"));
        fixture.lock();
        assert!(check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).is_ok());
        let file = fixture.repo.join(extra);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "x\n").unwrap();
        let refusal =
            check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
        assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH", "{extra}");
        assert!(refusal.message.contains(extra), "{}", refusal.message);
    }

    // At the revision: a commit that adds a package's phpunit.xml.
    let fixture = fixture("bootstrap-depth-revision");
    let first = commit_all_first(&fixture.repo);
    let set_revision = |revision: &str| {
        let mut task: Value =
            serde_json::from_slice(&std::fs::read(&fixture.task_file).unwrap()).unwrap();
        task["revision"] = json!(revision);
        std::fs::write(&fixture.task_file, task.to_string()).unwrap();
    };
    set_revision(&first);
    fixture.lock();
    let nested = fixture.repo.join("packages/p/phpunit.xml");
    std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
    std::fs::write(&nested, "<phpunit/>\n").unwrap();
    git(&fixture.repo, &["add", "-A"]);
    let tree = git(&fixture.repo, &["write-tree"]);
    let second = git(
        &fixture.repo,
        &["commit-tree", &tree, "-p", &first, "-m", "two"],
    );
    git(&fixture.repo, &["read-tree", &first]);
    std::fs::remove_file(&nested).unwrap();
    set_revision(&second);
    let refusal =
        check_before_run_in(&fixture.home, &fixture.task(), &fixture.task_file).unwrap_err();
    assert_eq!(
        refusal.code, "APPROVAL_DIGEST_MISMATCH",
        "{}",
        refusal.message
    );
    assert!(
        refusal.message.contains("packages/p/phpunit.xml"),
        "{}",
        refusal.message
    );

    // A lock from before the list: its body has no bootstrap_version.
    let old = self::fixture("bootstrap-old-lock");
    let mut prepared = prepare_lock(&old.home, &old.request("fail")).unwrap();
    prepared.bodies[0]
        .as_object_mut()
        .unwrap()
        .remove("bootstrap_version");
    record(&old.home, &Person::for_tests("Mary"), prepared).unwrap();
    let refusal = check_before_run_in(&old.home, &old.task(), &old.task_file).unwrap_err();
    assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
    assert!(
        refusal
            .message
            .contains("before the current list of bootstrap files"),
        "{}",
        refusal.message
    );
}

/// `check` over a scratch gate folder, reached through a linked folder above it: the refusal for an unlocked
/// test names the folder's real path, and so does `audit`.
#[test]
fn check_and_audit_name_the_real_gate_folder() {
    let fixture = fixture("check-real-dir");
    std::fs::create_dir_all(fixture.home.dir()).unwrap();
    std::fs::set_permissions(fixture.home.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
    // The gate folder itself may not be a link; a folder above it may.
    let above = fixture.root.join("above-link");
    std::os::unix::fs::symlink(fixture.home.dir().parent().unwrap(), &above).unwrap();
    let link = above.join(fixture.home.dir().file_name().unwrap());
    let real = std::fs::canonicalize(fixture.home.dir()).unwrap();
    let args = crate::cli::parse(&[
        "--task".to_owned(),
        fixture.task_file.to_string_lossy().into_owned(),
    ])
    .unwrap();
    let outcome = crate::cli::check_in(&args, &crate::log::GateHome::at(&link)).unwrap();
    assert_eq!(outcome.code, 6);
    let document = outcome.stdout.unwrap();
    assert_eq!(document["code"], "TEST_NOT_LOCKED", "{document}");
    assert_eq!(document["gate_home"], real.to_string_lossy().as_ref());
    let audit = crate::cli::run(&[
        "audit".to_owned(),
        "--gate-home".to_owned(),
        link.to_string_lossy().into_owned(),
    ]);
    assert_eq!(
        audit.stdout.unwrap()["gate_home"],
        real.to_string_lossy().as_ref()
    );
}
