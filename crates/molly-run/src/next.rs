//! What a run does next, decided from its journal.
//!
//! [`next`] gets everything it rests on as an argument. It opens no file, reads no clock
//! and knows nothing about the lease, so a process that takes over a run decides exactly
//! what the process before it would have decided.

use crate::budget::{self, Budget, Fingerprint};
use crate::command::Command;
use crate::feedback;
use crate::plan::Plan;
use crate::prompt::{new_contents, no_code_block, prompt_with_evidence};
use crate::reply::Reply;
use crate::view;
use crate::workflow::{Stage, Workflow};
use molly_verify::sha256_hex;
use serde_json::{Value, json};
use std::ops::ControlFlow;

/// The one thing to do now.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Load the model before the first request.
    Warm,
    /// Record that an earlier process sent this request and was killed before the reply.
    Settle { command: Command, lost_epoch: u64 },
    /// Send the prompt to the model.
    Ask { command: Command, prompt: String },
    /// Write the model's code and work out the diff.
    Apply { code: String },
    /// Have the diff verified.
    Verify { command: Command, diff: String },
    /// End the run.
    Conclude(Conclusion),
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Conclusion {
    pub verdict: Value,
    /// The diff that was verified last, empty when none was.
    pub diff: String,
}

/// What the attempts so far leave for the next one.
#[derive(Debug, Default)]
struct Past {
    /// What the next prompt says went wrong (`None` before the first attempt).
    feedback: Option<String>,
    /// The digest of the last prompt that was answered.
    prompt_sha256: Option<String>,
    /// The last verdict (`None` while no attempt held code).
    verdict: Option<Value>,
    /// The diff that this verdict is about.
    diff: String,
    /// The fingerprint of every verdict of this run that failed, oldest first.
    failures: Vec<Fingerprint>,
}

/// The next action of the run, with no budget beyond the workflow's own attempt limit.
/// `diff` is the diff of the code that was just applied, the one thing the journal does
/// not hold yet.
#[must_use]
pub fn next(plan: &Plan, entries: &[Value], diff: Option<&str>) -> Action {
    next_with(plan, entries, diff, &Budget::unbounded())
}

/// The next action of the run under a [`Budget`]. A request that the budget refuses is
/// never sent: the run concludes `NOT_RUN` with a [`budget::Stop`] (exit code 5), and a
/// model that was not asked is not warmed up either.
#[must_use]
pub fn next_with(plan: &Plan, entries: &[Value], diff: Option<&str>, budget: &Budget) -> Action {
    // A warm-up belongs to a process, so what an earlier one recorded decides nothing.
    let warmup = view::warmup(entries, plan.epoch);
    if warmup.is_none() && warms_up(plan, entries) && budget.refuse(0, &[]).is_none() {
        return Action::Warm;
    }
    // A lost request counts whatever the run does next, so this comes before every end of it.
    if let Some((command, lost_epoch)) = view::unanswered(entries, plan.epoch) {
        return Action::Settle {
            command,
            lost_epoch,
        };
    }
    let reasons = hopeless(plan);
    if !reasons.is_empty() {
        let blockers: Vec<&str> = reasons.iter().map(String::as_str).collect();
        return not_run(&blockers, String::new());
    }
    if let Some(warmup) = &warmup {
        if warmup.get("error").and_then(Value::as_str).is_some() {
            return not_run(&["local_model_unavailable", "warmup_failed"], String::new());
        }
    }
    let limit = plan.inputs.workflow.max_attempts();
    let mut past = Past::default();
    for attempt in 1..=limit {
        match after(plan, entries, diff, attempt, past, budget) {
            ControlFlow::Break(action) => return action,
            ControlFlow::Continue(updated) => past = updated,
        }
    }
    past.conclude()
}

/// One attempt is replayed; the first gap in the journal is the answer.
fn after(
    plan: &Plan,
    entries: &[Value],
    diff: Option<&str>,
    attempt: usize,
    past: Past,
    budget: &Budget,
) -> ControlFlow<Action, Past> {
    let stage = stage_of(&plan.inputs.workflow, attempt);
    // A stage that waits for a failed verification does not run before there is one.
    if !stage.is_none_or(|stage| runs(stage, &past)) {
        return ControlFlow::Break(past.conclude());
    }
    let retry = retry_of(&plan.inputs.workflow, stage);
    let (command, prompt) = request(plan, attempt, past.feedback.as_deref(), retry);
    let prompt_sha256 = sha256_hex(prompt.as_bytes());
    if feedback::no_progress(past.prompt_sha256.as_deref(), &prompt_sha256) {
        return ControlFlow::Break(past.no_progress());
    }
    let Some(receipt) = view::reply(entries, &command) else {
        if let Some(stop) = budget.refuse(attempt - 1, &past.failures) {
            return ControlFlow::Break(past.stopped(&stop));
        }
        return ControlFlow::Break(Action::Ask { command, prompt });
    };
    let past = Past {
        prompt_sha256: Some(prompt_sha256),
        ..past
    };
    // A verdict counts for the code and the base that it is about.
    match Reply::of(&receipt) {
        Reply::Unavailable => ControlFlow::Break(not_run(&["local_model_unavailable"], past.diff)),
        Reply::NoCode => ControlFlow::Continue(Past {
            feedback: Some(no_code_block(&plan.inputs.task)),
            ..past
        }),
        Reply::Code(code) => match view::verified(view::since_base(entries), attempt) {
            Some(verified) => past.judged(&verified),
            None => {
                let code = new_contents(&plan.inputs.task, &plan.pack, code);
                ControlFlow::Break(past.unverified(attempt, code, diff))
            }
        },
    }
}

/// Where control goes after a failure, from the `retry_to` of the stage of the attempt.
/// [`hopeless`] has refused a `retry_to` to any other kind of stage before a request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Retry {
    /// Back to verification: the new code is applied and verified. This is also what no
    /// `retry_to` means.
    Verify,
    /// Back to the patch stage: the attempt is a fresh `implement` request that carries
    /// the feedback.
    Patch,
}

/// The stage that an attempt belongs to: the patch attempts come first, then the repairs.
fn stage_of(workflow: &Workflow, attempt: usize) -> Option<&Stage> {
    let patches = workflow
        .stage("agent.patch")
        .and_then(|stage| stage.max_attempts)
        .unwrap_or(1);
    if attempt <= patches {
        workflow.stage("agent.patch")
    } else {
        workflow.stage("agent.repair")
    }
}

/// Does the `when` of the stage hold? No `when` always holds. `verification.failed` holds
/// once an attempt of this run did not end in a pass: its verification failed, or its reply
/// had no code to verify. `verification.passed` never holds here, because a pass ends the
/// run. A condition that is not known does not hold.
fn runs(stage: &Stage, past: &Past) -> bool {
    match stage.when.as_deref().map(str::trim) {
        None | Some("always") => true,
        Some("verification.failed") => past.feedback.is_some(),
        Some(_) => false,
    }
}

fn retry_of(workflow: &Workflow, stage: Option<&Stage>) -> Retry {
    let Some(target) = stage
        .and_then(|stage| stage.retry_to.as_deref())
        .and_then(|id| workflow.stage_by_id(id))
    else {
        return Retry::Verify;
    };
    match target.uses.as_str() {
        "agent.patch" => Retry::Patch,
        _ => Retry::Verify,
    }
}

/// The request of an attempt, and the prompt that it sends.
fn request(plan: &Plan, attempt: usize, feedback: Option<&str>, retry: Retry) -> (Command, String) {
    let prompt = prompt_with_evidence(
        &plan.inputs.task,
        &plan.pack,
        &plan.dropped,
        plan.evidence_pack.as_ref().map(|frozen| &frozen.pack),
        feedback,
    );
    let stage = if feedback.is_none() || retry == Retry::Patch {
        "implement"
    } else {
        "repair"
    };
    let command = Command::ModelRequest {
        attempt,
        stage: stage.to_string(),
        prompt_sha256: sha256_hex(prompt.as_bytes()),
    };
    (command, prompt)
}

/// A process loads the model before it sends the first request of the run, and not for
/// anything else.
fn warms_up(plan: &Plan, entries: &[Value]) -> bool {
    if !plan.inputs.workflow.warms_up() || !hopeless(plan).is_empty() {
        return false;
    }
    let (command, _) = request(plan, 1, None, Retry::Verify);
    view::reply(entries, &command).is_none()
}

/// The `when` values that this loop understands.
const WHEN_VALUES: [&str; 3] = ["always", "verification.failed", "verification.passed"];

/// The blockers of a workflow whose `when` or `retry_to` this loop cannot follow. They are
/// found before any request, so a run never spends one to find out.
fn unfollowable(workflow: &Workflow) -> Vec<String> {
    let mut blockers = Vec::new();
    for stage in &workflow.stages {
        if let Some(when) = stage.when.as_deref() {
            if !WHEN_VALUES.contains(&when.trim()) {
                blockers.push(format!("when_unknown: {when}"));
            }
        }
        let target = stage
            .retry_to
            .as_deref()
            .and_then(|id| workflow.stage_by_id(id));
        if let Some(target) = target {
            if !matches!(
                target.uses.as_str(),
                "verification.independent" | "agent.patch"
            ) {
                blockers.push(format!("retry_to_unsupported: {}", target.uses));
            }
        }
    }
    blockers
}

/// Why no patch can pass, whatever the model writes. Empty when the model can be asked.
fn hopeless(plan: &Plan) -> Vec<String> {
    let mut blockers = plan.missing_tests.clone();
    blockers.extend(unfollowable(&plan.inputs.workflow));
    if let Some(frozen) = &plan.evidence_pack {
        for blocker in &frozen.pack.blockers {
            let referent = blocker
                .referent
                .as_deref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default();
            blockers.push(format!(
                "evidence_blocker:{}:{}{referent}: {}",
                blocker.namespace.as_str(),
                blocker.code,
                blocker.message
            ));
        }
    }
    blockers.extend(not_shown(plan));
    blockers.extend(references_not_shown(plan));
    blockers
}

/// The blockers of a run whose model does not see a file that it may rewrite: one for
/// every authorized file that was left out. With one file the blocker is what it always was.
fn not_shown(plan: &Plan) -> Vec<String> {
    plan.inputs
        .task
        .authorized_files
        .iter()
        .filter_map(|file| {
            let entry = plan
                .dropped
                .iter()
                .find(|entry| entry["path"].as_str() == Some(file.as_str()))?;
            let reason = why(plan, entry);
            Some(format!("authorized_file_not_shown: {file} ({reason})"))
        })
        .collect()
}

/// Why the model does not get a file. With a size, the number is what the budget has to be so that
/// the model gets it.
fn why(plan: &Plan, entry: &Value) -> String {
    let reason = entry["reason"].as_str().unwrap_or_default();
    let mut size = String::new();
    if let Some(tokens) = entry["tokens"].as_u64() {
        let used = entry["used"].as_u64().unwrap_or_default();
        let budget = plan.inputs.workflow.retrieval.max_context_tokens;
        let total = used.saturating_add(tokens);
        size = format!(": {total} of {budget} tokens");
    }
    format!("{reason}{size}")
}

/// The blockers for the references of the task that the model does not see: the base cannot give
/// the text, or the text does not fit.
fn references_not_shown(plan: &Plan) -> Vec<String> {
    let mut blockers = Vec::new();
    for reference in &plan.inputs.task.references {
        let lines = reference.lines.map(|lines| lines.to_string());
        let entry = plan.dropped.iter().find(|entry| {
            entry["path"].as_str() == Some(reference.path.as_str())
                && entry["lines"].as_str() == lines.as_deref()
        });
        let Some(entry) = entry else { continue };
        let reason = why(plan, entry);
        let blocker = if entry["tokens"].as_u64().is_some() {
            format!("reference_not_shown: {reference} ({reason})")
        } else {
            format!("reference_missing: {reference} ({reason})")
        };
        blockers.push(blocker);
    }
    blockers
}

fn not_run(blockers: &[&str], diff: String) -> Action {
    Action::Conclude(Conclusion {
        verdict: json!({"outcome": "NOT_RUN", "blockers": blockers}),
        diff,
    })
}

impl Past {
    /// A diff that matches the last failed patch is not verified twice.
    fn unverified(self, attempt: usize, code: String, diff: Option<&str>) -> Action {
        match diff {
            None => Action::Apply { code },
            Some(diff) if !diff.is_empty() && diff == self.diff => self.no_progress(),
            Some(diff) => Action::Verify {
                command: Command::Verify {
                    attempt,
                    diff_sha256: sha256_hex(diff.as_bytes()),
                },
                diff: diff.to_string(),
            },
        }
    }

    /// Only a failure is worth a repair; anything else ends the run.
    fn judged(self, verified: &Value) -> ControlFlow<Action, Self> {
        let verdict = verified["verdict"].clone();
        let diff = match &verified["diff"] {
            Value::String(diff) => diff.clone(),
            _ => String::new(),
        };
        if verdict["outcome"] != "FAIL" {
            return ControlFlow::Break(Action::Conclude(Conclusion { verdict, diff }));
        }
        let mut failures = self.failures;
        failures.extend(budget::of_verdict(&verdict));
        ControlFlow::Continue(Past {
            feedback: Some(feedback::repair_feedback(&verdict, &diff)),
            verdict: Some(verdict),
            diff,
            failures,
            ..self
        })
    }

    /// The budget refused the next request, so the run ends without sending it.
    fn stopped(self, stop: &budget::Stop) -> Action {
        Action::Conclude(Conclusion {
            verdict: stop.to_verdict(),
            diff: self.diff,
        })
    }

    /// A limit with no verdict means no valid patch was ever produced.
    fn conclude(self) -> Action {
        match self.verdict {
            Some(verdict) => Action::Conclude(Conclusion {
                verdict,
                diff: self.diff,
            }),
            None => not_run(&["no_valid_patch"], self.diff),
        }
    }

    /// A repair that repeats itself cannot succeed, so the last verdict stands.
    fn no_progress(mut self) -> Action {
        if let Some(verdict) = &mut self.verdict {
            if let Some(Value::Array(blockers)) = verdict.get_mut("blockers") {
                blockers.push(json!("repair_no_progress"));
            } else if verdict.is_object() {
                verdict["blockers"] = json!(["repair_no_progress"]);
            }
        }
        self.conclude()
    }
}
