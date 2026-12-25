//! Finding a run: what is refused, and that a refusal leaves nothing behind.

use serde_json::json;

use super::*;
use crate::durable::Lease;
use crate::journal::Journal;
use crate::testing::{self, Dir};
use crate::{load_task, load_workflow};

fn options(dir: &Dir, run_id: Option<&str>) -> Options {
    let mut options = testing::options(&dir.0);
    options.run_id = run_id.map(str::to_owned);
    options
}

fn inputs() -> Inputs {
    let (task, task_file) = load_task(&testing::fixture().join("task.json")).expect("task");
    let workflow_file = std::fs::read(testing::fixture().join("workflow.yaml")).expect("workflow");
    Inputs {
        task,
        task_file,
        workflow: load_workflow(&workflow_file).expect("workflow"),
        workflow_file,
        consent: None,
    }
}

/// A run that started and was not finished.
fn started(dir: &Dir, run_id: &str) {
    let run = dir.0.join("state").join(run_id);
    std::fs::create_dir_all(&run).expect("run directory");
    let (lease, _) = Lease::acquire(&run, run_id, 60_000).expect("lease");
    let mut journal = Journal::open(&run, run_id, &lease).expect("journal");
    let inputs = inputs();
    journal
        .append(json!({
            "phase": "started",
            "task_sha256": sha256_hex(&inputs.task_file),
            "workflow_sha256": sha256_hex(&inputs.workflow_file),
        }))
        .expect("append");
    lease.release().expect("release");
}

fn refusal(options: &Options, task_id: &str) -> String {
    match find(options, task_id, None).expect_err("refused") {
        RunError::Task(message) => message,
        other => panic!("{other:?} is not a refusal of the task"),
    }
}

#[test]
fn a_run_without_an_id_is_new_and_gets_a_directory() {
    let dir = Dir::new("found-new");
    let found = find(&options(&dir, None), "Fix add", None).expect("found");
    assert!(found.run_id.starts_with("fix-add-"), "{}", found.run_id);
    assert_eq!(found.dir, dir.0.join("state").join(&found.run_id));
    assert!(found.dir.is_dir());
    assert!(found.entries.is_empty() && !found.from_earlier_version);
    assert!(!dir.0.join("evidence").exists(), "evidence comes last");

    let other = find(&options(&dir, None), "Fix add", None).expect("found");
    assert_ne!(other.run_id, found.run_id);
}

#[test]
fn a_named_run_is_found_with_its_journal() {
    let dir = Dir::new("found-named");
    started(&dir, "run-a");
    let found = find(&options(&dir, Some("run-a")), "t", None).expect("found");
    assert_eq!(found.run_id, "run-a");
    assert_eq!(found.entries.len(), 1);
    assert_eq!(found.entries[0]["phase"], "started");
}

#[test]
fn an_id_that_is_a_path_is_refused_and_makes_nothing() {
    let dir = Dir::new("found-path");
    refusal(&options(&dir, Some("../elsewhere")), "t");
    refusal(&options(&dir, None), "../elsewhere");
    assert_eq!(std::fs::read_dir(&dir.0).expect("dir").count(), 0);
}

#[test]
fn a_directory_that_holds_no_run_is_refused() {
    let dir = Dir::new("found-other");
    let other = dir.0.join("state/run-a");
    std::fs::create_dir_all(&other).expect("dir");
    std::fs::write(other.join("thesis.txt"), "mine").expect("write");
    assert_eq!(
        refusal(&options(&dir, Some("run-a")), "t"),
        "That run directory exists but holds no run; refusing to use it."
    );
}

#[test]
fn evidence_without_a_run_is_refused_before_anything_is_made() {
    let dir = Dir::new("found-evidence");
    std::fs::create_dir_all(dir.0.join("evidence/run-a")).expect("dir");
    refusal(&options(&dir, Some("run-a")), "t");
    assert!(!dir.0.join("state").exists());

    // The evidence of an interrupted run is the run's own.
    started(&dir, "run-a");
    find(&options(&dir, Some("run-a")), "t", None).expect("found");
}

#[test]
fn a_damaged_journal_is_an_error_and_not_a_new_run() {
    let dir = Dir::new("found-damaged");
    let run = dir.0.join("state/run-a");
    std::fs::create_dir_all(&run).expect("dir");
    std::fs::write(run.join("journal.jsonl"), "{}\n{}\n").expect("write");
    match find(&options(&dir, Some("run-a")), "t", None).expect_err("damaged") {
        RunError::Io(message) => assert!(message.starts_with("journal: "), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_run_of_an_earlier_version_is_found_and_not_resumed() {
    let dir = Dir::new("found-old");
    started(&dir, "run-a");
    std::fs::write(dir.0.join("state/run-a/run.json"), "{}").expect("write");
    let found = find(&options(&dir, Some("run-a")), "t", None).expect("found");
    assert!(found.from_earlier_version);
    let message = found
        .check_resumable(&inputs())
        .expect_err("refused")
        .to_string();
    assert_eq!(
        message,
        format!(
            "{}: an earlier version of Molly started this run and it did not finish. It cannot be resumed; start a new run.",
            found.dir.display()
        )
    );
}

#[test]
fn a_run_is_resumed_only_with_the_inputs_it_was_started_with() {
    let dir = Dir::new("found-stale");
    started(&dir, "run-a");
    let found = find(&options(&dir, Some("run-a")), "t", None).expect("found");
    found.check_resumable(&inputs()).expect("the same inputs");
    let (mut task, mut workflow) = (inputs(), inputs());
    task.task_file.push(b' ');
    workflow.workflow_file.push(b' ');
    for changed in [task, workflow] {
        assert_eq!(
            found
                .check_resumable(&changed)
                .expect_err("refused")
                .to_string(),
            "stale_attempt: the task or workflow changed since this run started"
        );
    }
}

#[test]
fn a_new_run_has_nothing_to_compare() {
    let dir = Dir::new("found-empty");
    let found = find(&options(&dir, None), "t", None).expect("found");
    found.check_resumable(&inputs()).expect("a new run");
}
