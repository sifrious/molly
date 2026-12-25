//! A run that starts from the loop's records (`molly-core run --loop <file>`).
//!
//! [`LoopGate::refusal`] asks the facilitator of `molly-loop` before anything else happens. The run
//! starts only when the next step is `fix`, the task stays inside the reviewed plan, and the tests
//! are still the ones the inventory locked. The run asks again once it has frozen its own copy, and
//! writes the records it works from in its journal ([`LoopGate::bind`]). A run id therefore never
//! answers for other records. [`LoopGate::report`] writes what the run did as an entry for the loop.

mod refusal;
mod report;

use std::path::Path;

use molly_loop::command::{RunWithTexts, decision};
use molly_loop::step::Step;
use molly_loop::steps::{Fix, Inventory, Record, Statement};
use molly_verify::{git_bytes, has_to_run, matches_entry, sha256_hex};
use serde_json::{Value, json};

use crate::journal::Journal;
use crate::plan::Inputs;
use crate::workspace::Workspace;
use crate::{RunError, Task, io, load_task, view};

pub use report::RESULT_FILE;

/// The exit code of a run that the loop did not let start.
pub const REFUSED_EXIT: u8 = 7;

/// The journal phase that names the records a run works from.
const BOUND: &str = "loop_bound";

/// The loop's records, as the caller gave them for this run.
#[derive(Debug, Clone)]
pub struct LoopGate {
    input: RunWithTexts,
    sha256: String,
}

impl LoopGate {
    /// Reads `{run, texts}`, the document that `molly-core loop next` reads.
    ///
    /// # Errors
    ///
    /// [`RunError::Io`] when the file cannot be read or is not such a document.
    pub fn read(path: &Path) -> Result<Self, RunError> {
        let bytes = std::fs::read(path).map_err(io("read the loop file"))?;
        let input = serde_json::from_slice(&bytes).map_err(io("the loop file"))?;
        let sha256 = sha256_hex(&bytes);
        Ok(Self { input, sha256 })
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
        let (task, _) = load_task(task_file)?;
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
