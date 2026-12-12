//! What a run does next, decided from its journal.
//!
//! [`next`] gets everything it rests on as an argument. It opens no file, reads no clock
//! and knows nothing about the lease, so a process that takes over a run decides exactly
//! what the process before it would have decided.

use crate::command::Command;
use crate::feedback;
use crate::plan::Plan;
use crate::prompt::{NO_CODE_BLOCK, prompt};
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
    /// How many patches and repairs were asked for.
    pub attempts: usize,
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
    if let Some(action) = warm_up(plan, entries) {
        return action;
    }
    let limit = plan.inputs.workflow.max_attempts();
    let mut past = Past::default();
    for attempt in 1..=limit {
        match after(plan, entries, diff, attempt, past) {
            ControlFlow::Break(action) => return action,
            ControlFlow::Continue(updated) => past = updated,
        }
    }
    past.conclude(limit)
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
        return ControlFlow::Break(past.no_progress(attempt - 1));
    }
    if let Some(lost_epoch) = view::lost_epochs(entries, &command, plan.epoch)
        .first()
        .copied()
    {
        return ControlFlow::Break(Action::Settle {
            command,
            lost_epoch,
        });
    }
    let receipt = match view::receipt(entries, &command) {
        Some(receipt) => receipt,
        None => return ControlFlow::Break(Action::Ask { command, prompt }),
    };
    let past = Past {
        prompt_sha256: Some(prompt_sha256),
        ..past
    };
    match Reply::of(&receipt) {
        Reply::Unavailable => {
            ControlFlow::Break(not_run(&["local_model_unavailable"], attempt, past.diff))
        }
        Reply::NoCode => ControlFlow::Continue(Past {
            feedback: Some(NO_CODE_BLOCK.to_string()),
            ..past
        }),
        Reply::Code(code) => match view::verified(entries, attempt) {
            Some(verified) => past.judged(attempt, &verified),
            None => ControlFlow::Break(past.unverified(attempt, code, diff)),
        },
    }
}

/// The request of an attempt, and the prompt that it sends.
fn request(plan: &Plan, attempt: usize, feedback: Option<&str>) -> (Command, String) {
    let prompt = prompt(&plan.inputs.task, &plan.pack, feedback);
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

/// A warm-up belongs to a process, so what an earlier one recorded decides nothing.
fn warm_up(plan: &Plan, entries: &[Value]) -> Option<Action> {
    if !plan.inputs.workflow.warms_up() {
        return None;
    }
    let (command, _) = request(plan, 1, None);
    if view::receipt(entries, &command).is_some() {
        return None;
    }
    let warmup = match view::warmup(entries, plan.epoch) {
        None => return Some(Action::Warm),
        Some(warmup) => warmup,
    };
    if warmup.get("error").and_then(Value::as_str).is_some() {
        return Some(not_run(
            &["local_model_unavailable", "warmup_failed"],
            0,
            String::new(),
        ));
    }
    None
}

fn not_run(blockers: &[&str], attempts: usize, diff: String) -> Action {
    Action::Conclude(Conclusion {
        verdict: json!({"outcome": "NOT_RUN", "blockers": blockers}),
        attempts,
        diff,
    })
}

impl Past {
    /// A diff that matches the last failed patch is not verified twice.
    fn unverified(self, attempt: usize, code: String, diff: Option<&str>) -> Action {
        match diff {
            None => Action::Apply { code },
            Some(diff) if !diff.is_empty() && diff == self.diff => self.no_progress(attempt),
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
    fn judged(self, attempt: usize, verified: &Value) -> ControlFlow<Action, Self> {
        let verdict = verified["verdict"].clone();
        let diff = match &verified["diff"] {
            Value::String(diff) => diff.clone(),
            _ => String::new(),
        };
        if verdict["outcome"] != "FAIL" {
            return ControlFlow::Break(Action::Conclude(Conclusion {
                verdict,
                attempts: attempt,
                diff,
            }));
        }
        ControlFlow::Continue(Past {
            feedback: Some(feedback::repair_feedback(&verdict, &diff)),
            verdict: Some(verdict),
            diff,
            ..self
        })
    }

    /// A limit with no verdict means no valid patch was ever produced.
    fn conclude(self, attempts: usize) -> Action {
        match self.verdict {
            Some(verdict) => Action::Conclude(Conclusion {
                verdict,
                attempts,
                diff: self.diff,
            }),
            None => not_run(&["no_valid_patch"], attempts, self.diff),
        }
    }

    /// A repair that repeats itself cannot succeed, so the last verdict stands.
    fn no_progress(mut self, attempts: usize) -> Action {
        if let Some(verdict) = &mut self.verdict {
            if let Some(Value::Array(blockers)) = verdict.get_mut("blockers") {
                blockers.push(json!("repair_no_progress"));
            } else if verdict.is_object() {
                verdict["blockers"] = json!(["repair_no_progress"]);
            }
        }
        self.conclude(attempts)
    }
}
