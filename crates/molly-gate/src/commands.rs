//! The person commands: lock a test, approve a run's files, choose about an item, record a
//! project decision. Each one is split in two: `prepare_*` reads and checks everything and
//! builds the record and the text the person confirms, writing nothing; `record` appends it,
//! and needs a [`Person`].

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use molly_redaction::Redactor;
use serde_json::{Value, json};

use crate::choice::{CHOICES, redacted_note};
use crate::digest::{check_repo_path, file_sha256, sha256_hex, task_files};
use crate::gate::{Refusal, TaskFacts, approval_scope, check_before_run};
use crate::junit::verification;
use crate::log::{GateHome, LogError, Record, append, read, witness};
use crate::person::Person;
use crate::red::{ALREADY_PASSING, MISSING_BEHAVIOR, WorkspaceProbe, classify};

/// Why a person command stopped before anything was recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError {
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

fn error(code: &str, message: impl Into<String>) -> CommandError {
    CommandError {
        code: code.to_owned(),
        message: message.into(),
    }
}

impl From<LogError> for CommandError {
    fn from(value: LogError) -> Self {
        let text = value.to_string();
        let (code, message) = text
            .split_once(": ")
            .unwrap_or(("DECISION_LOG_INVALID", &text));
        error(code, message)
    }
}

impl From<Refusal> for CommandError {
    fn from(value: Refusal) -> Self {
        let message = value
            .message
            .split_once(": ")
            .map_or(value.message.as_str(), |(_, rest)| rest)
            .to_owned();
        error(value.code, message)
    }
}

/// A record ready to append, the text the person confirms, and files to keep afterwards.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub kind: &'static str,
    pub bodies: Vec<Value>,
    pub summary: String,
    junit: Option<(String, Vec<u8>)>,
    project_file: Option<(PathBuf, String, String)>,
}

/// Append a prepared decision for a person, then keep its files and tell the witness.
pub(crate) fn record(
    home: &GateHome,
    person: &Person,
    prepared: Prepared,
) -> Result<Vec<Record>, CommandError> {
    let mut records = Vec::new();
    if let Some((workspace, file, markdown)) = &prepared.project_file {
        crate::project::write(workspace, file, markdown)
            .map_err(|failure| error("DECISION_UNWRITABLE", failure.0))?;
    }
    for body in prepared.bodies {
        let record = append(home, person, prepared.kind, body)?;
        if person.witness() {
            witness(&record);
        }
        records.push(record);
    }
    if let Some((sha, bytes)) = prepared.junit {
        let path = home.junit_path(&sha);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, bytes);
    }
    Ok(records)
}

/// A lock as `handoff.schema.json` `test_lock` holds it.
pub fn lock_output(record: &Record) -> Value {
    json!({
        "test_path": record.body["test_path"],
        "digest": record.body["digest"],
        "locked_by": record.by["name"],
        "locked_at": record.at,
        "decision_id": record.id,
        "red_baseline": record.body["red_baseline"],
    })
}

/// What `molly-gate lock-test` was asked.
#[derive(Debug, Clone)]
pub struct LockRequest {
    pub task_file: PathBuf,
    pub test: String,
    pub reason: String,
    /// The command that runs the test; `{junit}` is replaced with the report's path.
    pub command: Vec<String>,
    pub timeout: Duration,
}

/// Run the command in `dir` with a deadline, returning exit success and the output.
fn run_with_deadline(
    command: &[String],
    dir: &Path,
    timeout: Duration,
) -> Result<(bool, String), CommandError> {
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|failure| {
            error(
                "RED_BASELINE_MISSING",
                format!("The test command did not start ({failure}), so the test never ran."),
            )
        })?;
    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let out = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stdout.read_to_end(&mut text);
        text
    });
    let err = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        text
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break None,
        }
    };
    let mut output = out.join().unwrap_or_default();
    output.extend(err.join().unwrap_or_default());
    let output = String::from_utf8_lossy(&output).into_owned();
    match status {
        Some(status) => Ok((status.success(), output)),
        None => Err(error(
            "RED_BASELINE_MISSING",
            format!(
                "The test did not finish within {} seconds, so there is no RED baseline.",
                timeout.as_secs()
            ),
        )),
    }
}

/// A fresh private folder for the JUnit report.
fn scratch() -> Result<PathBuf, CommandError> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("molly-gate-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir)
        .and_then(|()| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
        })
        .map_err(|failure| error("RED_BASELINE_MISSING", failure.to_string()))?;
    Ok(dir)
}

/// Lock a test: run it once, refuse unless it fails for missing behavior, and prepare the
/// lock record. A test that already passes is refused; so is one that cannot run.
pub fn prepare_lock(home: &GateHome, request: &LockRequest) -> Result<Prepared, CommandError> {
    let task = TaskFacts::read(&request.task_file).map_err(|text| error("TASK_INVALID", text))?;
    let test = request.test.as_str();
    check_repo_path(test).map_err(|failure| error("TEST_PATH_INVALID", failure.to_string()))?;
    if !task.protects(test) {
        return Err(error(
            "TEST_PATH_INVALID",
            format!(
                "{test} is not protected by task {}, so the run could change it. Add it to protected.",
                task.id
            ),
        ));
    }
    if task
        .required_tests
        .as_ref()
        .is_some_and(|tests| !tests.iter().any(|required| required == test))
    {
        return Err(error(
            "TEST_PATH_INVALID",
            format!("{test} is not in the required_tests of task {}.", task.id),
        ));
    }
    let reason = request.reason.trim();
    if reason.is_empty() || reason.len() > 512 {
        return Err(error(
            "TEST_LOCK_REASON_INVALID",
            "Explain the lock in 1 to 512 bytes.",
        ));
    }
    if request.command.is_empty() || !request.command.iter().any(|arg| arg.contains("{junit}")) {
        return Err(error(
            "RED_COMMAND_INVALID",
            "Give the command that runs the test after --, with {junit} where the JUnit report goes, for example: -- vendor/bin/pest --log-junit {junit} tests/Feature/ExampleTest.php",
        ));
    }
    // A log that fails its check is refused before anything runs.
    read(home)?;
    let before = file_sha256(&task.repo, test)
        .map_err(|failure| error("TEST_PATH_INVALID", failure.to_string()))?
        .ok_or_else(|| {
            error(
                "PROTECTED_TEST_MISSING",
                format!("Create {test} before locking it."),
            )
        })?;

    let dir = scratch()?;
    let junit = dir.join("junit.xml");
    let junit_text = junit.to_string_lossy().into_owned();
    let command: Vec<String> = request
        .command
        .iter()
        .map(|arg| arg.replace("{junit}", &junit_text))
        .collect();
    let run = run_with_deadline(&command, &task.repo, request.timeout);
    let report = std::fs::symlink_metadata(&junit)
        .ok()
        .filter(|meta| meta.is_file())
        .and_then(|_| std::fs::read(&junit).ok());
    let _ = std::fs::remove_dir_all(&dir);
    let (successful, output) = run?;

    let after = file_sha256(&task.repo, test)
        .map_err(|failure| error("TEST_PATH_INVALID", failure.to_string()))?;
    if after.as_deref() != Some(before.as_str()) {
        return Err(error(
            "RED_BASELINE_INVALID",
            format!(
                "{test} changed while it ran, so this run is not a baseline of the file you would lock."
            ),
        ));
    }

    let document = verification(report.as_deref(), successful, &output, test);
    let probe = WorkspaceProbe::new(&task.repo, test);
    let classified = classify(&document, &probe);
    let classification = classified["classification"].as_str().unwrap_or_default();
    if classification == ALREADY_PASSING {
        return Err(error(
            "RED_BASELINE_INVALID",
            format!(
                "{test} already passes before any implementation, so it cannot show the change is needed. Molly does not lock it."
            ),
        ));
    }
    if classified["test_broken"] == json!(true) {
        let causes: Vec<String> = classified["causes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|cause| cause["explanation"].as_str().map(str::to_owned))
            .collect();
        return Err(error(
            "AUTHORED_TEST_BROKEN",
            format!(
                "Molly did not lock {test} because it cannot run. {} After you edit the test yourself, run the lock again.",
                causes.join(" ")
            ),
        ));
    }
    if classification != MISSING_BEHAVIOR {
        return Err(error(
            "RED_BASELINE_INVALID",
            format!(
                "The RED run of {test} is {classification} ({}), not a failure for missing behavior.",
                classified["reason"].as_str().unwrap_or("unknown")
            ),
        ));
    }
    let mut failing: Vec<String> = Vec::new();
    for test in document["failing_tests"].as_array().into_iter().flatten() {
        if let Some(name) = test["name"].as_str().filter(|name| !name.is_empty()) {
            if !failing.iter().any(|known| known == name) {
                failing.push(name.to_owned());
            }
        }
    }
    let Some(report) = report else {
        return Err(error(
            "RED_BASELINE_MISSING",
            "The run wrote no JUnit report.",
        ));
    };
    if failing.is_empty() {
        return Err(error(
            "RED_BASELINE_INVALID",
            "The JUnit report names no failing test.",
        ));
    }
    let junit_sha256 = sha256_hex(&report);
    let tests = document["tests"].as_i64().unwrap_or(0);
    let body = json!({
        "task_id": task.id,
        "test_path": test,
        "digest": before,
        "reason": reason,
        "red_baseline": {
            "classification": MISSING_BEHAVIOR,
            "junit_sha256": junit_sha256,
            "tests": tests,
            "failing": failing,
        },
        "red_run": {
            "command": request.command,
            "successful": successful,
            "tests": tests,
            "assertions": document["assertions"],
            "failures": document["failures"],
            "errors": document["errors"],
            "skipped": document["skipped"],
            "classified": classified,
        },
    });
    let summary = format!(
        "Lock {test} for task {} at sha256 {before}.\nThe RED run failed for missing behavior: {} of {tests} tests failed ({}).\nReason: {reason}\nAfter the lock, no run may change this file.",
        task.id,
        failing.len(),
        failing.join("; "),
    );
    Ok(Prepared {
        kind: "test_lock",
        bodies: vec![body],
        summary,
        junit: Some((junit_sha256, report)),
        project_file: None,
    })
}

/// Approve the files of one run as they are now: the locked tests and every authorized file.
/// A verdict file, when given, must say `PASS`; its digest is recorded.
pub fn prepare_approval(
    home: &GateHome,
    task_file: &Path,
    run_id: &str,
    verdict: Option<&Path>,
) -> Result<Prepared, CommandError> {
    let task = TaskFacts::read(task_file).map_err(|text| error("TASK_INVALID", text))?;
    if run_id.trim().is_empty() || run_id.len() > 200 {
        return Err(error("RUN_ID_INVALID", "Name the run to approve."));
    }
    check_before_run(home, &task, task_file)?;
    let verdict_digest = match verdict {
        Some(path) => {
            let bytes = std::fs::read(path).map_err(|failure| {
                error(
                    "VERDICT_UNREADABLE",
                    format!("{}: {failure}", path.display()),
                )
            })?;
            let document: Value = serde_json::from_slice(&bytes)
                .map_err(|_| error("VERDICT_INVALID", "The verdict file is not JSON."))?;
            if document["verdict"] != json!("PASS") {
                return Err(error(
                    "APPROVAL_NOT_REQUESTED",
                    "Approve a run only after its verdict is PASS.",
                ));
            }
            Some(sha256_hex(&bytes))
        }
        None => None,
    };
    let (test, paths) = approval_scope(&task);
    let (hashes, digest) = task_files(&task.repo, &test, &paths)
        .map_err(|failure| error("FILE_UNREADABLE", failure.to_string()))?;
    let files: BTreeMap<String, Value> = hashes
        .iter()
        .map(|(path, hash)| (path.clone(), json!(hash)))
        .collect();
    let lines: Vec<String> = hashes
        .iter()
        .map(|(path, hash)| format!("  {path}  {}", hash.as_deref().unwrap_or("(missing)")))
        .collect();
    let summary = format!(
        "Approve run {run_id} of task {} with these files exactly as they are:\n{}\nDigest {digest}.{}\nAny change to these files after this voids the approval.",
        task.id,
        lines.join("\n"),
        if verdict_digest.is_none() {
            "\nNo verdict file was given: you are approving without Molly's PASS."
        } else {
            ""
        }
    );
    Ok(Prepared {
        kind: "approval",
        bodies: vec![json!({
            "task_id": task.id,
            "run_id": run_id,
            "test_path": test,
            "paths": paths,
            "files": files,
            "digest": digest,
            "verdict_sha256": verdict_digest,
        })],
        summary,
        junit: None,
        project_file: None,
    })
}

/// Choose about Needs-you items: one record per item, as `Decisions::record` writes a line each.
pub fn prepare_choice(
    home: &GateHome,
    items: &[String],
    choice: &str,
    note: Option<&str>,
) -> Result<Prepared, CommandError> {
    if !CHOICES.contains(&choice) {
        return Err(error(
            "DECISION_INVALID",
            format!("Choose one of {}.", CHOICES.join(", ")),
        ));
    }
    let items: Vec<&String> = items
        .iter()
        .filter(|item| !item.trim().is_empty())
        .collect();
    if items.is_empty() {
        return Err(error("DECISION_INVALID", "Name at least one item."));
    }
    read(home)?;
    let note = redacted_note(note, &Redactor::of_process());
    let bodies = items
        .iter()
        .map(|item| json!({"item": item, "choice": choice, "note": note}))
        .collect();
    Ok(Prepared {
        kind: "choice",
        bodies,
        summary: format!(
            "Record {choice} for {}.",
            items
                .iter()
                .map(|item| item.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        junit: None,
        project_file: None,
    })
}

/// A project decision for `docs/decisions/`, dated `date`.
pub fn prepare_project_decision(
    home: &GateHome,
    workspace: &Path,
    title: &str,
    body: &str,
    task: Option<&str>,
    date: &str,
) -> Result<Prepared, CommandError> {
    let workspace = workspace.canonicalize().map_err(|failure| {
        error(
            "WORKSPACE_INVALID",
            format!("{}: {failure}", workspace.display()),
        )
    })?;
    let (file, heading, markdown) =
        crate::project::render(title, body, task, date).map_err(|failure| {
            let (code, message) = failure
                .0
                .split_once(": ")
                .unwrap_or(("DECISION_INVALID", &failure.0));
            error(code, message)
        })?;
    read(home)?;
    Ok(Prepared {
        kind: "project_decision",
        bodies: vec![json!({
            "workspace": workspace.to_string_lossy(),
            "file": file,
            "title": heading,
            "sha256": sha256_hex(markdown.as_bytes()),
        })],
        summary: format!("Write {file} in {}:\n\n{markdown}", workspace.display()),
        junit: None,
        project_file: Some((workspace, file, markdown)),
    })
}
