//! The `molly.ticket` workflow: one run per ticket attempt.

use laravel::queue::Queueable;
use laravel::workflow::{Run, workflow};
use serde::{Deserialize, Serialize};

/// Molly's 12 steps, in order: Identify, Act, Maintain.
pub const STEPS: [&str; 12] = [
    "hypothesis",
    "evidence",
    "statement",
    "inventory",
    "fix",
    "system_check",
    "plan_comparison",
    "drafts",
    "publish",
    "monitor",
    "compare",
    "follow_up",
];

/// The workflow name runs are stored under.
pub const WORKFLOW: &str = "molly.ticket";

/// The uniqueness key and inbox token of one ticket attempt.
pub fn attempt_key(runner: &str, ticket: &str, attempt: u32) -> String {
    format!("molly.ticket.{runner}.{ticket}.{attempt}")
}

/// A failure a retry cannot fix, reported by the runner.
#[derive(Debug)]
pub struct Reported(pub String);

impl std::fmt::Display for Reported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Reported {}

fn failed(message: String) -> laravel::Error {
    laravel::workflow::fatal(Reported(message))
}

/// What a runner reports about one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepReport {
    pub step: String,
    /// `completed`, `failed` or `skipped`.
    pub status: String,
    #[serde(default)]
    pub detail: Option<String>,
}

/// How a ticket attempt ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptEnd {
    /// `completed` or `failed`.
    pub status: String,
    #[serde(default)]
    pub detail: Option<String>,
}

/// One message a runner sends to an attempt's inbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AttemptEvent {
    Step(StepReport),
    End(AttemptEnd),
}

/// The recorded result of one step activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepOutcome {
    pub status: String,
    pub detail: Option<String>,
}

/// The output of a finished attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptOutcome {
    pub status: String,
    pub steps_recorded: Vec<String>,
    pub detail: Option<String>,
}

/// One ticket attempt by one runner.
#[derive(Queueable)]
pub struct TicketAttempt {
    pub ticket: String,
    pub attempt: u32,
    pub runner: String,
}

#[workflow(name = "molly.ticket", queue = "molly-tickets")]
impl TicketAttempt {
    async fn handle(self, run: &Run) -> laravel::Result<AttemptOutcome> {
        run.set_attribute("ticket", self.ticket.clone());
        run.set_attribute("runner", self.runner.clone());
        run.set_attribute("attempt", self.attempt.to_string());

        let mut inbox = run.inbox_for(attempt_key(&self.runner, &self.ticket, self.attempt));
        let mut recorded: Vec<String> = Vec::new();

        loop {
            match inbox.next().await? {
                AttemptEvent::Step(report) => {
                    if !STEPS.contains(&report.step.as_str()) {
                        return Err(failed(format!(
                            "`{}` is not one of Molly's 12 steps",
                            report.step
                        )));
                    }
                    let name = report.step.clone();
                    run.step(name.clone(), async move {
                        if report.status == "failed" {
                            Err(failed(
                                report.detail.unwrap_or_else(|| format!("{name} failed")),
                            ))
                        } else {
                            Ok(StepOutcome {
                                status: report.status,
                                detail: report.detail,
                            })
                        }
                    })
                    .tries(1)
                    .await?;
                    recorded.push(report.step);
                }
                AttemptEvent::End(end) => {
                    if end.status == "failed" {
                        return Err(failed(
                            end.detail
                                .unwrap_or_else(|| "the ticket attempt failed".into()),
                        ));
                    }
                    return Ok(AttemptOutcome {
                        status: end.status,
                        steps_recorded: recorded,
                        detail: end.detail,
                    });
                }
            }
        }
    }
}
