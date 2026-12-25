//! What a run does next, decided from its journal.
//!
//! [`next`] gets everything it rests on as an argument. It opens no file, reads no clock
//! and knows nothing about the lease, so a process that takes over a run decides exactly
//! what the process before it would have decided.

use crate::command::Command;
use crate::feedback;
use crate::plan::Plan;
use crate::prompt::{new_contents, no_code_block, prompt_with_evidence_and_steps};
use crate::reply::Reply;
use crate::view;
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
}

/// The next action of the run. `diff` is the diff of the code that was just applied, the
/// one thing the journal does not hold yet.
#[must_use]
pub fn next(plan: &Plan, entries: &[Value], diff: Option<&str>) -> Action {
    // A warm-up belongs to a process, so what an earlier one recorded decides nothing.
    let warmup = view::warmup(entries, plan.epoch);
    if warmup.is_none() && warms_up(plan, entries) {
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
        let mut action = not_run(&blockers, String::new());
        if let Action::Conclude(conclusion) = &mut action {
            if plan.preflight.failed() {
                conclusion.verdict["preflight"] = plan.preflight.to_json();
            }
        }
        return action;
    }
    if let Some(warmup) = &warmup {
        if warmup.get("error").and_then(Value::as_str).is_some() {
            return not_run(&["local_model_unavailable", "warmup_failed"], String::new());
        }
    }
    let limit = plan.inputs.workflow.max_attempts();
    let mut past = Past::default();
    for attempt in 1..=limit {
        match after(plan, entries, diff, attempt, past) {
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
) -> ControlFlow<Action, Past> {
    let (command, prompt) = request(plan, attempt, past.feedback.as_deref());
    let prompt_sha256 = sha256_hex(prompt.as_bytes());
    if feedback::no_progress(past.prompt_sha256.as_deref(), &prompt_sha256) {
        return ControlFlow::Break(past.no_progress());
    }
    let Some(receipt) = view::reply(entries, &command) else {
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

/// The request of an attempt, and the prompt that it sends.
fn request(plan: &Plan, attempt: usize, feedback: Option<&str>) -> (Command, String) {
    let is_repair = feedback.is_some();
    let matched_steps = crate::custom_steps::resolve_steps(
        &plan.custom_steps,
        &plan.inputs.task.repo,
        &plan.inputs.task.id,
        &plan.inputs.task.authorized_files,
        Some(is_repair),
    );
    let prompt = prompt_with_evidence_and_steps(
        &plan.inputs.task,
        &plan.pack,
        &plan.dropped,
        plan.evidence_pack.as_ref().map(|frozen| &frozen.pack),
        feedback,
        &matched_steps,
    );
    let stage = if feedback.is_none() {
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
    let (command, _) = request(plan, 1, None);
    view::reply(entries, &command).is_none()
}

/// Why no patch can pass, whatever the model writes. Empty when the model can be asked. A check
/// of the preflight that failed comes first: the machine cannot run the commands of the task.
pub(crate) fn hopeless(plan: &Plan) -> Vec<String> {
    let mut blockers = plan.preflight.blockers();
    blockers.extend(plan.missing_tests.iter().cloned());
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
    if let Some(shown) = not_shown(plan) {
        blockers.push(shown);
    }
    blockers.extend(references_not_shown(plan));
    blockers
}

/// The blocker of a run whose model does not see the file that it has to rewrite.
fn not_shown(plan: &Plan) -> Option<String> {
    let file = plan.inputs.task.authorized_files.first()?;
    let entry = plan
        .dropped
        .iter()
        .find(|entry| entry["path"].as_str() == Some(file.as_str()))?;
    let reason = why(plan, entry);
    Some(format!("authorized_file_not_shown: {file} ({reason})"))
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
        ControlFlow::Continue(Past {
            feedback: Some(feedback::repair_feedback(&verdict, &diff)),
            verdict: Some(verdict),
            diff,
            ..self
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
