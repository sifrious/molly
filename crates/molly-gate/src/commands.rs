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
use crate::digest::{
    BOOTSTRAP_VERSION, bootstrap_changes, bootstrap_hashes, check_repo_path, file_sha256,
    sha256_hex, task_files,
};
use crate::gate::{Refusal, TaskFacts, approval_scope, check_before_run_in};
use crate::junit::{scope, verification};
use crate::log::{GateHome, LogError, Record, append, unfinished, witness};
use crate::person::Person;
use crate::red::{ALREADY_PASSING, MISSING_BEHAVIOR, WorkspaceProbe, classify};
use crate::worktree;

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
    snapshot: Option<(String, Vec<u8>)>,
    project_file: Option<(PathBuf, String, String)>,
}

/// Append a prepared decision for a person, then keep its files and tell the witness.
pub(crate) fn record(
    home: &GateHome,
    person: &Person,
    prepared: Prepared,
) -> Result<Vec<Record>, CommandError> {
    let mut records = Vec::new();
    // The snapshot goes first: an approval is never on record without the snapshot it names.
    if let Some((sha, bytes)) = &prepared.snapshot {
        crate::log::keep_snapshot(home, sha, bytes)?;
    }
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

/// The only environment variables the RED run inherits. Anything else, an agent's markers and
/// keys included, is cleared, so the run is the same command whoever starts it.
pub const RED_RUN_ENVIRONMENT: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR", "TERM", "SHELL",
];

/// Run the command in `dir` with a deadline and a cleared environment (only
/// [`RED_RUN_ENVIRONMENT`]), returning exit success and the output.
fn run_with_deadline(
    command: &[String],
    dir: &Path,
    timeout: Duration,
) -> Result<(bool, String), CommandError> {
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .env_clear()
        .envs(
            RED_RUN_ENVIRONMENT
                .iter()
                .filter_map(|name| std::env::var_os(name).map(|value| (*name, value))),
        )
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

/// A fresh private folder for the JUnit report: a name from 16 random bytes, created 0700 by
/// this process and never reused. A folder that already exists is never taken over.
pub(crate) fn scratch() -> Result<PathBuf, CommandError> {
    use std::os::unix::fs::DirBuilderExt;
    let failed = |failure: String| error("RED_BASELINE_MISSING", failure);
    for _ in 0..8 {
        let mut bytes = [0u8; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .map_err(|failure| failed(format!("Molly could not read /dev/urandom ({failure}).")))?;
        let dir = std::env::temp_dir().join(format!("molly-gate-{}", &sha256_hex(&bytes)[..32]));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(failure) if failure.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(failure) => return Err(failed(failure.to_string())),
        }
    }
    Err(failed(
        "Molly could not create a fresh folder for the report.".to_owned(),
    ))
}

/// Read the report only if it is what this run wrote: a regular file with one link, owned by
/// the owner of the scratch folder, written after the run started.
fn read_report(dir: &Path, junit: &Path, started: std::time::SystemTime) -> Option<Vec<u8>> {
    use std::os::unix::fs::MetadataExt;
    let folder = std::fs::symlink_metadata(dir).ok()?;
    let meta = std::fs::symlink_metadata(junit).ok()?;
    let fits = meta.is_file()
        && meta.nlink() == 1
        && meta.uid() == folder.uid()
        && meta.modified().is_ok_and(|written| written >= started);
    if !fits {
        return None;
    }
    std::fs::read(junit).ok()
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
    unfinished(home)?;
    let before = file_sha256(&task.repo, test)
        .map_err(|failure| error("TEST_PATH_INVALID", failure.to_string()))?
        .ok_or_else(|| {
            error(
                "PROTECTED_TEST_MISSING",
                format!("Create {test} before locking it."),
            )
        })?;

    let bootstrap = bootstrap_hashes(&task.repo)
        .map_err(|failure| error("TEST_PATH_INVALID", failure.to_string()))?;
    let dir = scratch()?;
    let junit = dir.join("junit.xml");
    let junit_text = junit.to_string_lossy().into_owned();
    let command: Vec<String> = request
        .command
        .iter()
        .map(|arg| arg.replace("{junit}", &junit_text))
        .collect();
    let started = std::time::SystemTime::now() - Duration::from_secs(1);
    let run = run_with_deadline(&command, &task.repo, request.timeout);
    let report = read_report(&dir, &junit, started);
    let _ = std::fs::remove_dir_all(&dir);
    let (successful, output) = run?;

    let after = file_sha256(&task.repo, test)
        .map_err(|failure| error("TEST_PATH_INVALID", failure.to_string()))?;
    let bootstrap_after = bootstrap_hashes(&task.repo)
        .map_err(|failure| error("TEST_PATH_INVALID", failure.to_string()))?;
    if after.as_deref() != Some(before.as_str()) || bootstrap_after != bootstrap {
        let mut changed = bootstrap_changes(&bootstrap, &bootstrap_after);
        if after.as_deref() != Some(before.as_str()) {
            changed.insert(0, test.to_owned());
        }
        return Err(error(
            "RED_BASELINE_INVALID",
            format!(
                "{} changed while the test ran, so this run is not a baseline of the files you would lock.",
                changed.join(", ")
            ),
        ));
    }

    // Only the locked file's cases count: another file's failure must not stand in for this
    // file's RED run.
    if let Some(found) = report
        .as_deref()
        .and_then(|bytes| scope(bytes, test, &task.repo))
    {
        if found.foreign > 0 {
            return Err(error(
                "RED_BASELINE_INVALID",
                format!(
                    "The report holds {} test cases from files other than {test}. Run only {test} so its own failure is the baseline.",
                    found.foreign
                ),
            ));
        }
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
    let found = report
        .as_deref()
        .and_then(|bytes| scope(bytes, test, &task.repo));
    if found.is_none_or(|found| found.own_failing == 0) {
        return Err(error(
            "RED_BASELINE_INVALID",
            format!(
                "No test case of {test} failed in the report, so there is no RED baseline for it."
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
        "bootstrap": bootstrap,
        "bootstrap_version": BOOTSTRAP_VERSION,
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
        "Lock {test} for task {} at sha256 {before}.\nRepository: {}\nRED command: {}\nThe RED run failed for missing behavior: {} of {tests} tests failed ({}).\nReason: {reason}\nAfter the lock, no run may change this file.",
        task.id,
        task.repo.display(),
        request.command.join(" "),
        failing.len(),
        failing.join("; "),
    );
    Ok(Prepared {
        kind: "test_lock",
        bodies: vec![body],
        summary,
        junit: Some((junit_sha256, report)),
        snapshot: None,
        project_file: None,
    })
}

/// What a run's `verdict.json` says, as an approval reads it, and the `candidate.diff` beside it.
struct RunVerdict {
    sha256: String,
    outcome: String,
    task: String,
    diff: Vec<u8>,
    diff_sha256: String,
    source_revision: Option<String>,
}

/// Read a regular file that is no link.
fn regular_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|failure| failure.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".to_owned());
    }
    std::fs::read(path).map_err(|failure| failure.to_string())
}

/// A run's verdict as a person names it: the evidence root the run wrote to (`molly-core run
/// --evidence`) and the `verdict.json` in it.
#[derive(Clone, Copy, Debug)]
pub struct VerdictAt<'a> {
    pub evidence: &'a Path,
    pub file: &'a Path,
}

/// Read the verdict of `run_id`: `verdict.json` directly in the run's evidence folder
/// (`<evidence>/<run_id>/verdict.json`, as `molly-core run` writes it), no symbolic link, with
/// `outcome` `PASS`, the `task` it verified, and the `diff_sha256` of the `candidate.diff` that
/// sits beside it, naming `run_id` itself.
fn read_verdict(at: VerdictAt<'_>, run_id: &str) -> Result<RunVerdict, CommandError> {
    let path = at.file;
    let unreadable = |failure: String| {
        error(
            "VERDICT_UNREADABLE",
            format!("{}: {failure}", path.display()),
        )
    };
    let invalid = |text: String| error("VERDICT_INVALID", text);
    let bytes = regular_file(path).map_err(unreadable)?;
    let real = std::fs::canonicalize(path).map_err(|failure| unreadable(failure.to_string()))?;
    let folder = real.parent().unwrap_or(Path::new("/"));
    let root = std::fs::canonicalize(at.evidence).map_err(|failure| {
        error(
            "VERDICT_UNREADABLE",
            format!("the evidence root {}: {failure}", at.evidence.display()),
        )
    })?;
    // The real path, links resolved, must be the run's own folder directly in the evidence
    // root: a folder named after the run anywhere else, or a link to one, is not the run's.
    if real != root.join(run_id).join("verdict.json") {
        return Err(invalid(format!(
            "{} is not <evidence>/{run_id}/verdict.json in the evidence root {}. Give the verdict.json that run wrote.",
            path.display(),
            root.display()
        )));
    }
    let document: Value = serde_json::from_slice(&bytes)
        .map_err(|_| invalid("The verdict file is not JSON.".to_owned()))?;
    if document["run_id"] != json!(run_id) {
        return Err(invalid(format!(
            "The verdict names run {}, not {run_id}. A verdict written before runs named themselves in it is approved with --without-pass.",
            document["run_id"]
        )));
    }
    let outcome = document["outcome"].as_str().unwrap_or_default().to_owned();
    if outcome != "PASS" {
        return Err(error(
            "APPROVAL_NOT_REQUESTED",
            format!(
                "Approve a run only after its verdict is PASS; run {run_id} says {}.",
                if outcome.is_empty() {
                    "nothing"
                } else {
                    &outcome
                }
            ),
        ));
    }
    let text = |field: &str| {
        document[field]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| invalid(format!("The verdict names no {field}.")))
    };
    let task = text("task")?;
    let diff_sha256 = text("diff_sha256")?;
    let diff = regular_file(&folder.join("candidate.diff")).map_err(|failure| {
        invalid(format!(
            "The candidate.diff of run {run_id} cannot be read ({failure})."
        ))
    })?;
    if sha256_hex(&diff) != diff_sha256 {
        return Err(invalid(format!(
            "The candidate.diff of run {run_id} is not the diff its verdict names."
        )));
    }
    Ok(RunVerdict {
        sha256: sha256_hex(&bytes),
        outcome,
        task,
        diff,
        diff_sha256,
        source_revision: document["source_revision"].as_str().map(str::to_owned),
    })
}

/// The paths a `git diff` changes, from its `diff --git a/<path> b/<path>` lines.
fn diff_paths(diff: &[u8]) -> Result<Vec<String>, CommandError> {
    let text = String::from_utf8_lossy(diff);
    let mut paths = Vec::new();
    for line in text.lines().filter(|line| line.starts_with("diff --git ")) {
        let rest = &line["diff --git ".len()..];
        let (old, new) = rest
            .strip_prefix("a/")
            .and_then(|rest| rest.split_once(" b/"))
            .ok_or_else(|| error("VERDICT_INVALID", format!("candidate.diff says {line:?}")))?;
        for path in [old, new] {
            if !paths.iter().any(|seen| seen == path) {
                paths.push(path.to_owned());
            }
        }
    }
    Ok(paths)
}

/// The authorized files as the run's `candidate.diff` makes them from the base the run worked
/// on: the commit `source_revision` of the task's repository. The diff may touch authorized
/// files only.
fn candidate_files(
    task: &TaskFacts,
    verdict: &RunVerdict,
    run_id: &str,
) -> Result<BTreeMap<String, Option<(String, String)>>, CommandError> {
    let revision = verdict.source_revision.as_deref().ok_or_else(|| {
        error(
            "APPROVAL_BASE_UNKNOWN",
            format!(
                "Run {run_id} names no source_revision, so the gate cannot rebuild what it verified. Give the task a revision and run it again, or approve with --without-pass."
            ),
        )
    })?;
    if task.revision.as_deref() != Some(revision) {
        return Err(error(
            "VERDICT_INVALID",
            format!(
                "Run {run_id} worked on {revision}, and the task names {}.",
                task.revision.as_deref().unwrap_or("no revision")
            ),
        ));
    }
    let outside: Vec<String> = diff_paths(&verdict.diff)?
        .into_iter()
        .filter(|path| !task.authorized_files.contains(path))
        .collect();
    if !outside.is_empty() {
        return Err(error(
            "VERDICT_INVALID",
            format!(
                "The candidate.diff of run {run_id} changes files the task does not authorize: {}.",
                outside.join(", ")
            ),
        ));
    }
    let base = task
        .authorized_files
        .iter()
        .map(|path| {
            worktree::entry_at(&task.repo, revision, path)
                .map(|entry| (path.clone(), entry))
                .map_err(|failure| error("APPROVAL_BASE_UNKNOWN", failure))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let after = worktree::apply_to(&base, &verdict.diff)
        .map_err(|failure| error("APPROVAL_DIGEST_MISMATCH", failure))?;
    Ok(after
        .into_iter()
        .map(|(path, entry)| (path, entry.map(|(mode, bytes)| (mode, sha256_hex(&bytes)))))
        .collect())
}

/// What the person reads of a diff: at most this many lines.
const DIFF_LINES_SHOWN: usize = 400;

/// What a PASS means, in every PASS verdict and in the approval prompt.
pub const PASS_MEANS: &str = "A PASS means the test program reported success for the locked tests on this candidate. It does not mean the code is correct: read the diff.";

/// Approve the files of one run as they are now: the locked tests and every authorized file.
///
/// With a verdict ([`read_verdict`]), the approval is bound to that run: its verdict must be
/// `PASS` for this task, and every authorized file in the work tree must be what the run's
/// `candidate.diff` makes of the base it verified ([`candidate_files`]). The person reads the
/// verdict's task, run and outcome and the diff itself, and the record keeps the verdict's
/// digest. Without one, the record says `without_pass`, and `approve-and-land` lands it only
/// when the person types `--without-pass`.
pub fn prepare_approval(
    home: &GateHome,
    task_file: &Path,
    run_id: &str,
    verdict: Option<VerdictAt<'_>>,
) -> Result<Prepared, CommandError> {
    let task = TaskFacts::read(task_file).map_err(|text| error("TASK_INVALID", text))?;
    if run_id.trim().is_empty()
        || run_id.len() > 200
        || run_id.contains(['/', '\\', '\0'])
        || run_id == "."
        || run_id == ".."
    {
        return Err(error(
            "RUN_ID_INVALID",
            "Name the run to approve: one folder name, as molly-core run --run-id gave it.",
        ));
    }
    check_before_run_in(home, &task, task_file)?;
    let verdict = match verdict {
        Some(at) => Some(read_verdict(at, run_id)?),
        None => None,
    };
    if let Some(verdict) = &verdict
        && verdict.task != task.id
    {
        return Err(error(
            "VERDICT_INVALID",
            format!(
                "The verdict of run {run_id} is for task {}, not {}.",
                verdict.task, task.id
            ),
        ));
    }
    let (test, paths) = approval_scope(&task);
    let (hashes, digest) = task_files(&task.repo, &test, &paths)
        .map_err(|failure| error("FILE_UNREADABLE", failure.to_string()))?;
    if let Some(verdict) = &verdict {
        let made = candidate_files(&task, verdict, run_id)?;
        // Bytes and mode both: an execute bit the diff did not set is not what the run verified.
        let differ: Vec<String> = made
            .iter()
            .filter_map(|(path, expected)| {
                let hash = hashes.get(path).cloned().flatten();
                let mode = std::fs::symlink_metadata(task.repo.join(path))
                    .ok()
                    .map(|meta| worktree::git_mode(&meta).to_owned());
                let found = hash.zip(mode).map(|(hash, mode)| (mode, hash));
                match (expected, found) {
                    (Some((mode, hash)), Some((found_mode, found_hash))) => {
                        if *hash != found_hash {
                            Some(path.clone())
                        } else if *mode != found_mode {
                            Some(format!("{path} (mode {found_mode}, the diff makes {mode})"))
                        } else {
                            None
                        }
                    }
                    (None, None) => None,
                    _ => Some(path.clone()),
                }
            })
            .collect();
        if !differ.is_empty() {
            return Err(error(
                "APPROVAL_DIGEST_MISMATCH",
                format!(
                    "The work tree is not what run {run_id} verified: {} differ from its candidate.diff applied to {}. Apply that diff to a clean checkout of the revision, then approve.",
                    differ.join(", "),
                    verdict.source_revision.as_deref().unwrap_or_default()
                ),
            ));
        }
    }
    let tree = worktree::snapshot(&task.repo).map_err(|failure| {
        error(
            "WORKTREE_UNREADABLE",
            format!("Molly approves only a git work tree it can read: {failure}"),
        )
    })?;
    let (tree_sha256, tree_bytes) = worktree::stored(&tree);
    // The mode each approved file lands with, so a later chmod cannot change what lands.
    let file_modes: BTreeMap<String, Value> = hashes
        .iter()
        .filter(|(_, hash)| hash.is_some())
        .map(|(path, _)| {
            let mode = std::fs::symlink_metadata(task.repo.join(path))
                .map(|meta| worktree::git_mode(&meta))
                .map_err(|failure| error("FILE_UNREADABLE", format!("{path}: {failure}")))?;
            Ok((path.clone(), json!(mode)))
        })
        .collect::<Result<_, CommandError>>()?;
    let files: BTreeMap<String, Value> = hashes
        .iter()
        .map(|(path, hash)| (path.clone(), json!(hash)))
        .collect();
    let lines: Vec<String> = hashes
        .iter()
        .map(|(path, hash)| format!("  {path}  {}", hash.as_deref().unwrap_or("(missing)")))
        .collect();
    let what = match &verdict {
        Some(verdict) => {
            let text = String::from_utf8_lossy(&verdict.diff);
            let all: Vec<&str> = text.lines().collect();
            let shown = all.iter().take(DIFF_LINES_SHOWN).copied().collect::<Vec<_>>();
            let more = all.len().saturating_sub(DIFF_LINES_SHOWN);
            format!(
                "Run {run_id} verified task {} with outcome {} on revision {}.\n{PASS_MEANS}\nThe change it verified (candidate.diff, sha256 {}):\n{}{}",
                verdict.task,
                verdict.outcome,
                verdict.source_revision.as_deref().unwrap_or_default(),
                verdict.diff_sha256,
                shown.join("\n"),
                if more > 0 {
                    format!("\n... {more} more lines: read the whole candidate.diff before you approve.")
                } else {
                    String::new()
                }
            )
        }
        None => "No verdict was given: you are approving WITHOUT MOLLY'S PASS. Nothing checked these files against a run; approve-and-land refuses this approval unless you type --without-pass there too.".to_owned(),
    };
    let summary = format!(
        "{what}\n\nApprove run {run_id} of task {} with these files exactly as they are:\n{}\nDigest {digest}.\nHEAD {}. Molly hashed all {} files of the work tree, untracked and ignored ones included.\nAny change to any file of the work tree, a new file, a mode change, a git config or index flag change, or a new HEAD after this voids the approval. Approve right before landing.",
        task.id,
        lines.join("\n"),
        tree["head"].as_str().unwrap_or("(no commit)"),
        worktree::file_count(&tree),
    );
    Ok(Prepared {
        kind: "approval",
        bodies: vec![json!({
            "task_id": task.id,
            "run_id": run_id,
            "test_path": test,
            "paths": paths,
            "files": files,
            "file_modes": file_modes,
            "digest": digest,
            "verdict_sha256": verdict.as_ref().map(|verdict| verdict.sha256.clone()),
            "diff_sha256": verdict.as_ref().map(|verdict| verdict.diff_sha256.clone()),
            "source_revision": verdict.as_ref().and_then(|verdict| verdict.source_revision.clone()),
            "without_pass": verdict.is_none(),
            "worktree_sha256": tree_sha256,
            "worktree_files": worktree::file_count(&tree),
        })],
        summary,
        junit: None,
        snapshot: Some((tree_sha256, tree_bytes)),
        project_file: None,
    })
}

/// The tiers a person can pin a task to (`common.schema.json#/$defs/tier`).
pub const TIERS: &[&str] = &["local", "haiku", "sonnet", "opus"];

/// The repository of a task as the gate records it: its real path.
fn real_repo(task: &TaskFacts) -> Result<String, CommandError> {
    std::fs::canonicalize(&task.repo)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|failure| {
            error(
                "TASK_INVALID",
                format!("{}: {failure}", task.repo.display()),
            )
        })
}

/// Pin the task in `task_file` to `tier`: a `tier_pin` record bound to the task's id and its
/// repository. A hand-off's `pinned_tier` routes only when it names such a record
/// (`gate::resolve_pin`).
pub fn prepare_pin(
    home: &GateHome,
    task_file: &Path,
    tier: &str,
    reason: Option<&str>,
) -> Result<Prepared, CommandError> {
    if !TIERS.contains(&tier) {
        return Err(error(
            "DECISION_INVALID",
            format!("Pin one of {}.", TIERS.join(", ")),
        ));
    }
    let task = TaskFacts::read(task_file).map_err(|text| error("TASK_INVALID", text))?;
    let repo = real_repo(&task)?;
    unfinished(home)?;
    let reason = redacted_note(reason, &Redactor::of_process());
    Ok(Prepared {
        kind: "tier_pin",
        bodies: vec![json!({"task_id": task.id, "repo": repo, "tier": tier, "reason": reason})],
        summary: format!(
            "Pin task {} in {repo} to the {tier} tier. A run of this task routes to {tier} whatever the routing rules say, except that a change in a sensitive area is never routed lower.",
            task.id
        ),
        junit: None,
        snapshot: None,
        project_file: None,
    })
}

/// Confirm that the task's authorized files are the native side of its change: a
/// `mapping_confirmation` record bound to the task's id, its repository and those files. A
/// hand-off that says `mapping.confirmed_by: "person"` passes the gate only with one.
pub fn prepare_mapping(home: &GateHome, task_file: &Path) -> Result<Prepared, CommandError> {
    let task = TaskFacts::read(task_file).map_err(|text| error("TASK_INVALID", text))?;
    let repo = real_repo(&task)?;
    unfinished(home)?;
    let mut files = task.authorized_files.clone();
    files.sort();
    Ok(Prepared {
        kind: "mapping_confirmation",
        bodies: vec![json!({"task_id": task.id, "repo": repo, "native_files": files})],
        summary: format!(
            "Confirm that these files of {repo} are where task {} changes the native build:\n{}",
            task.id,
            files
                .iter()
                .map(|file| format!("  {file}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        junit: None,
        snapshot: None,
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
    unfinished(home)?;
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
        snapshot: None,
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
    unfinished(home)?;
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
        snapshot: None,
        project_file: Some((workspace, file, markdown)),
    })
}

/// Why `approve-and-land` stopped: a gate refusal (exit 6, the `gate_refusal` document) or a
/// command failure (exit 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LandingError {
    Refused(Refusal),
    Failed(CommandError),
}

/// A landing ready to move its branch: the approval it lands, the commit built from the
/// approved bytes, and the branch and parent `git update-ref` checks. Nothing has moved yet.
#[derive(Debug, Clone, PartialEq)]
pub struct LandingPlan {
    pub task_id: String,
    pub run_id: String,
    pub task_file: PathBuf,
    pub repo: PathBuf,
    pub approval_id: String,
    /// `refs/heads/<name>`: the branch `HEAD` named at approval.
    pub branch: String,
    pub commit: String,
    /// The approved `HEAD`, `None` when the branch had no commit.
    pub parent: Option<String>,
    pub files: Vec<String>,
    pub gate: crate::gate::Pass,
    /// What the person confirms.
    pub summary: String,
}

/// Refuse an empty message or an author git cannot write as one header line.
fn landing_text(message: &str, author: (&str, &str)) -> Result<(), CommandError> {
    if message.trim().is_empty() {
        return Err(error(
            "LANDING_INVALID",
            "Give the commit message to land with.",
        ));
    }
    for (what, value) in [("author name", author.0), ("author email", author.1)] {
        if value.trim().is_empty() {
            return Err(error("LANDING_INVALID", format!("Give the {what}.")));
        }
        if value
            .chars()
            .any(|c| c.is_control() || c == '<' || c == '>')
        {
            return Err(error(
                "LANDING_INVALID",
                format!("The {what} may not hold control characters, < or >."),
            ));
        }
    }
    Ok(())
}

/// Check the approval of `run_id` and build the commit that lands it, moving nothing: the
/// first half of `approve-and-land` (r5.md decision 9 "Landing"). The branch is the one the
/// approval's snapshot `HEAD` named; a detached `HEAD` is refused. The commit is
/// [`worktree::landing_commit`] on the approved `HEAD`, with the message given and two
/// trailers naming the run and the approval.
pub(crate) fn prepare_landing_in(
    home: &GateHome,
    task_file: &Path,
    run_id: &str,
    message: &str,
    author: (&str, &str),
    without_pass: bool,
) -> Result<LandingPlan, LandingError> {
    let task = TaskFacts::read(task_file)
        .map_err(|text| LandingError::Failed(error("TASK_INVALID", text)))?;
    landing_text(message, author).map_err(LandingError::Failed)?;
    let approved = crate::gate::check_approval_record_in(home, &task, task_file, run_id)
        .map_err(LandingError::Refused)?;
    let approval = &approved.approval;
    // An approval that no PASS of the run backs lands only when the person says so here too.
    let unbound = approval.body["without_pass"] != json!(false)
        || approval.body["verdict_sha256"].as_str().is_none();
    if unbound && !without_pass {
        return Err(LandingError::Refused(Refusal {
            code: "HUMAN_APPROVAL_REQUIRED",
            message: format!(
                "HUMAN_APPROVAL_REQUIRED: Approval {} of run {run_id} was recorded without Molly's PASS. Land it only if you mean to: add --without-pass, or approve again with --verdict <evidence>/{run_id}/verdict.json.",
                approval.id
            ),
            command: format!(
                "molly-gate approve --task {} --run-id {run_id} --verdict <evidence>/{run_id}/verdict.json",
                task_file.display()
            ),
        }));
    }
    let branch = approved
        .head_ref
        .clone()
        .filter(|name| name.starts_with("refs/heads/"))
        .ok_or_else(|| {
            LandingError::Failed(error(
                "LANDING_BRANCH_UNKNOWN",
                format!(
                    "HEAD named no branch when approval {} was recorded (a detached HEAD), so there is no branch to land on. Check out the branch, approve again, then land.",
                    approval.id
                ),
            ))
        })?;
    let mismatch = |text: String| {
        LandingError::Refused(Refusal {
            code: "APPROVAL_DIGEST_MISMATCH",
            message: format!(
                "APPROVAL_DIGEST_MISMATCH: Approval {} cannot land: {text}.",
                approval.id
            ),
            command: format!(
                "molly-gate approve --task {} --run-id {run_id}",
                task_file.display()
            ),
        })
    };
    let files = worktree::approved_files(&approval.body).map_err(mismatch)?;
    let full_message = format!(
        "{}\n\nMolly-Run: {run_id}\nMolly-Approval: {}\n",
        message.trim_end(),
        approval.id
    );
    let landing = worktree::landing_commit(
        &task.repo,
        approved.head.as_deref(),
        &files,
        &full_message,
        author,
    )
    .map_err(mismatch)?;
    if landing.parent != approved.head {
        return Err(mismatch(
            "the commit was built on another parent than the approved HEAD".to_owned(),
        ));
    }
    let summary = format!(
        "Land run {run_id} of task {} (approval {}):\nmove {branch} from {} to {}, a commit of these approved files:\n{}\nby {} <{}>.",
        task.id,
        approval.id,
        landing.parent.as_deref().unwrap_or("(no commit)"),
        landing.commit,
        files
            .keys()
            .map(|path| format!("  {path}"))
            .collect::<Vec<_>>()
            .join("\n"),
        author.0,
        author.1,
    );
    Ok(LandingPlan {
        task_id: task.id.clone(),
        run_id: run_id.to_owned(),
        task_file: task_file.to_path_buf(),
        repo: task.repo.clone(),
        approval_id: approval.id.clone(),
        branch,
        commit: landing.commit,
        parent: landing.parent,
        files: files.keys().cloned().collect(),
        gate: approved.pass,
        summary,
    })
}

/// Move the plan's branch to its commit, for a person: `git update-ref <branch> <commit>
/// <parent>`. A branch that moved after [`prepare_landing_in`] is refused by git and left where
/// it is (`APPROVAL_DIGEST_MISMATCH`, exit 6). Writes nothing to the decisions log: the
/// approval is the decision, and git's reflog names it.
pub(crate) fn land(person: &Person, plan: &LandingPlan) -> Result<Value, LandingError> {
    let reason = format!(
        "molly-gate approve-and-land: run {} approval {} by {}",
        plan.run_id,
        plan.approval_id,
        person.name()
    );
    if let Err(failure) = worktree::move_branch(
        &plan.repo,
        &plan.branch,
        &plan.commit,
        plan.parent.as_deref(),
        &reason,
    ) {
        let tip = worktree::branch_tip(&plan.repo, &plan.branch);
        return Err(match tip {
            Ok(tip) if tip != plan.parent => LandingError::Refused(Refusal {
                code: "APPROVAL_DIGEST_MISMATCH",
                message: format!(
                    "APPROVAL_DIGEST_MISMATCH: {} moved to {} after approval {} was checked (it was {}), so nothing landed and the branch was left where it is.",
                    plan.branch,
                    tip.as_deref().unwrap_or("nothing"),
                    plan.approval_id,
                    plan.parent.as_deref().unwrap_or("no commit"),
                ),
                command: format!(
                    "molly-gate approve --task {} --run-id {}",
                    plan.task_file.display(),
                    plan.run_id
                ),
            }),
            _ => LandingError::Failed(error("LANDING_FAILED", failure)),
        });
    }
    Ok(json!({
        "status": "landed",
        "task_id": plan.task_id,
        "run_id": plan.run_id,
        "approval_id": plan.approval_id,
        "branch": plan.branch,
        "commit": plan.commit,
        "parent": plan.parent,
        "files": plan.files,
        "landed_by": person.name(),
        "gate": plan.gate.to_json(),
    }))
}

/// Record a `test_lock` automatically when `~/.molly/gate/settings.json` carries a recorded
/// `auto_lock` approval. Still runs `prepare_lock` (verifying the RED baseline, test digest,
/// bootstrap hashes, and `task.protected`) and refuses with `AUTO_LOCK_NOT_APPROVED` when no
/// approval is recorded.
pub fn record_auto_lock(home: &GateHome, request: &LockRequest) -> Result<Record, CommandError> {
    let config = crate::log::auto_lock_config(home)?.ok_or_else(|| {
        error(
            "AUTO_LOCK_NOT_APPROVED",
            "Automatic test locking is not approved in ~/.molly/gate/settings.json. Run `molly-gate approve-auto-lock` from a terminal to enable it.",
        )
    })?;
    let task = TaskFacts::read(&request.task_file).map_err(|text| error("TASK_INVALID", text))?;
    let log = crate::log::read(home)?;
    let target = json!({"task_id": task.id, "test_path": request.test});
    if let Some(reason) = crate::log::auto_lock_refusal(&log, &target, false) {
        return Err(error("HUMAN_APPROVAL_REQUIRED", reason));
    }
    let prepared = prepare_lock(home, request)?;
    let person = Person::from_auto_lock(&config);
    // append checks again while it holds the decision log's exclusive lock.
    let records = record(home, &person, prepared)?;
    records
        .into_iter()
        .next()
        .ok_or_else(|| error("DECISION_LOG_EMPTY", "No lock record was written."))
}

#[cfg(test)]
mod auto_lock_tests {
    use super::*;
    use crate::cli;
    use crate::gate::{check_before_run_in, check_handoff_in};
    use crate::log::{AutoLockConfig, GateHome, auto_lock_config, write_auto_lock_config};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "molly-gate-auto-lock-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn init_repo(dir: &Path) -> String {
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        run(&["init", "-q"]);
        run(&["config", "user.name", "Mary Perry"]);
        run(&[
            "config",
            "user.email",
            "83845130+sifrious@users.noreply.github.com",
        ]);
        std::fs::create_dir_all(dir.join("tests/Feature")).unwrap();
        std::fs::write(
            dir.join("tests/Feature/AutoLockTest.php"),
            "<?php\ntest('fails on base', fn () => expect(true)->toBeFalse());\n",
        )
        .unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "base"]);
        run(&["rev-parse", "HEAD"])
    }

    fn fake_red_command(test_rel: &str) -> Vec<String> {
        let script = format!(
            r#"cat > "$1" <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="AutoLockTest" tests="1" assertions="1" errors="0" failures="1">
    <testcase name="fails on base" class="Tests\Feature\AutoLockTest" file="{test_rel}" line="2" assertions="1">
      <failure type="ExpectationFailedException">Failed asserting that true is false.</failure>
    </testcase>
  </testsuite>
</testsuites>
XML
exit 1"#
        );
        vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            script,
            "--".to_owned(),
            "{junit}".to_owned(),
        ]
    }

    #[test]
    fn auto_lock_refuses_without_recorded_approval() {
        let root = temp_dir("refuses");
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let rev = init_repo(&repo);
        let home = GateHome::at(root.join("gate"));
        let test_rel = "tests/Feature/AutoLockTest.php";
        let task_file = root.join("task.json");
        std::fs::write(
            &task_file,
            serde_json::to_string_pretty(&json!({
                "id": "MME-9999",
                "repo": repo.to_string_lossy(),
                "revision": rev,
                "authorized_files": ["src/Foo.php"],
                "protected": [test_rel],
                "required_tests": [test_rel],
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(auto_lock_config(&home).unwrap(), None);
        let err = record_auto_lock(
            &home,
            &LockRequest {
                task_file: task_file.clone(),
                test: test_rel.to_owned(),
                reason: "Auto lock attempt without approval".to_owned(),
                command: fake_red_command(test_rel),
                timeout: Duration::from_secs(30),
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "AUTO_LOCK_NOT_APPROVED");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_lock_records_valid_lock_and_keeps_locked_test_immutable() {
        let root = temp_dir("works");
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let rev = init_repo(&repo);
        let gate_dir = root.join("gate");
        let home = GateHome::at(&gate_dir);
        let cfg = AutoLockConfig {
            approved_by: "Mary Perry".to_owned(),
            approved_at: "2026-12-30T15:54:00-05:00".to_owned(),
            reason: Some("Approved automatic test lock".to_owned()),
        };
        write_auto_lock_config(&home, &cfg).unwrap();
        assert_eq!(auto_lock_config(&home).unwrap(), Some(cfg));
        let test_rel = "tests/Feature/AutoLockTest.php";
        let task_doc = json!({
            "id": "MME-9998",
            "repo": repo.to_string_lossy(),
            "revision": rev,
            "authorized_files": ["src/Foo.php"],
            "protected": [test_rel],
            "required_tests": [test_rel],
        });
        let task_file = root.join("task.json");
        std::fs::write(&task_file, serde_json::to_string_pretty(&task_doc).unwrap()).unwrap();
        let record = record_auto_lock(
            &home,
            &LockRequest {
                task_file: task_file.clone(),
                test: test_rel.to_owned(),
                reason: "Step 4 auto-locked RED test".to_owned(),
                command: fake_red_command(test_rel),
                timeout: Duration::from_secs(30),
            },
        )
        .unwrap();
        assert_eq!(record.kind, "test_lock");
        assert_eq!(record.by["name"], json!("Mary Perry"));
        assert_eq!(record.by["confirmation"], json!("auto_lock"));
        let facts = TaskFacts::read(&task_file).unwrap();
        check_before_run_in(&home, &facts, &task_file).unwrap();
        let handoff = json!({
            "task": task_doc,
            "mapping": {"confirmed_by": "rule"},
            "test_lock": lock_output(&record),
        });
        check_handoff_in(&home, &handoff, &task_file).unwrap();
        let audit = cli::run(&[
            "audit".to_owned(),
            "--gate-home".to_owned(),
            gate_dir.to_string_lossy().into_owned(),
        ]);
        assert_eq!(audit.code, 0, "audit stderr: {}", audit.stderr);
        let out = audit.stdout.unwrap();
        assert_eq!(out["status"], json!("ok"));
        assert_eq!(out["auto_locked"], json!([record.id]));
        std::fs::write(
            repo.join(test_rel),
            "<?php\ntest('tampered', fn () => expect(true)->toBeTrue());\n",
        )
        .unwrap();
        let refusal = check_before_run_in(&home, &facts, &task_file).unwrap_err();
        assert_eq!(refusal.code, "APPROVAL_DIGEST_MISMATCH");
        let unprotected_file = root.join("task-unprotected.json");
        std::fs::write(
            &unprotected_file,
            serde_json::to_string_pretty(&json!({
                "id": "MME-9998",
                "repo": repo.to_string_lossy(),
                "revision": rev,
                "authorized_files": ["src/Foo.php"],
                "protected": [],
                "required_tests": [test_rel],
            }))
            .unwrap(),
        )
        .unwrap();
        let facts2 = TaskFacts::read(&unprotected_file).unwrap();
        let refusal2 = check_before_run_in(&home, &facts2, &unprotected_file).unwrap_err();
        assert_eq!(refusal2.code, "TEST_NOT_LOCKED");
        let _ = std::fs::remove_dir_all(&root);
    }

    struct Fixture {
        root: PathBuf,
        repo: PathBuf,
        home: GateHome,
        task_file: PathBuf,
    }

    const TEST: &str = "tests/Feature/AutoLockTest.php";
    const OTHER: &str = "tests/Feature/OtherTest.php";

    impl Fixture {
        fn new(name: &str) -> Self {
            let root = temp_dir(name);
            let repo = root.join("repo");
            std::fs::create_dir_all(&repo).unwrap();
            init_repo(&repo);
            std::fs::write(repo.join("phpunit.xml"), "<phpunit />\n").unwrap();
            let home = GateHome::at(root.join("gate"));
            write_auto_lock_config(
                &home,
                &AutoLockConfig {
                    approved_by: "Mary Perry".to_owned(),
                    approved_at: "2026-12-30T15:54:00-05:00".to_owned(),
                    reason: None,
                },
            )
            .unwrap();
            let task_file = root.join("task.json");
            std::fs::write(
                &task_file,
                json!({
                    "id": "MME-9997",
                    "repo": repo.to_string_lossy(),
                    "authorized_files": ["src/Foo.php"],
                    "protected": ["tests/Feature/**"],
                    "required_tests": [TEST],
                })
                .to_string(),
            )
            .unwrap();
            Self {
                root,
                repo,
                home,
                task_file,
            }
        }

        fn request(&self, test: &str) -> LockRequest {
            LockRequest {
                task_file: self.task_file.clone(),
                test: test.to_owned(),
                reason: "Lock the RED test".to_owned(),
                command: fake_red_command(test),
                timeout: Duration::from_secs(30),
            }
        }

        fn require(&self, tests: &[&str]) {
            let mut task: Value =
                serde_json::from_slice(&std::fs::read(&self.task_file).unwrap()).unwrap();
            task["required_tests"] = json!(tests);
            std::fs::write(&self.task_file, task.to_string()).unwrap();
        }

        fn check(&self) -> Result<crate::gate::Pass, Refusal> {
            let facts = TaskFacts::read(&self.task_file).unwrap();
            check_before_run_in(&self.home, &facts, &self.task_file)
        }

        fn refuses_auto(&self, test: &str) {
            let before = std::fs::read(self.home.log_path()).unwrap();
            let head = std::fs::read(self.home.head_path()).unwrap();
            let err = record_auto_lock(&self.home, &self.request(test)).unwrap_err();
            assert_eq!(err.code, "HUMAN_APPROVAL_REQUIRED", "{err}");
            assert!(err.message.contains("without --auto"), "{err}");
            assert_eq!(std::fs::read(self.home.log_path()).unwrap(), before);
            assert_eq!(std::fs::read(self.home.head_path()).unwrap(), head);
        }

        fn edit_test(&self) {
            std::fs::write(
                self.repo.join(TEST),
                "<?php\ntest('edited', fn () => expect(false)->toBeTrue());\n",
            )
            .unwrap();
        }

        fn person_lock(&self) -> Record {
            let prepared = prepare_lock(&self.home, &self.request(TEST)).unwrap();
            record(&self.home, &Person::for_tests("Mary Perry"), prepared)
                .unwrap()
                .remove(0)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn auto_lock_refuses_to_replace_an_automatic_lock() {
        let f = Fixture::new("repeat-auto");
        let first = record_auto_lock(&f.home, &f.request(TEST)).unwrap();

        f.refuses_auto(TEST);
        f.check().unwrap();

        f.edit_test();
        assert_eq!(f.check().unwrap_err().code, "APPROVAL_DIGEST_MISMATCH");
        f.refuses_auto(TEST);
        assert_eq!(f.check().unwrap_err().code, "APPROVAL_DIGEST_MISMATCH");

        // Appending checks again, for a lock prepared concurrently.
        let prepared = prepare_lock(&f.home, &f.request(TEST)).unwrap();
        let config = auto_lock_config(&f.home).unwrap().unwrap();
        let auto = Person::from_auto_lock(&config);
        let err = record(&f.home, &auto, prepared).unwrap_err();
        assert_eq!(err.code, "HUMAN_APPROVAL_REQUIRED");
        assert_eq!(crate::log::read(&f.home).unwrap().records, vec![first]);
    }

    fn person_lock_case(changed: &str) {
        let name = if changed == TEST {
            "person-test"
        } else {
            "person-bootstrap"
        };
        let f = Fixture::new(name);
        f.person_lock();
        f.check().unwrap();

        if changed == TEST {
            f.edit_test();
        } else {
            std::fs::write(
                f.repo.join("phpunit.xml"),
                "<phpunit bootstrap=\"changed.php\" />\n",
            )
            .unwrap();
        }
        assert_eq!(f.check().unwrap_err().code, "APPROVAL_DIGEST_MISMATCH");
        f.refuses_auto(TEST);
        assert_eq!(f.check().unwrap_err().code, "APPROVAL_DIGEST_MISMATCH");

        if changed == "phpunit.xml" {
            std::fs::copy(f.repo.join(TEST), f.repo.join(OTHER)).unwrap();
            f.require(&[OTHER]);
            f.refuses_auto(OTHER);
            f.require(&[TEST]);
        }

        // The person path can still replace the lock.
        f.person_lock();
        f.check().unwrap();
    }

    #[test]
    fn auto_lock_refuses_to_replace_a_person_lock() {
        person_lock_case(TEST);
    }

    #[test]
    fn auto_lock_refuses_to_replace_a_person_lock_after_phpunit_change() {
        person_lock_case("phpunit.xml");
    }

    #[test]
    fn auto_lock_refuses_bootstrap_changes_and_previous_automatic_replacements() {
        let f = Fixture::new("auto-bootstrap");
        let original = record_auto_lock(&f.home, &f.request(TEST)).unwrap();
        std::fs::copy(f.repo.join(TEST), f.repo.join(OTHER)).unwrap();

        std::fs::write(f.repo.join("phpunit.xml"), "<phpunit changed=\"yes\" />\n").unwrap();
        f.refuses_auto(TEST);
        assert_eq!(f.check().unwrap_err().code, "APPROVAL_DIGEST_MISMATCH");

        std::fs::write(f.repo.join("phpunit.xml"), "<phpunit />\n").unwrap();
        f.require(&[TEST, OTHER]);
        record_auto_lock(&f.home, &f.request(OTHER)).unwrap();
        f.check().unwrap();

        // Write a replacement as the earlier automatic version did.
        let legacy = GateHome::at(f.root.join("legacy-gate"));
        let person = Person::for_tests("Mary Perry");
        let first = append(&legacy, &person, "test_lock", original.body.clone()).unwrap();
        f.edit_test();
        f.require(&[TEST]);
        let mut changed = original.body.clone();
        changed["digest"] = json!(file_sha256(&f.repo, TEST).unwrap().unwrap());
        let config = auto_lock_config(&f.home).unwrap().unwrap();
        let replacement = crate::log::line(
            2,
            &first.sha256,
            first.at_ms,
            "test_lock",
            &Person::from_auto_lock(&config).evidence(),
            &changed,
        )
        .unwrap();
        let raw = std::fs::read_to_string(legacy.log_path()).unwrap();
        std::fs::write(legacy.log_path(), format!("{raw}{replacement}\n")).unwrap();
        std::fs::write(
            legacy.head_path(),
            json!({"seq": 2, "sha256": crate::digest::sha256_hex(replacement.as_bytes())})
                .to_string(),
        )
        .unwrap();
        let facts = TaskFacts::read(&f.task_file).unwrap();
        let refused = check_before_run_in(&legacy, &facts, &f.task_file).unwrap_err();
        assert_eq!(
            refused.code, "HUMAN_APPROVAL_REQUIRED",
            "{}",
            refused.message
        );

        let prepared = prepare_lock(&legacy, &f.request(TEST)).unwrap();
        record(&legacy, &person, prepared).unwrap();
        check_before_run_in(&legacy, &facts, &f.task_file).unwrap();
    }
}
