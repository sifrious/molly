//! What a finished run hands back to the loop.

use std::path::Path;

use molly_loop::actor::{Actor, ActorKind};
use molly_loop::change::Source;
use molly_loop::command::{RunWithTexts, decision};
use molly_loop::entry::{Entry, StopCause};
use molly_loop::facilitator::missing;
use molly_loop::repeat::Runs;
use molly_loop::step::Step;
use molly_loop::steps::{Delivery, Fix, FixedItem, Record};
use serde_json::{Value, json};

use super::LoopGate;
use crate::{RunError, Summary, io, journal, view};

/// The file in the evidence folder that holds the entry for the loop.
pub const RESULT_FILE: &str = "loop-result.json";

impl LoopGate {
    /// Writes [`RESULT_FILE`] beside the evidence of a finished run: the entry for the loop, and
    /// what the loop does with it. A run that waits for consent has no result yet.
    ///
    /// # Errors
    ///
    /// [`RunError::Io`] when the run has no evidence folder, its evidence or journal cannot be
    /// read, or the file cannot be written. The verdict of the run stands.
    pub fn report(&self, summary: &Summary) -> Result<(), RunError> {
        if summary.verdict == "AWAITING_APPROVAL" {
            return Ok(());
        }
        if summary.evidence.as_os_str().is_empty() {
            let run = &summary.run_id;
            let text = format!("run {run} has no evidence folder, so there is no {RESULT_FILE}");
            return Err(RunError::Io(text));
        }
        let entry = self.entry(summary)?;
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
        std::fs::write(path, document.to_string()).map_err(io("write the loop result"))
    }

    fn entry(&self, summary: &Summary) -> Result<Entry, RunError> {
        if summary.verdict != "PASS" {
            return Ok(stopped(summary));
        }
        let entries = journal::read(&summary.state, &summary.run_id).map_err(io("the journal"))?;
        let diff = std::fs::read_to_string(summary.evidence.join("candidate.diff"))
            .map_err(io("read the candidate"))?;
        // The evidence masks secrets. A masked patch is not the one that was checked.
        if verified_diff(&entries).as_deref() != Some(diff.as_str()) {
            return Ok(Entry::Stopped {
                from: Step::Fix,
                cause: StopCause::NoProgress,
                known: "PASS, but candidate.diff is not the exact patch that was checked: a \
                        secret in it was masked, or the file was changed. Do not apply it."
                    .to_owned(),
            });
        }
        let started = view::started(&entries);
        let task = started.and_then(|entry| entry["task_sha256"].as_str());
        let record = Record::Fix(self.fix(diff, task.unwrap_or_default()));
        Ok(Entry::Handoff { record })
    }

    /// The fix as far as a verified run can tell it. The captures from after the change and the
    /// runs of the case that worked before are the caller's to add.
    fn fix(&self, diff: String, task_sha256: &str) -> Fix {
        let review = self.input.run.change().arrival().source == Source::Review;
        let delivery = if review {
            Delivery::Proposal
        } else {
            Delivery::Branch
        };
        let mut given = vec![format!("task {task_sha256}")];
        for step in [Step::Statement, Step::Inventory] {
            given.extend(self.digest(step).map(|sha256| format!("{step} {sha256}")));
        }
        let inventory = self.inventory();
        let items = inventory.into_iter().flat_map(|i| &i.items);
        // The task has to name the tests of the failing stories only, so no other run is claimed.
        let ran = |path: &str| {
            let mut failing = inventory.into_iter().flat_map(|i| i.failing());
            failing.any(|item| item.test.path == path)
        };
        let items = items.map(|item| FixedItem {
            story: item.story.clone(),
            test_sha256: item.test.sha256.clone(),
            runs: Runs {
                passed: u32::from(ran(&item.test.path)),
                failed: 0,
            },
            after: Vec::new(),
        });
        let added = |line: &&str| line.starts_with('+') && !line.starts_with("+++ ");
        Fix {
            delivery: Some(delivery),
            files: changed_files(&diff),
            lines_added: u32::try_from(diff.lines().filter(added).count()).unwrap_or(u32::MAX),
            author: Some(Actor {
                kind: ActorKind::Agent,
                name: "molly-core run".to_owned(),
            }),
            given,
            items: items.collect(),
            diff,
            ..Fix::default()
        }
    }
}

/// The diff of the last check, exactly as it was checked.
fn verified_diff(entries: &[Value]) -> Option<String> {
    let (_, receipt) = view::receipts(entries)
        .into_iter()
        .rfind(|(name, _)| name.starts_with("verify-"))?;
    receipt["diff"].as_str().map(str::to_owned)
}

/// A run without a PASS leaves the step without a record, and says how far it came.
fn stopped(summary: &Summary) -> Entry {
    let (cause, detail) = match &summary.stop {
        Some(stop) => {
            let detail = stop["detail"].as_str().unwrap_or_default();
            (StopCause::OutOfBudget, detail.to_owned())
        }
        None => (StopCause::NoProgress, blockers(&summary.evidence)),
    };
    let (verdict, attempts) = (&summary.verdict, summary.attempts);
    let known = format!("{verdict}, attempts: {attempts}. {detail}");
    Entry::Stopped {
        from: Step::Fix,
        cause,
        known: known.trim_end().to_owned(),
    }
}

/// The blockers of the verdict in one line. Empty when there are none.
fn blockers(evidence: &Path) -> String {
    let verdict = std::fs::read(evidence.join("verdict.json")).unwrap_or_default();
    let verdict: Value = serde_json::from_slice(&verdict).unwrap_or_default();
    let blockers = verdict["blockers"].as_array();
    let texts = blockers.into_iter().flatten().filter_map(Value::as_str);
    texts.collect::<Vec<_>>().join("; ")
}

/// The files that a Git diff changes, from its `diff --git` headers.
fn changed_files(diff: &str) -> Vec<String> {
    let headers = diff
        .lines()
        .filter_map(|line| line.strip_prefix("diff --git a/"));
    let names = headers.filter_map(|names| names.split_once(" b/"));
    names.map(|(_, name)| name.trim().to_owned()).collect()
}
