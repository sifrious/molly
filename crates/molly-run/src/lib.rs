//! Molly's standalone Rust task loop (MME-9517).
//!
//! One structured task runs end to end with no PHP: the task and workflow are frozen,
//! the fixture is committed into a fresh repository (the base revision), a candidate
//! workspace is checked out, a bounded context pack is retrieved from the files or from every
//! knowledge graph of the workspace ([`knowledge`]), a model proposes new contents for the authorized
//! files, and the independent verifier (`molly-core verify`, a separate process) decides. The
//! loop never decides PASS. Everything is written to an evidence bundle.
//!
//! Runs are durable (MME-9526): a run killed mid-way resumes. `journal.jsonl` is
//! the only record of a run. [`next`] decides from it what a run does now, and
//! [`view`], [`events`], [`accounting`] and [`bundle`] work everything else out.
//! [`legacy`] reads the run directories of earlier versions.
//!
//! A workflow with a `verification.red` stage runs one atomic task (MME-9517): the same run id
//! carries the task from intake through a meaningful RED on the unpatched base, an approved and
//! locked test contract, a durable apply, the independent GREEN verdict and the final receipt.
//! [`atomic`] decides those steps from the journal; [`standalone_suite`] runs the standalone
//! fixtures twice each and compares the runs.
//!
//! A task with a `workflow` section is one single dispatch of Burdgen's `molly.atomic-workflow.v1`
//! (MME-9861, [`dispatch`]): the same run proves RED on the original source, freezes the contract,
//! waits at a human boundary until `--consent` approves exactly that contract, implements, has
//! GREEN verified independently and writes a receipt that binds every stage record.
//!
//! An ordinary `molly-core run` goes through [`run_resolved`] with the knowledge store that
//! [`resolve_store`] found (MME-9525, MME-9524). With a store, the run freezes the evidence pack of
//! every graph of the workspace, and the prompt names the reusable structures those graphs hold
//! ([`knowledge`]). The dashboard (MME-9527) and workflow customization beyond this subset are not
//! here.
//!
//! [`custom_steps`] adds the person's own instructions to a prompt. [`flow`] holds the engine for
//! declarative workflows (MME-9524), which no command runs yet. The dashboard (MME-9527) is in
//! `molly-core`.

pub mod accounting;
pub mod atomic;
mod bounded_edit;
pub mod budget;
pub mod bundle;
pub mod command;
pub mod custom_steps;
pub mod private_step3;
pub use bounded_edit::{Bounds as BoundedEdit, EditMode, REPLY_FORMAT};
pub mod dispatch;
pub mod durable;
pub mod entry;
pub mod events;
pub mod feedback;
pub mod flow;
mod found;
pub mod journal;
pub mod knowledge;
pub mod legacy;
mod local_url;
pub mod loop_gate;
pub mod model;
pub mod next;
pub mod pack;
mod packages;
pub mod plan;
pub mod preflight;
mod prompt;
pub mod reference;
mod replay;
pub mod reply;
pub mod result;
mod revision;
mod run;
pub mod runid;
mod setup;
pub mod standalone_suite;
pub mod steps;
#[cfg(test)]
mod testing;
pub mod tracker;
pub mod view;
pub mod visual;
pub mod wiring;
pub mod workflow;
mod workspace;

use std::path::{Path, PathBuf};

use durable::LeaseError;
use journal::JournalWriteError;
use molly_verify::{
    VerificationCommand, escapes, is_build_control, uncovered, verification_problems,
};
use reference::Reference;
use serde::Deserialize;

pub use flow::project::{RunWorkflow, load_run_workflow};
pub use knowledge::{
    FrozenEvidencePack, StoreOrigin, StoreResolution, ThreeGraphConfig, resolve_store,
};
pub use model::{DEFAULT_REQUEST_TIMEOUT_S, check_local_model_url};
pub use pack::{PackItem, retrieve};
pub use prompt::{data_tag, extract_code};
pub use run::{run, run_private_writer, run_resolved, run_wired, run_with_knowledge};
pub use wiring::Wiring;
pub use workflow::{Workflow, WorkflowError, load_workflow};
pub use workspace::materialize;

/// The structured task the supervisor hands Molly.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub description: String,
    /// The repository, relative to the task file: a directory without a `.git` entry, or with a
    /// `revision` the Git repository that has this commit.
    pub repo: String,
    /// The full id of the commit to work on. `None` stands for the files in the directory.
    #[serde(default)]
    pub revision: Option<String>,
    pub symbols: Vec<String>,
    pub acceptance: Vec<String>,
    pub authorized_files: Vec<String>,
    /// The files that stay as they are: paths, and `dir/**` for everything below a directory.
    pub protected: Vec<String>,
    /// The protected files whose tests have to run. `None` stands for all of them.
    #[serde(default)]
    pub required_tests: Option<Vec<String>>,
    /// What the model has to look at besides the files that it gets anyway.
    #[serde(default)]
    pub references: Vec<Reference>,
    /// How the model replies. Left out or `true`: exact find/replace edits. `false`: whole
    /// files. An object: the single-file, revision-pinned, literal edit response.
    #[serde(default)]
    pub bounded_edit: EditMode,
    pub verification: Vec<VerificationCommand>,
    /// The protected files that somebody approved, by their SHA-256. A workflow with a
    /// `verification.red` stage locks them at RED and refuses a run without it (MME-9517).
    #[serde(default)]
    pub test_contract: Option<TestContract>,
    /// One single dispatch of `molly.atomic-workflow.v1` (MME-9861). A task with it runs as an
    /// atomic task, and its contract is approved at the approve stage instead of `test_contract`.
    #[serde(default)]
    pub workflow: Option<dispatch::Dispatch>,
}

/// An explicit approval of the protected files of a task, as they have to be at the base.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestContract {
    /// Who approved the contract, as the evidence shows it.
    pub approved_by: String,
    /// Every protected file at the base, by its path, with the SHA-256 of its bytes as hex.
    pub protected_sha256: std::collections::BTreeMap<String, String>,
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
    /// The consent file that approves the frozen contract of a workflow at a human boundary.
    pub consent: Option<PathBuf>,
}

/// The outcome reported to the supervisor: compact, with a pointer to the evidence.
#[derive(Debug, Clone)]
pub struct Summary {
    pub run_id: String,
    pub verdict: String,
    pub evidence: PathBuf,
    /// How many patches and repairs were asked for.
    pub attempts: usize,
    /// Patch attempts that did not end in PASS, including invalid model output.
    pub failed_attempts: usize,
    /// Every model request sent, whatever became of it.
    pub model_requests: usize,
    /// The prompt tokens that the model evaluated, across every request, failed attempts
    /// included. `None` when no request reported them.
    pub prompt_tokens: Option<u64>,
    /// The completion tokens across every request, `None` when no request reported them.
    pub completion_tokens: Option<u64>,
    /// The conclusion's `accounting` (MME-9587): whether `prompt_tokens` and
    /// `completion_tokens` count every request, how many requests were interrupted or reported
    /// no tokens, the logical input tokens and the billed cost. `Value::Null` for a run
    /// concluded before accounting schema 2.
    pub accounting: serde_json::Value,
    pub wall_ms: u64,
    /// The lease epoch that concluded the run: 1 unless it was recovered.
    pub epoch: u64,
    /// True when this run recovered from an earlier holder.
    pub resumed: bool,
    /// True when the run had already concluded and nothing was done.
    pub replayed: bool,
    pub state: PathBuf,
    /// The canonical workflow id of a single dispatch, `None` for other tasks.
    pub workflow_id: Option<String>,
    /// The codes of the checks that failed before the model was asked, such as
    /// `vendor_unavailable`. Empty when the preflight passed.
    pub preflight: Vec<String>,
    /// Why the run stopped on a budget (exit code 5), as `run-result.v1` `stop`.
    pub stop: Option<serde_json::Value>,
    /// What the run noticed and did not stop for, as `run-result.v1` `warnings`.
    pub warnings: Vec<serde_json::Value>,
}

/// Errors that stop a run before the verifier can be asked.
#[derive(Debug)]
pub enum RunError {
    Task(String),
    Workflow(WorkflowError),
    Io(String),
    Lease(LeaseError),
    /// The consent file was refused before anything started: `consent_invalid` or
    /// `consent_mismatch`.
    Consent {
        code: &'static str,
        message: String,
    },
    /// The loop's records do not fit this run. The document is the one of
    /// [`loop_gate::REFUSED_EXIT`].
    Loop(Box<serde_json::Value>),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Task(message) | RunError::Io(message) => formatter.write_str(message),
            RunError::Consent { code, message } => write!(formatter, "{code}: {message}"),
            RunError::Loop(document) => {
                formatter.write_str(document["message"].as_str().unwrap_or_default())
            }
            RunError::Workflow(error) => write!(formatter, "{error}"),
            RunError::Lease(error) => write!(formatter, "{error}"),
        }
    }
}

impl From<LeaseError> for RunError {
    fn from(error: LeaseError) -> Self {
        RunError::Lease(error)
    }
}

impl From<JournalWriteError> for RunError {
    fn from(error: JournalWriteError) -> Self {
        match error {
            JournalWriteError::Lease(error) => RunError::Lease(error),
            JournalWriteError::Io(error) => RunError::Io(format!("journal: {error}")),
        }
    }
}

fn io<E: std::fmt::Display>(context: &str) -> impl Fn(E) -> RunError + '_ {
    move |error| RunError::Io(format!("{context}: {error}"))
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

    let problems = verification_problems(&task.verification);
    if !problems.is_empty() {
        return Err(RunError::Task(format!(
            "{}: {}",
            path.display(),
            problems.join("; ")
        )));
    }

    let problem = path_problem(&task)
        .or_else(|| reference_problem(&task))
        .or_else(|| contract_problem(&task))
        .or_else(|| revision::problem(&task))
        .or_else(|| dispatch::problem(&task));
    if let Some(problem) = problem {
        return Err(RunError::Task(problem));
    }

    Ok((task, bytes))
}

/// Why a run cannot work with a path of this task, if there is such a path. The verifier asks the
/// same about a patch, but a run reads and writes the authorized file before that.
fn path_problem(task: &Task) -> Option<String> {
    for path in task
        .authorized_files
        .iter()
        .chain(task.protected.iter())
        .chain(task.required_tests.iter().flatten())
        .chain(task.references.iter().map(|reference| &reference.path))
    {
        if let Some(message) = wrong_path(path) {
            return Some(message);
        }
    }
    let required_tests = task.required_tests.as_deref().unwrap_or_default();
    if let Some(entry) = uncovered(&task.protected, required_tests)
        .into_iter()
        .next()
    {
        return Some(format!(
            "required_tests names {entry}, and no entry of protected covers it. A test that has to run must be protected, so that no patch can change it."
        ));
    }
    for file in &task.authorized_files {
        if is_build_control(file) {
            return Some(format!(
                "authorized_files names {file}. It decides how the code is built or checked out, so the verifier refuses every patch for it."
            ));
        }
    }
    if let Some(file) = task.authorized_files.iter().find(|file| is_left_out(file)) {
        return Some(format!(
            "authorized_files names {file}. A run works without the .env files and the target directories of its repository, so it cannot change this one."
        ));
    }
    None
}

/// What is wrong with one path of a task, if something is: it is empty, it is not inside the
/// repository, or it names a .git directory, in which the frozen base never has a file.
fn wrong_path(path: &str) -> Option<String> {
    if path.is_empty() {
        return Some(
            "A path in authorized_files, protected, required_tests or references is empty. It names a file of the repository from its top, like src/lib.rs."
                .to_owned(),
        );
    }
    if escapes(path) {
        return Some(format!(
            "{path} is not inside the repository. A path in authorized_files, protected, required_tests or references starts at the top of the repository, like src/lib.rs, without ./ or ../ in it."
        ));
    }
    if Path::new(path).iter().any(workspace::is_repository) {
        return Some(format!(
            "{path} names a .git directory, and the frozen base of a run has no file in one. A path in authorized_files, protected, required_tests or references names a file of the repository, like src/lib.rs."
        ));
    }
    None
}

/// Why a reference of this task is useless, if one is: the run does not have the file, or the model sees these lines anyway.
fn reference_problem(task: &Task) -> Option<String> {
    for (index, reference) in task.references.iter().enumerate() {
        if is_left_out(&reference.path) {
            return Some(format!(
                "references names {}. A run works without the .env files and the target directories of its repository, so the model cannot see this one.",
                reference.path
            ));
        }
        if task
            .authorized_files
            .iter()
            .any(|authorized| authorized == &reference.path)
        {
            return Some(format!(
                "references names {reference}, but the model gets {} whole, because authorized_files names it. Take this entry out.",
                reference.path
            ));
        }
        for (other_index, other) in task.references.iter().enumerate() {
            if other_index == index {
                continue;
            }
            if other.path == reference.path
                && (other.lines.is_none() || reference.lines == other.lines)
            {
                return Some(format!(
                    "references names {reference}, but another entry of references shows these lines already. Take this entry out."
                ));
            }
        }
    }
    None
}

/// Why the test contract of this task cannot be approved, if it cannot: nobody is named, a file
/// is not protected or not a path of the repository, or a digest is no SHA-256.
fn contract_problem(task: &Task) -> Option<String> {
    let contract = task.test_contract.as_ref()?;
    if contract.approved_by.trim().is_empty() {
        return Some(
            "test_contract.approved_by is empty. Name who approved the protected files.".to_owned(),
        );
    }
    if contract.protected_sha256.is_empty() {
        return Some(
            "test_contract.protected_sha256 is empty. List every protected file with its SHA-256."
                .to_owned(),
        );
    }
    for (path, digest) in &contract.protected_sha256 {
        if let Some(message) = wrong_path(path) {
            return Some(message);
        }
        if !task
            .protected
            .iter()
            .any(|entry| molly_verify::matches_entry(entry, path))
        {
            return Some(format!(
                "test_contract.protected_sha256 names {path}, and no entry of protected covers it. Only protected files can be approved."
            ));
        }
        let is_sha256 = digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if !is_sha256 {
            return Some(format!(
                "test_contract.protected_sha256 gives {path} the digest {digest:?}. A digest is 64 lowercase hex characters."
            ));
        }
    }
    None
}

/// Whether the copy of the repository leaves out this file, or a directory that it is in.
pub(crate) fn is_left_out(file: &str) -> bool {
    let parts: Vec<_> = Path::new(file).iter().collect();
    match parts.split_last() {
        Some((name, directories)) => {
            directories
                .iter()
                .any(|directory| workspace::left_out(directory, true))
                || workspace::left_out(name, false)
        }
        None => false,
    }
}
