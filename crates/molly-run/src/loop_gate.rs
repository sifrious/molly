//! A run that starts from the loop's records (`molly-core run --loop <file>`).
//!
//! [`LoopGate::refusal`] asks the facilitator of `molly-loop` before anything else happens. The run
//! starts only when the next step is `fix`, the task stays inside the reviewed plan, and the tests
//! are still the ones the inventory locked. [`LoopGate::report`] writes what the run did as a
//! journal entry, so that the caller can add it and go on.

use std::path::{Path, PathBuf};

use molly_loop::actor::{Actor, ActorKind};
use molly_loop::change::Source;
use molly_loop::command::{RunWithTexts, decision};
use molly_loop::entry::{Entry, StopCause};
use molly_loop::facilitator::{Action, Reason, missing, next};
use molly_loop::gaps::Missing;
use molly_loop::repeat::Runs;
use molly_loop::step::Step;
use molly_loop::steps::{Delivery, Fix, FixedItem, Inventory, Record, Statement};
use molly_verify::{git_bytes, has_to_run, sha256_hex};
use serde_json::{Value, json};

use crate::{Options, RunError, Summary, Task, io, load_task};

/// The exit code of a run that the loop did not let start.
pub const REFUSED_EXIT: u8 = 7;

/// The file in the evidence folder that holds the entry for the loop.
pub const RESULT_FILE: &str = "loop-result.json";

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
        let RunWithTexts { run, texts } = &self.input;
        let next = next(run, texts);
        if !matches!(
            next,
            Action::Run {
                step: Step::Fix,
                ..
            }
        ) {
            let (code, needs_person, problems) = explain(&next);
            return Ok(Some(self.document(code, needs_person, &problems)));
        }
        let (task, _) = load_task(task_file)?;
        let problems = self.outside(&task, &repository(task_file, &task));
        let refused = !problems.is_empty();
        Ok(refused.then(|| self.document("task_outside_loop", false, &problems)))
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

    /// Where the task leaves the plan, or its tests are not the locked ones.
    fn outside(&self, task: &Task, repository: &Path) -> Vec<String> {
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
            if !has_to_run(&task.protected, task.required_tests.as_deref(), path) {
                problems.push(format!("the task does not protect and run {path}"));
            }
            let now = at_base(repository, task, path).map(|bytes| sha256_hex(&bytes));
            if now.as_ref() != Some(&item.test.sha256) {
                problems.push(format!(
                    "{path} is not the test that the inventory locked for {}",
                    item.story
                ));
            }
        }
        problems
    }

    /// Writes [`RESULT_FILE`] beside the evidence of a finished run: the entry for the loop, and
    /// what the loop does with it. A run that waits for consent has no result yet.
    ///
    /// # Errors
    ///
    /// [`RunError::Io`] when the evidence cannot be read or the file cannot be written.
    pub fn report(
        &self,
        options: &Options,
        summary: &Summary,
    ) -> Result<Option<PathBuf>, RunError> {
        if summary.verdict == "AWAITING_APPROVAL" {
            return Ok(None);
        }
        let entry = if summary.verdict == "PASS" {
            let record = Record::Fix(self.fix(options, summary)?);
            Entry::Handoff { record }
        } else {
            stopped(summary)
        };
        let RunWithTexts { run, texts } = &self.input;
        let mut after = run.clone();
        after.add(entry.clone()).map_err(io("the loop entry"))?;
        let mut document = decision(&after, texts);
        document["schema_version"] = json!("loop-result.v1");
        document["run_id"] = json!(summary.run_id);
        document["verdict"] = json!(summary.verdict);
        document["loop_sha256"] = json!(self.sha256);
        document["entry"] = json!(entry);
        document["missing"] = json!(missing(&after, texts, Step::Fix));
        let path = summary.evidence.join(RESULT_FILE);
        std::fs::write(&path, document.to_string()).map_err(io("write the loop result"))?;
        Ok(Some(path))
    }

    /// The fix as far as a verified run can tell it. The captures from after the change and the
    /// runs of the case that worked before are the caller's to add.
    fn fix(&self, options: &Options, summary: &Summary) -> Result<Fix, RunError> {
        let (_, task_bytes) = load_task(&options.task)?;
        let diff = std::fs::read_to_string(summary.evidence.join("candidate.diff"))
            .map_err(io("read the candidate"))?;
        let review = self.input.run.change().arrival().source == Source::Review;
        let added = |line: &&str| line.starts_with('+') && !line.starts_with("+++ ");
        let items = self.inventory().into_iter().flat_map(|i| &i.items);
        let passed_once = Runs {
            passed: 1,
            failed: 0,
        };
        let mut given = vec![format!("task {}", sha256_hex(&task_bytes))];
        for step in [Step::Statement, Step::Inventory] {
            let record = self.input.run.record(step);
            given.extend(record.map(|record| format!("{step} {}", record.sha256())));
        }
        Ok(Fix {
            delivery: Some(if review {
                Delivery::Proposal
            } else {
                Delivery::Branch
            }),
            files: changed_files(&diff),
            lines_added: u32::try_from(diff.lines().filter(added).count()).unwrap_or(u32::MAX),
            diff,
            author: Some(Actor {
                kind: ActorKind::Agent,
                name: "molly-core run".to_owned(),
            }),
            given,
            items: items
                .map(|item| FixedItem {
                    story: item.story.clone(),
                    test_sha256: item.test.sha256.clone(),
                    runs: passed_once,
                    after: Vec::new(),
                })
                .collect(),
            ..Fix::default()
        })
    }
}

/// The refusal code of an action, whether only a person can clear it, and what is open.
fn explain(next: &Action) -> (&'static str, bool, Vec<String>) {
    match next {
        Action::AskPerson {
            step,
            questions,
            missing,
        } => {
            let asked = questions.iter().map(|question| question.text.clone());
            let mut problems: Vec<String> = asked.collect();
            problems.extend(listed(*step, missing));
            ("needs_person", true, problems)
        }
        Action::Stopped { step, known, .. } => {
            let problem = format!("{step} stopped: {known}");
            ("step_stopped", true, vec![problem])
        }
        Action::Finished { .. } => {
            let problem = "the loop has finished".to_owned();
            ("loop_finished", false, vec![problem])
        }
        Action::Run { step, reason } => {
            let mut problems = vec![format!("{step} comes first")];
            if let Reason::Refused { missing, .. } = reason {
                problems = listed(*step, missing);
            }
            ("step_unfinished", false, problems)
        }
    }
}

fn listed(step: Step, missing: &[Missing]) -> Vec<String> {
    let line = |gap: &Missing| format!("{step}: {}: {}", gap.field, gap.why);
    missing.iter().map(line).collect()
}

/// A run without a PASS leaves the step without a record, and says how far it came.
fn stopped(summary: &Summary) -> Entry {
    let (cause, why) = match &summary.stop {
        Some(stop) => (StopCause::OutOfBudget, stop["detail"].clone()),
        None => (StopCause::NoProgress, blockers(&summary.evidence)),
    };
    let detail = why.as_str().unwrap_or_default();
    let known = format!(
        "{} after {} attempts. {detail}",
        summary.verdict, summary.attempts
    );
    Entry::Stopped {
        from: Step::Fix,
        cause,
        known: known.trim_end().to_owned(),
    }
}

/// The blockers of the verdict in one line, or null when there are none.
fn blockers(evidence: &Path) -> Value {
    let verdict = std::fs::read(evidence.join("verdict.json")).unwrap_or_default();
    let verdict: Value = serde_json::from_slice(&verdict).unwrap_or_default();
    let blockers = verdict["blockers"].as_array();
    let texts = blockers.into_iter().flatten().filter_map(Value::as_str);
    let texts: Vec<&str> = texts.collect();
    if texts.is_empty() {
        return Value::Null;
    }
    json!(texts.join("; "))
}

/// The files that a Git diff changes, from its `diff --git` headers.
fn changed_files(diff: &str) -> Vec<String> {
    let headers = diff
        .lines()
        .filter_map(|line| line.strip_prefix("diff --git a/"));
    let names = headers.filter_map(|names| names.split_once(" b/"));
    names.map(|(_, name)| name.trim().to_owned()).collect()
}

fn repository(task_file: &Path, task: &Task) -> PathBuf {
    let folder = task_file.parent().unwrap_or(Path::new("."));
    folder.join(&task.repo)
}

/// The bytes of a file as the run will freeze it, or `None` when it is not there.
fn at_base(repository: &Path, task: &Task, path: &str) -> Option<Vec<u8>> {
    match &task.revision {
        Some(revision) => git_bytes(repository, &["show", &format!("{revision}:{path}")]).ok(),
        None => std::fs::read(repository.join(path)).ok(),
    }
}
