//! A run that starts from the loop's records (`molly-core run --loop <file>`).
//!
//! [`LoopGate::refusal`] asks the facilitator of `molly-loop` before anything else happens. The run
//! starts only when the next step is `fix`, the task stays inside the reviewed plan, and the tests
//! are still the ones the inventory locked. The run asks again once it has frozen its own copy, and
//! writes the records it works from in its journal ([`LoopGate::bind`]). A run id therefore never
//! answers for other records. [`LoopGate::report`] writes what the run did as an entry for the loop.

mod private_protocol;
mod refusal;
mod report;

use std::path::Path;

use molly_loop::command::{RunWithTexts, decision};
use molly_loop::handoff::read_document;
use molly_loop::step::Step;
use molly_loop::steps::{Fix, Inventory, Record, Statement};
use molly_verify::{git_bytes, has_to_run, matches_entry, sha256_hex};
use serde_json::{Value, json};

use crate::journal::Journal;
use crate::plan::Inputs;
use crate::workspace::Workspace;
use crate::{RunError, Task, io, load_task, view};

pub use private_protocol::PrivateProtocol;
pub use report::RESULT_FILE;

/// The exit code of a run that the loop did not let start.
pub const REFUSED_EXIT: u8 = 7;

/// The journal phase that names the records a run works from.
const BOUND: &str = "loop_bound";
const PRIVATE_BOUND: &str = "private_protocol_bound";

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PrivateGate {
    run_stage: usize,
    checkpoint: PrivateProtocol,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GateFile {
    run: molly_loop::run::Run,
    #[serde(default)]
    texts: molly_loop::facilitator::Texts,
    private_protocol: Option<PrivateGate>,
}

/// The loop's records, as the caller gave them for this run.
#[derive(Debug, Clone)]
pub struct LoopGate {
    input: RunWithTexts,
    sha256: String,
    private_protocol: Option<PrivateGate>,
}

impl LoopGate {
    /// Reads `{run, texts}`, the document that `molly-core loop next` reads.
    ///
    /// # Errors
    ///
    /// [`RunError::Io`] when the file cannot be read or is not such a document.
    pub fn read(path: &Path) -> Result<Self, RunError> {
        let bytes = std::fs::read(path).map_err(io("read the loop file"))?;
        let file: GateFile = read_document(&bytes).map_err(io("the loop file"))?;
        let input = RunWithTexts {
            run: file.run,
            texts: file.texts,
        };
        let sha256 = sha256_hex(&bytes);
        Ok(Self {
            input,
            sha256,
            private_protocol: file.private_protocol,
        })
    }

    /// Why this task may not start, as the document of exit [`REFUSED_EXIT`]. `None` lets it start.
    ///
    /// # Errors
    ///
    /// [`RunError::Task`] when the task file cannot be read.
    pub fn refusal(&self, task_file: &Path) -> Result<Option<Value>, RunError> {
        if let Some((code, needs_person, problems)) = refusal::of(self) {
            return Ok(Some(self.document(code, needs_person, &problems)));
        }
        let (task, bytes) = load_task(task_file)?;
        if let Err(RunError::Loop(document)) = self.private_writer_context(&task, &bytes) {
            return Ok(Some(*document));
        }
        let folder = task_file.parent().unwrap_or(Path::new("."));
        let repository = folder.join(&task.repo);
        let problems = self.outside(&task, |path| match &task.revision {
            Some(revision) => committed(&repository, revision, path),
            None => std::fs::read(repository.join(path)).ok(),
        });
        let refused = !problems.is_empty();
        Ok(refused.then(|| self.document("task_outside_loop", false, &problems)))
    }

    /// Refuses a run id that already worked from another task or other records.
    pub(crate) fn same_run(&self, entries: &[Value], inputs: &Inputs) -> Result<(), RunError> {
        if let Some(code) = self.private_refusal(&inputs.task, &inputs.task_file) {
            return Err(RunError::Loop(Box::new(self.private_document(code))));
        }
        let private = entries.iter().find(|entry| entry["phase"] == PRIVATE_BOUND);
        if let Some(bound) = private {
            if bound["sha256"].as_str() != self.private_digest().as_deref() {
                return Err(RunError::Loop(Box::new(
                    self.private_document("private_protocol_changed"),
                )));
            }
        } else if self.private_protocol.is_some() && view::started(entries).is_some() {
            return Err(RunError::Loop(Box::new(
                self.private_document("private_protocol_changed"),
            )));
        }
        let Some(started) = view::started(entries) else {
            return Ok(());
        };
        let bound = entries.iter().rfind(|entry| entry["phase"] == BOUND);
        let records = match bound {
            Some(bound) => {
                let same = |step| bound[format!("{step}_sha256")] == json!(self.digest(step));
                same(Step::Statement) && same(Step::Inventory)
            }
            // A run that is still open is bound once its copy holds the locked tests.
            None => view::conclusion(entries).is_none(),
        };
        if records && started["task_sha256"] == sha256_hex(&inputs.task_file).as_str() {
            return Ok(());
        }
        let problem = "this run id worked from another task, plan or test. Use a new --run-id";
        let problems = [problem.to_owned()];
        let document = self.document("other_run", false, &problems);
        Err(RunError::Loop(Box::new(document)))
    }

    /// Checks the frozen copy, and writes the records that this run works from in its journal.
    pub(crate) fn bind(
        &self,
        task: &Task,
        workspace: &Workspace,
        journal: &mut Journal,
    ) -> Result<(), RunError> {
        let frozen = |path: &str| committed(&workspace.trusted, &workspace.base, path);
        let problems = self.outside(task, frozen);
        if !problems.is_empty() {
            let document = self.document("other_run", false, &problems);
            return Err(RunError::Loop(Box::new(document)));
        }
        let mut entries = journal.entries().iter();
        if entries.any(|entry| entry["phase"] == BOUND) {
            return Ok(());
        }
        journal.append(json!({
            "phase": BOUND,
            "change": self.input.run.change().id(),
            "loop_sha256": self.sha256,
            "statement_sha256": self.digest(Step::Statement),
            "inventory_sha256": self.digest(Step::Inventory),
        }))?;
        Ok(())
    }

    /// Whether this loop selects a private checkpoint, which supersedes ordinary retrieval.
    #[must_use]
    pub fn has_private_protocol(&self) -> bool {
        self.private_protocol.is_some()
    }

    pub(crate) fn private_writer_context(
        &self,
        task: &Task,
        bytes: &[u8],
    ) -> Result<Option<crate::private_step3::WriterContext>, RunError> {
        let Some(gate) = &self.private_protocol else {
            return Ok(None);
        };
        let refuse = |code: &str| RunError::Loop(Box::new(self.private_document(code)));
        if let Some(code) = self.private_refusal(task, bytes) {
            return Err(refuse(code));
        }
        let base = task
            .revision
            .as_deref()
            .ok_or_else(|| refuse("private_protocol_requires_revision"))?;
        let output = gate
            .checkpoint
            .output(3, "grounded_context", bytes, base)
            .map_err(refuse)?;
        let context = crate::private_step3::WriterContext::from_verified_output(
            output, bytes, base, &task.id,
        )
        .map_err(|code| refuse(&code))?;
        let red = gate
            .checkpoint
            .output(4, "grounded_red", bytes, base)
            .map_err(refuse)?;
        let test_plan = gate
            .checkpoint
            .output(3, "failing_test_plan", bytes, base)
            .map_err(refuse)?;
        let context = context
            .with_grounded_red(red, output, test_plan, task)
            .map_err(refuse)?;
        let (path, sha256, command) = context
            .red_test()
            .ok_or_else(|| refuse("private_step4_red_invalid"))?;
        if self.inventory().is_none_or(|records| {
            !records.items.iter().any(|item| {
                !item.already_works
                    && item.test.path == path
                    && item.test.sha256 == sha256
                    && item.test.command == command
            })
        }) {
            return Err(refuse("private_step4_red_not_locked"));
        }
        Ok(Some(context))
    }

    fn private_refusal(&self, task: &Task, bytes: &[u8]) -> Option<&'static str> {
        let gate = self.private_protocol.as_ref()?;
        if gate.run_stage <= 3 {
            return Some("private_protocol_writer_before_evidence");
        }
        let Some(revision) = &task.revision else {
            return Some("private_protocol_requires_revision");
        };
        gate.checkpoint
            .require_next(gate.run_stage, bytes, revision)
            .err()
    }

    fn private_digest(&self) -> Option<String> {
        self.private_protocol.as_ref().map(|gate| {
            sha256_hex(format!("{}:{}", gate.run_stage, gate.checkpoint.digest()).as_bytes())
        })
    }

    fn private_document(&self, code: &str) -> Value {
        json!({ "error": "private_protocol_not_ready", "code": code, "needs_person": false })
    }

    // Bind before setup writes a started record or freezes work. A crash at any later
    // checkpoint must use the same private protocol to resume.
    pub(crate) fn bind_private_start(&self, journal: &mut Journal) -> Result<(), RunError> {
        if let Some(sha256) = self.private_digest() {
            if !journal
                .entries()
                .iter()
                .any(|entry| entry["phase"] == PRIVATE_BOUND)
            {
                journal.append(json!({"phase": PRIVATE_BOUND, "sha256": sha256}))?;
            }
        }
        Ok(())
    }

    pub(crate) fn require_bound_input(entries: &[Value]) -> Result<(), RunError> {
        if entries.iter().any(|entry| entry["phase"] == PRIVATE_BOUND) {
            return Err(RunError::Loop(Box::new(json!({
                "error": "private_protocol_not_ready", "code": "private_protocol_required_on_resume", "needs_person": false
            }))));
        }
        Ok(())
    }

    fn document(&self, code: &str, needs_person: bool, problems: &[String]) -> Value {
        let mut document = decision(&self.input.run, &self.input.texts);
        document["error"] = json!("loop_not_ready");
        document["code"] = json!(code);
        document["message"] = json!(format!("Molly did not start: {}", problems.join("; ")));
        document["needs_person"] = json!(needs_person);
        document["problems"] = json!(problems);
        document
    }

    fn digest(&self, step: Step) -> Option<String> {
        self.input.run.record(step).map(Record::sha256)
    }

    fn statement(&self) -> Option<&Statement> {
        match self.input.run.record(Step::Statement) {
            Some(Record::Statement(statement)) => Some(statement),
            _ => None,
        }
    }

    fn inventory(&self) -> Option<&Inventory> {
        match self.input.run.record(Step::Inventory) {
            Some(Record::Inventory(inventory)) => Some(inventory),
            _ => None,
        }
    }

    fn earlier_fix(&self) -> Option<&Fix> {
        match self.input.run.record(Step::Fix) {
            Some(Record::Fix(fix)) => Some(fix),
            _ => None,
        }
    }

    /// Where the task leaves the plan, or a test is not the locked one. `file` reads a file of
    /// the repository, or gives `None` when it is not there.
    fn outside(&self, task: &Task, file: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<String> {
        let (Some(statement), Some(inventory)) = (self.statement(), self.inventory()) else {
            return vec!["the loop has no plan with a locked test for each story".to_owned()];
        };
        let planned = |file: &&String| !statement.plan.files.contains(file);
        let files = task.authorized_files.iter().filter(planned);
        let mut problems: Vec<String> = files
            .map(|file| format!("the task may change {file}, which is not in the plan"))
            .collect();
        for item in &inventory.items {
            let path = &item.test.path;
            // Only a named test makes the verifier check that a test in that file ran. The test of
            // a story that already works has no failing baseline, so a person cannot lock it, and
            // the gate refuses a task that names a test without a lock. The run may not change it.
            let named = task.required_tests.as_deref();
            let ran = named.is_some() && has_to_run(&task.protected, named, path);
            if !ran && !item.already_works {
                problems.push(format!("required_tests of the task does not name {path}"));
            }
            let protects = |entry: &String| matches_entry(entry, path);
            if !ran && item.already_works && !task.protected.iter().any(protects) {
                problems.push(format!("protected of the task does not name {path}"));
            }
            let now = file(path).map(|bytes| sha256_hex(&bytes));
            if now.as_ref() != Some(&item.test.sha256) {
                let story = &item.story;
                problems.push(format!(
                    "{path} is not the test that the inventory locked for {story}"
                ));
            }
        }
        problems
    }
}

fn committed(repository: &Path, revision: &str, path: &str) -> Option<Vec<u8>> {
    git_bytes(repository, &["show", &format!("{revision}:{path}")]).ok()
}
