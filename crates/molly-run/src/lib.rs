//! Molly's standalone Rust task loop, Milestone 1 (MME-9517).
//!
//! One structured task runs end to end with no PHP: the task and workflow are frozen,
//! the fixture is committed into a fresh repository (the base revision), a candidate
//! workspace is checked out, a bounded context pack is retrieved lexically, a local
//! Ollama model proposes the new contents of one authorized file, and the independent
//! verifier (`molly-core verify`, a separate process) decides. The loop never decides
//! PASS. Everything is written to an evidence bundle.
//!
//! Runs are durable (MME-9526): a run killed mid-way resumes. `journal.jsonl` is
//! the only record of a run. [`view`] and [`events`] work everything else out from
//! it, and [`legacy`] reads the run directories of earlier versions. The dashboard
//! (MME-9527), graph RAG beyond lexical search (MME-9525) and workflow
//! customization beyond this subset (MME-9524) are not here.

pub mod accounting;
pub mod bundle;
pub mod command;
pub mod durable;
pub mod entry;
pub mod events;
pub mod feedback;
pub mod journal;
pub mod legacy;
mod local_url;
mod model;
pub mod next;
mod pack;
pub mod plan;
mod prompt;
mod replay;
pub mod reply;
pub mod runid;
pub mod tracker;
pub mod view;
pub mod workflow;
mod workspace;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use command::Command as Step;
use durable::{Lease, LeaseError, Previous, now_ms};
use journal::{Journal, JournalWriteError};
use model::ollama;
use molly_redaction::{Redactor, WorkspaceEnv};
use molly_verify::{git, sha256_hex};
use prompt::{NO_CODE_BLOCK, prompt};
use replay::{replay, summary_from};
use serde::Deserialize;
use serde_json::{Value, json};

pub use model::{DEFAULT_REQUEST_TIMEOUT_S, check_local_model_url};
pub use pack::{PackItem, retrieve};
pub use prompt::extract_code;
pub use workflow::{Workflow, WorkflowError, load_workflow};
pub use workspace::materialize;

/// The structured task the supervisor hands Molly.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub description: String,
    /// The fixture repository, relative to the task file.
    pub repo: String,
    pub symbols: Vec<String>,
    pub acceptance: Vec<String>,
    pub authorized_files: Vec<String>,
    pub protected: Vec<String>,
    pub verification: Vec<Value>,
}

/// Where the run gets things it does not own.
#[derive(Debug, Clone)]
pub struct Options {
    pub task: PathBuf,
    pub workflow: PathBuf,
    pub evidence_root: PathBuf,
    /// The `molly-core` binary, run as `molly-core verify` in its own process.
    pub verifier: PathBuf,
    pub ollama_url: String,
    /// Where run state lives: `<state_root>/<run_id>/` (MME-9526).
    pub state_root: PathBuf,
    /// Resume or replay this run when its state exists; otherwise start it.
    pub run_id: Option<String>,
    pub lease_ttl_ms: u64,
    /// Post run progress to Linear from the journal. `None` (the default) posts nothing.
    pub tracker: Option<tracker::TrackerConfig>,
}

/// The outcome reported to the supervisor: compact, with a pointer to the evidence.
#[derive(Debug, Clone)]
pub struct Summary {
    pub run_id: String,
    pub verdict: String,
    pub evidence: PathBuf,
    pub attempts: usize,
    /// Patch attempts that did not end in PASS, including invalid model output.
    pub failed_attempts: usize,
    /// Every model request sent, whatever became of it.
    pub model_requests: usize,
    /// Tokens across every request, failed attempts included.
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub wall_ms: u64,
    /// The lease epoch that concluded the run: 1 unless it was recovered.
    pub epoch: u64,
    /// True when this run recovered from an earlier holder.
    pub resumed: bool,
    /// True when the run had already concluded and nothing was done.
    pub replayed: bool,
    pub state: PathBuf,
}

/// Errors that stop a run before the verifier can be asked.
#[derive(Debug)]
pub enum RunError {
    Task(String),
    Workflow(WorkflowError),
    Io(String),
    Lease(LeaseError),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Task(message) | RunError::Io(message) => formatter.write_str(message),
            RunError::Workflow(error) => write!(formatter, "{error}"),
            RunError::Lease(error) => write!(formatter, "{error}"),
        }
    }
}

fn io<E: std::fmt::Display>(context: &str) -> impl Fn(E) -> RunError + '_ {
    move |error| RunError::Io(format!("{context}: {error}"))
}

fn journal_err(error: JournalWriteError) -> RunError {
    match error {
        JournalWriteError::Lease(error) => RunError::Lease(error),
        JournalWriteError::Io(error) => RunError::Io(format!("journal: {error}")),
    }
}

/// Load and check a task file.
///
/// # Errors
///
/// Returns [`RunError::Task`] when the file is unreadable or not a valid task.
pub fn load_task(path: &Path) -> Result<(Task, Vec<u8>), RunError> {
    let bytes = std::fs::read(path)
        .map_err(|error| RunError::Task(format!("{}: {error}", path.display())))?;
    let task: Task = serde_json::from_slice(&bytes)
        .map_err(|error| RunError::Task(format!("{}: {error}", path.display())))?;

    if task.authorized_files.is_empty() || task.verification.is_empty() {
        return Err(RunError::Task(
            "A task needs authorized_files and at least one verification command.".to_owned(),
        ));
    }

    Ok((task, bytes))
}

/// Add `blocker` to a verdict's blockers, creating the list when it is missing.
fn add_blocker(verdict: &mut Value, blocker: &str) {
    match verdict["blockers"].as_array_mut() {
        Some(list) => list.push(json!(blocker)),
        None => verdict["blockers"] = json!([blocker]),
    }
}

/// Run a task end to end, durably. A run with an existing state directory resumes:
/// work that has a receipt is reused, an expired lease is reclaimed, and a run that
/// already concluded returns its result without doing anything.
///
/// # Errors
///
/// Returns [`RunError`] when the task, workflow or workspace cannot be set up, or
/// [`RunError::Lease`] when another live process holds the run or this process loses
/// its lease. Model and verification problems are not errors; they end in a verdict.
#[allow(clippy::too_many_lines)]
pub fn run(options: &Options) -> Result<Summary, RunError> {
    let started = Instant::now();
    // Resolve relative --state / --evidence against the caller's cwd before any
    // git command runs with a different cwd (the trusted worktree). Otherwise the
    // default `.molly/runs` is interpreted inside the trusted copy and writing
    // the candidate fails.
    let options = Options {
        state_root: absolute_from_cwd(&options.state_root, "state")?,
        evidence_root: absolute_from_cwd(&options.evidence_root, "evidence")?,
        ..options.clone()
    };
    let options = &options;
    check_local_model_url(&options.ollama_url)?;
    let (task, task_bytes) = load_task(&options.task)?;
    let workflow_bytes = std::fs::read(&options.workflow).map_err(io("read workflow"))?;
    let workflow = load_workflow(&workflow_bytes).map_err(RunError::Workflow)?;
    let implement = workflow.stage("agent.patch").cloned().ok_or_else(|| {
        RunError::Workflow(WorkflowError::Policy("no agent.patch stage".to_owned()))
    })?;
    let repair_attempts = workflow
        .stage("agent.repair")
        .and_then(|stage| stage.max_attempts)
        .unwrap_or(0);
    let model = implement.model.clone().unwrap_or_default();
    // The task file is untrusted input: its id never becomes a path as written. An
    // explicit --run-id names a run to start or resume; a derived id is always new.
    let resume_intended = options.run_id.is_some();
    let run_id = match &options.run_id {
        Some(id) => runid::valid(id)?,
        None => runid::derive(&task.id, &format!("{:?}", std::time::SystemTime::now()))?,
    };
    // Refuse before anything is made and before the first model request.
    runid::check_contained(&options.state_root, &run_id, resume_intended)?;
    let recorded = options.state_root.join(&run_id);
    let old = legacy::read(&recorded, &run_id).map_err(io("state"))?;
    let from_earlier_version = old.is_some();
    let entries = match old {
        Some(old) => old.entries,
        None => journal::read(&recorded, &run_id).map_err(io("journal"))?,
    };
    let resuming = !entries.is_empty();
    // Evidence may already exist only for a run that already has state to resume.
    runid::check_contained(&options.evidence_root, &run_id, resuming)?;
    let dir = runid::create_contained(&options.state_root, &run_id, resume_intended)?;
    if resume_intended && !from_earlier_version && !runid::is_a_run_directory(&dir) {
        return Err(RunError::Task(
            "That run directory exists but holds no run; refusing to use it.".to_owned(),
        ));
    }
    if let Some(conclusion) = view::conclusion(&entries) {
        return replay(options, &run_id, &dir, &entries, &conclusion);
    }
    if from_earlier_version {
        return Err(RunError::Task(format!(
            "{}: an earlier version of Molly started this run and it did not finish. It cannot be resumed; start a new run.",
            dir.display()
        )));
    }
    if let Some(started) = view::started(&entries) {
        if started["task_sha256"] != sha256_hex(&task_bytes).as_str()
            || started["workflow_sha256"] != sha256_hex(&workflow_bytes).as_str()
        {
            return Err(RunError::Task(
                "stale_attempt: the task or workflow changed since this run started".to_owned(),
            ));
        }
    }

    let (lease, previous) =
        Lease::acquire(&dir, &run_id, options.lease_ttl_ms).map_err(RunError::Lease)?;
    let epoch = lease.epoch;
    let mut journal = Journal::open(&dir, &run_id, &lease).map_err(journal_err)?;

    let mut entry = json!({
        "phase": "lease_acquired",
        "holder": durable::holder(),
        "ttl_ms": lease.ttl_ms,
    });
    if let Previous::Expired {
        holder,
        expired_at_ms,
        ..
    } = &previous
    {
        entry["phase"] = json!("lease_recovered");
        entry["previous_holder"] = json!(holder);
        entry["expired_at_ms"] = json!(expired_at_ms);
    }
    journal.append(entry).map_err(journal_err)?;

    if view::started(journal.entries()).is_none() {
        std::fs::write(dir.join("task.json"), &task_bytes).map_err(io("write"))?;
        std::fs::write(dir.join("workflow.yaml"), &workflow_bytes).map_err(io("write"))?;
        journal
            .append(json!({
                "phase": "started",
                "task_sha256": sha256_hex(&task_bytes),
                "workflow_sha256": sha256_hex(&workflow_bytes),
            }))
            .map_err(journal_err)?;
    }

    // The base revision is frozen once. A crash before it was recorded leaves a partial
    // repository under an older epoch's name, which is never reused.
    //
    // The journal names the revision, and the directory follows from the epoch that froze
    // it, so no absolute local path is written.
    let frozen = view::base(journal.entries())
        .map(|(base, relative)| (base.to_owned(), dir.join(relative)))
        .filter(|(_, trusted)| trusted.is_dir());
    let (base, trusted) = if let Some(frozen) = frozen {
        frozen
    } else {
        lease.check().map_err(RunError::Lease)?;
        let relative = view::trusted_dir(epoch);
        let trusted = dir.join(&relative);
        let fixture = options
            .task
            .parent()
            .unwrap_or(Path::new("."))
            .join(&task.repo);
        let base = materialize(&fixture, &trusted)?;
        journal
            .append(json!({"phase": "base_frozen", "base": base}))
            .map_err(journal_err)?;
        (base, trusted)
    };

    // Every epoch works in a fresh candidate worktree, so a crash mid-write cannot leak.
    let candidate = dir.join("work").join(format!("candidate-e{epoch}"));
    if !candidate.is_dir() {
        git(
            &trusted,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                &candidate.to_string_lossy(),
                &base,
            ],
        )
        .map_err(io("worktree"))?;
    }

    let (pack, dropped) = retrieve(&candidate, &task, workflow.retrieval.max_context_tokens);
    let pack_json: Vec<Value> = pack
        .iter()
        .map(|item| json!({"path": item.path, "reason": item.reason, "revision": base, "sha256": sha256_hex(item.content.as_bytes()), "bytes": item.content.len()}))
        .collect();
    let pack_document = json!({"strategy": "lexical", "items": pack_json, "dropped": dropped});

    let redactor = Redactor::new(&[], &WorkspaceEnv::Absent);
    let request_timeout_s = implement
        .request_timeout_s
        .unwrap_or(DEFAULT_REQUEST_TIMEOUT_S);
    let keep_alive = implement.keep_alive;
    // A resumed run whose first request already has a receipt does not need the model warm.
    let first_request = Step::ModelRequest {
        attempt: 1,
        stage: "implement".to_owned(),
        prompt_sha256: sha256_hex(prompt(&task, &pack, None).as_bytes()),
    };
    let mut warmup_failed = false;
    if implement.warmup == Some(true) && view::receipt(journal.entries(), &first_request).is_none()
    {
        let warmup_started = Instant::now();
        let result = ollama(
            &options.ollama_url,
            &model,
            "",
            request_timeout_s,
            keep_alive,
            true,
        );
        warmup_failed = result.is_err();
        let request_ms = elapsed_ms(warmup_started);
        let error_text: Option<String> = match &result {
            Err(error) => Some(redactor.text(error.as_bytes()).escape_ascii().to_string()),
            Ok(_) => None,
        };
        let mut entry = json!({
            "phase": "warmup",
            "request_ms": request_ms,
        });
        if let Some(text) = error_text {
            entry["error"] = json!(text);
        }
        journal.append(entry).map_err(journal_err)?;
    }
    let mut requests: Vec<Value> = Vec::new();
    let mut verdict = json!({"outcome": "NOT_RUN", "blockers": ["no_attempt"]});
    if warmup_failed {
        // The model did not answer an empty request: the first attempt would fail the same way.
        verdict =
            json!({"outcome": "NOT_RUN", "blockers": ["local_model_unavailable", "warmup_failed"]});
    }
    let mut failure: Option<String> = None;
    let max_implement = implement.max_attempts.unwrap_or(1);
    let total_attempts = max_implement + repair_attempts;
    let mut attempts = 0;
    let mut last_diff = String::new();
    let mut last_prompt_sha: Option<String> = None;

    while !warmup_failed && attempts < total_attempts {
        attempts += 1;
        let stage = if failure.is_some() {
            "repair"
        } else {
            "implement"
        };
        let text = prompt(&task, &pack, failure.as_deref());
        let prompt_sha = sha256_hex(text.as_bytes());
        // Deterministic decoding answers an unchanged prompt the same way: stop instead.
        if stage == "repair" && feedback::no_progress(last_prompt_sha.as_deref(), &prompt_sha) {
            attempts -= 1;
            add_blocker(&mut verdict, "repair_no_progress");
            break;
        }
        last_prompt_sha = Some(prompt_sha.clone());
        let command = Step::ModelRequest {
            attempt: attempts,
            stage: stage.to_owned(),
            prompt_sha256: prompt_sha.clone(),
        };

        // Settle lost requests: a crashed holder sent them but never got a receipt,
        // so each is counted once and then the request is sent again.
        for lost in view::lost_epochs(journal.entries(), &command, epoch) {
            lease.check().map_err(RunError::Lease)?;
            journal
                .append(entry::interrupted(&command, lost))
                .map_err(journal_err)?;
        }
        for mut record in view::lost_requests(journal.entries(), attempts) {
            record["model"] = json!(model);
            requests.push(record);
        }

        let receipt = match view::receipt(journal.entries(), &command) {
            Some(receipt) => receipt,
            None => {
                lease.check().map_err(RunError::Lease)?;
                journal
                    .append(entry::intent(&command))
                    .map_err(journal_err)?;
                if let Some(config) = &options.tracker {
                    tracker::post(config, &run_id, &mut journal, &lease).map_err(journal_err)?;
                }
                let request_started = Instant::now();
                let mut reply = json!({});
                match ollama(
                    &options.ollama_url,
                    &model,
                    &text,
                    request_timeout_s,
                    keep_alive,
                    false,
                ) {
                    Ok(answer) => {
                        reply["response"] = answer["response"].clone();
                        reply["prompt_tokens"] = answer["prompt_eval_count"].clone();
                        reply["completion_tokens"] = answer["eval_count"].clone();
                        reply["total_duration_ns"] = answer["total_duration"].clone();
                    }
                    Err(error) => {
                        reply["error"] =
                            json!(redactor.text(error.as_bytes()).escape_ascii().to_string());
                    }
                }
                reply["request_ms"] = json!(elapsed_ms(request_started));
                // Fence: a holder that lost its lease must not record a receipt.
                lease.check().map_err(RunError::Lease)?;
                journal
                    .append(entry::result(&command, &reply))
                    .map_err(journal_err)?;
                reply
            }
        };

        let mut record = json!({"attempt": attempts, "stage": stage, "model": model, "prompt_sha256": prompt_sha, "prompt_tokens": receipt["prompt_tokens"], "completion_tokens": receipt["completion_tokens"], "total_duration_ns": receipt["total_duration_ns"], "request_ms": receipt["request_ms"]});

        if let Some(error) = receipt["error"].as_str() {
            record["outcome"] = json!("model_unavailable");
            record["error"] = json!(error);
            record["verdict"] = json!("NOT_RUN");
            requests.push(record);
            verdict = json!({"outcome": "NOT_RUN", "blockers": ["local_model_unavailable"]});
            break;
        }

        let body = receipt["response"].as_str().unwrap_or_default();
        record["response_sha256"] = json!(sha256_hex(body.as_bytes()));
        let Some(code) = extract_code(body) else {
            record["outcome"] = json!("invalid_output");
            record["verdict"] = json!("NOT_RUN");
            requests.push(record);
            failure = Some(NO_CODE_BLOCK.to_owned());
            continue;
        };

        record["outcome"] = json!("patch_proposed");
        std::fs::write(candidate.join(&task.authorized_files[0]), code)
            .map_err(io("write candidate"))?;
        let diff = git(&candidate, &["diff", &base]).map_err(io("git diff"))?;
        let diff_sha = sha256_hex(diff.as_bytes());
        // A repair that returns the candidate that just failed is not re-verified.
        let last_sha = sha256_hex(last_diff.as_bytes());
        if stage == "repair"
            && !last_diff.is_empty()
            && feedback::no_progress(Some(&last_sha), &diff_sha)
        {
            record["outcome"] = json!("no_progress");
            record["verdict"] = json!("FAIL");
            requests.push(record);
            add_blocker(&mut verdict, "repair_no_progress");
            break;
        }

        let verify_command = Step::Verify {
            attempt: attempts,
            diff_sha256: diff_sha.clone(),
        };
        verdict = match view::receipt(journal.entries(), &verify_command) {
            Some(receipt) => receipt["verdict"].clone(),
            None => {
                lease.check().map_err(RunError::Lease)?;
                journal
                    .append(entry::intent(&verify_command))
                    .map_err(journal_err)?;
                // Each epoch's verifier writes its own directory, so a verifier orphaned
                // by a killed holder cannot overwrite the live one's output.
                let out = dir
                    .join("work")
                    .join(format!("verify-{attempts:03}-e{epoch}"));
                std::fs::create_dir_all(&out).map_err(io("mkdir"))?;
                std::fs::write(out.join("candidate.diff"), &diff).map_err(io("write"))?;
                let outcome = call_verifier(options, &trusted, &base, &dir.join("task.json"), &out);
                let reply = json!({"diff": diff, "verdict": outcome});
                lease.check().map_err(RunError::Lease)?;
                journal
                    .append(entry::result(&verify_command, &reply))
                    .map_err(journal_err)?;
                if let Some(config) = &options.tracker {
                    tracker::post(config, &run_id, &mut journal, &lease).map_err(journal_err)?;
                }
                outcome
            }
        };
        last_diff = diff;
        record["verdict"] = verdict["outcome"].clone();
        requests.push(record);

        // Only a FAIL is worth a repair. PASS is done; NOT_RUN and REVIEW_REQUIRED go to the supervisor.
        if verdict["outcome"] != "FAIL" {
            break;
        }

        failure = Some(feedback::repair_feedback(&verdict, &last_diff));

        if attempts >= max_implement && repair_attempts == 0 {
            break;
        }
    }

    // Every attempt produced invalid output: nothing was ever verified.
    if !requests.is_empty()
        && requests.iter().all(|record| {
            matches!(
                record["outcome"].as_str(),
                Some("invalid_output" | "interrupted")
            )
        })
    {
        verdict = json!({"outcome": "NOT_RUN", "blockers": ["no_valid_patch"]});
    }

    // Finalize: the bundle is rebuilt from receipts, so redoing it after a crash writes
    // the same files.
    lease.check().map_err(RunError::Lease)?;
    journal
        .append(entry::intent(&Step::Conclude))
        .map_err(journal_err)?;
    let outcome = verdict["outcome"].as_str().unwrap_or("NOT_RUN").to_owned();
    let prompt_tokens: u64 = requests
        .iter()
        .filter_map(|record| record["prompt_tokens"].as_u64())
        .sum();
    let completion_tokens: u64 = requests
        .iter()
        .filter_map(|record| record["completion_tokens"].as_u64())
        .sum();
    let failed_attempts = requests
        .iter()
        .filter(|record| record["verdict"] != "PASS")
        .count();
    let wall_ms = elapsed_ms(started);
    let evidence = runid::create_contained(&options.evidence_root, &run_id, resuming)?;
    let summary = json!({
        "verdict": outcome,
        "attempts": attempts,
        "failed_attempts": failed_attempts,
        "model_requests": requests.len(),
        "prompt_tokens": prompt_tokens,
        "completion_tokens": completion_tokens,
        "wall_ms": wall_ms,
    });

    std::fs::write(evidence.join("task.json"), &task_bytes).map_err(io("write"))?;
    std::fs::write(evidence.join("workflow.yaml"), &workflow_bytes).map_err(io("write"))?;
    std::fs::write(
        evidence.join("pack.json"),
        serde_json::to_vec_pretty(&pack_document).unwrap_or_default(),
    )
    .map_err(io("write"))?;
    let mut lines = String::new();
    for record in &requests {
        let _ = writeln!(lines, "{record}");
    }
    std::fs::write(evidence.join("model-requests.jsonl"), lines).map_err(io("write"))?;
    if !last_diff.is_empty() {
        std::fs::write(evidence.join("candidate.diff"), &last_diff).map_err(io("write"))?;
    }
    for (name, receipt) in view::receipts(journal.entries()) {
        if !name.starts_with("verify-") {
            continue;
        }
        let dir = evidence
            .join("verify")
            .join(format!("attempt-{}", receipt["attempt"]));
        std::fs::create_dir_all(&dir).map_err(io("mkdir"))?;
        std::fs::write(
            dir.join("candidate.diff"),
            receipt["diff"].as_str().unwrap_or_default(),
        )
        .map_err(io("write"))?;
        std::fs::write(
            dir.join("verdict.json"),
            serde_json::to_vec_pretty(&receipt["verdict"]).unwrap_or_default(),
        )
        .map_err(io("write"))?;
    }
    std::fs::write(
        evidence.join("verdict.json"),
        serde_json::to_vec_pretty(&verdict).unwrap_or_default(),
    )
    .map_err(io("write"))?;
    let accounting = json!({
        "outcome": outcome,
        "attempts": requests,
        "totals": {
            "model_requests": requests.len(),
            "failed_attempts": failed_attempts,
            "invalid_outputs": requests.iter().filter(|record| record["outcome"] == "invalid_output").count(),
            "interrupted_requests": requests.iter().filter(|record| record["outcome"] == "interrupted").count(),
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "model_ns": requests.iter().filter_map(|record| record["total_duration_ns"].as_u64()).sum::<u64>(),
            "wall_ms_this_epoch": wall_ms,
            "epochs": epoch,
        },
        "note": "Totals include every request sent, whether it passed, failed verification, returned invalid output, could not reach the model, or was interrupted by a crash (tokens for an interrupted request are unknown). A receipt reused after a restart is counted once.",
    });
    std::fs::write(
        evidence.join("accounting.json"),
        serde_json::to_vec_pretty(&accounting).unwrap_or_default(),
    )
    .map_err(io("write"))?;
    // The bundle has to be complete before the journal says that the run is concluded,
    // so the conclusion entry is added to a copy of the entries only for the timeline.
    let mut timeline_entries = journal.entries().to_vec();
    timeline_entries.push(entry::seal(
        entry::result(&Step::Conclude, &summary),
        timeline_entries.len(),
        epoch,
        now_ms(),
        "",
    ));
    let mut events = String::new();
    for line in events::timeline(
        &run_id,
        &timeline_entries,
        Some(&workflow),
        Some(&pack_document),
    ) {
        let _ = writeln!(events, "{line}");
    }
    std::fs::write(evidence.join("events.jsonl"), events).map_err(io("write"))?;
    std::fs::write(
        evidence.join("run-state.json"),
        serde_json::to_vec_pretty(&view::run_state(&run_id, journal.entries())).unwrap_or_default(),
    )
    .map_err(io("write"))?;
    write_manifest(&evidence)?;

    lease.check().map_err(RunError::Lease)?;
    journal
        .append(entry::result(&Step::Conclude, &summary))
        .map_err(journal_err)?;
    if let Some(config) = &options.tracker {
        tracker::post(config, &run_id, &mut journal, &lease).map_err(journal_err)?;
    }
    lease.release().map_err(RunError::Lease)?;

    let _ = git(
        &trusted,
        &[
            "worktree",
            "remove",
            "--force",
            &candidate.to_string_lossy(),
        ],
    );

    let conclusion = view::conclusion(journal.entries()).unwrap_or_default();
    Ok(summary_from(
        &run_id,
        &dir,
        &conclusion,
        &options.evidence_root,
        false,
    ))
}

/// An absolute path for a root, resolved against the process's current directory.
///
/// [`std::path::absolute`] is used rather than `canonicalize`, because the directory
/// may not exist yet (the default `--state` is `.molly/runs`).
fn absolute_from_cwd(path: &Path, what: &str) -> Result<PathBuf, RunError> {
    std::path::absolute(path).map_err(|error| RunError::Io(format!("{what}: {error}")))
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn call_verifier(
    options: &Options,
    repo: &Path,
    base: &str,
    task: &Path,
    attempt_dir: &Path,
) -> Value {
    let output = Command::new(&options.verifier)
        .arg("verify")
        .arg("--repo")
        .arg(repo)
        .arg("--base")
        .arg(base)
        .arg("--candidate-base")
        .arg(base)
        .arg("--task")
        .arg(task)
        .arg("--diff")
        .arg(attempt_dir.join("candidate.diff"))
        .arg("--out")
        .arg(attempt_dir)
        .output();

    match output {
        Ok(output) => serde_json::from_slice(&output.stdout).unwrap_or_else(
            |_| json!({"outcome": "NOT_RUN", "blockers": ["verifier_output_unreadable"]}),
        ),
        Err(error) => {
            json!({"outcome": "NOT_RUN", "blockers": [format!("verifier_unavailable: {error}")]})
        }
    }
}

/// Write `bundle.sha256`: one line per evidence file, sorted, in `sha256sum` format.
fn write_manifest(evidence: &Path) -> Result<(), RunError> {
    let mut files = Vec::new();
    collect(evidence, evidence, &mut files)?;
    files.sort();
    let mut text = String::new();

    for relative in files {
        let bytes = std::fs::read(evidence.join(&relative)).map_err(io("read evidence"))?;
        let _ = writeln!(text, "{}  {relative}", sha256_hex(&bytes));
    }

    std::fs::write(evidence.join("bundle.sha256"), text).map_err(io("write"))
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<String>) -> Result<(), RunError> {
    for entry in std::fs::read_dir(dir).map_err(io("read evidence"))? {
        let path = entry.map_err(io("read evidence"))?.path();

        if path.is_dir() {
            collect(root, &path, files)?;
        } else if path.file_name().is_some_and(|name| name != "bundle.sha256") {
            files.push(
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }

    Ok(())
}
