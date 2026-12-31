//! The `workflow start|step|complete|show` commands the Python runners call.
//!
//! Each command writes to the workflow store and then drains the `molly-tickets`
//! queue in the same process, so the run advances to its next wait without a
//! separate worker. `workflow work` runs a long-lived worker instead, which is
//! what the workflow dashboard's worker list shows.

use laravel::console::{Console, clap};
use laravel::workflow::{self, RunId, RunInfo, Started};
use serde_json::json;

use crate::workflows::ticket_attempt::{
    AttemptEnd, AttemptEvent, STEPS, StepReport, TicketAttempt, attempt_key,
};

/// Advance queued runs until the `molly-tickets` queue is empty.
async fn drain() -> laravel::Result<()> {
    let exe = std::env::current_exe()?;
    let status = std::process::Command::new(exe)
        .args([
            "queue:work",
            "--queue=molly-tickets",
            "--stop-when-empty",
            "--quiet",
        ])
        .stdout(std::process::Stdio::null())
        .envs(crate::settings())
        .status()?;
    if !status.success() {
        return Err(
            std::io::Error::other("queue:work failed while advancing molly.ticket runs").into(),
        );
    }
    Ok(())
}

/// Find the run of one ticket attempt through the indexed attempt table.
async fn find_attempt(
    runner: &str,
    ticket: &str,
    attempt: u32,
) -> laravel::Result<Option<RunInfo>> {
    let key = attempt_key(runner, ticket, attempt);
    let row =
        laravel::db::query!("SELECT run_id FROM molly_workflow_attempts WHERE attempt_key = {key}")
            .select_one()
            .await?;
    let Some(row) = row else { return Ok(None) };
    let id: String = row.try_get("run_id")?;
    let id: RunId = id
        .parse()
        .map_err(|_| std::io::Error::other(format!("bad run id {id}")))?;
    workflow::find(id).await
}

/// Remember which run belongs to an attempt key.
async fn remember_attempt(
    runner: &str,
    ticket: &str,
    attempt: u32,
    run_id: &str,
) -> laravel::Result<()> {
    let key = attempt_key(runner, ticket, attempt);
    let attempt = i64::from(attempt);
    laravel::db::query!(
        "INSERT INTO molly_workflow_attempts (attempt_key, runner, ticket, attempt, run_id) VALUES ({key}, {runner}, {ticket}, {attempt}, {run_id}) ON CONFLICT (attempt_key) DO NOTHING"
    )
    .statement()
    .await?;
    Ok(())
}

/// Start the durable workflow for one ticket attempt. Starting the same attempt twice returns the existing run.
#[derive(clap::Parser)]
#[command(name = "workflow:start")]
pub struct Start {
    /// The Linear ticket, such as MME-1234.
    #[arg(long)]
    ticket: String,
    /// The attempt number, starting at 1.
    #[arg(long, default_value_t = 1)]
    attempt: u32,
    /// The runner making the attempt, such as claude-lanes or local.
    #[arg(long, default_value = "claude-lanes")]
    runner: String,
}

#[laravel::console::command]
impl Start {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let key = attempt_key(&self.runner, &self.ticket, self.attempt);
        // One run per attempt, also after it finished: the engine's unique key only
        // holds while a run is unfinished, so the attempt table decides.
        if let Some(run) = find_attempt(&self.runner, &self.ticket, self.attempt).await? {
            console.line(
                json!({ "run_id": run.id().to_string(), "key": key, "existing": true }).to_string(),
            );
            return Ok(0);
        }
        let started = TicketAttempt {
            ticket: self.ticket.clone(),
            attempt: self.attempt,
            runner: self.runner.clone(),
        }
        .start()
        .unique(key.clone())
        .claim(key.clone())
        .attribute("ticket", self.ticket.clone())
        .attribute("runner", self.runner.clone())
        .attribute("attempt", self.attempt.to_string())
        .await?;
        remember_attempt(
            &self.runner,
            &self.ticket,
            self.attempt,
            &started.id().to_string(),
        )
        .await?;
        drain().await?;
        let existing = matches!(started, Started::Existing(_));
        console.line(
            json!({ "run_id": started.id().to_string(), "key": key, "existing": existing })
                .to_string(),
        );
        Ok(0)
    }
}

async fn deliver(
    console: &mut Console,
    runner: &str,
    ticket: &str,
    attempt: u32,
    event: AttemptEvent,
) -> laravel::Result<u8> {
    let key = attempt_key(runner, ticket, attempt);
    let resumed = workflow::resume(key.clone(), event).await?;
    if resumed == workflow::Resumed::NotFound {
        console.error(format!(
            "no unfinished workflow run owns `{key}`; call workflow:start first"
        ));
        return Ok(1);
    }
    drain().await?;
    let run = find_attempt(runner, ticket, attempt).await?;
    console.line(
        json!({
            "key": key,
            "run_id": run.as_ref().map(|run| run.id().to_string()),
            "status": run.as_ref().map(|run| run.status().as_str()),
        })
        .to_string(),
    );
    Ok(0)
}

/// Record one of Molly's 12 steps for a ticket attempt.
#[derive(clap::Parser)]
#[command(name = "workflow:step")]
pub struct Step {
    #[arg(long)]
    ticket: String,
    #[arg(long, default_value_t = 1)]
    attempt: u32,
    #[arg(long, default_value = "claude-lanes")]
    runner: String,
    /// One of: hypothesis, evidence, statement, inventory, fix, system_check, plan_comparison, drafts, publish, monitor, compare, follow_up.
    #[arg(long)]
    step: String,
    /// completed, failed or skipped.
    #[arg(long, default_value = "completed")]
    status: String,
    #[arg(long)]
    detail: Option<String>,
}

#[laravel::console::command]
impl Step {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !STEPS.contains(&self.step.as_str()) {
            console.error(format!(
                "`{}` is not one of Molly's 12 steps: {}",
                self.step,
                STEPS.join(", ")
            ));
            return Ok(2);
        }
        if !["completed", "failed", "skipped"].contains(&self.status.as_str()) {
            console.error("status must be completed, failed or skipped");
            return Ok(2);
        }
        deliver(
            console,
            &self.runner,
            &self.ticket,
            self.attempt,
            AttemptEvent::Step(StepReport {
                step: self.step,
                status: self.status,
                detail: self.detail,
            }),
        )
        .await
    }
}

/// End a ticket attempt: completed or failed.
#[derive(clap::Parser)]
#[command(name = "workflow:complete")]
pub struct Complete {
    #[arg(long)]
    ticket: String,
    #[arg(long, default_value_t = 1)]
    attempt: u32,
    #[arg(long, default_value = "claude-lanes")]
    runner: String,
    /// completed or failed.
    #[arg(long, default_value = "completed")]
    status: String,
    #[arg(long)]
    detail: Option<String>,
}

#[laravel::console::command]
impl Complete {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if !["completed", "failed"].contains(&self.status.as_str()) {
            console.error("status must be completed or failed");
            return Ok(2);
        }
        deliver(
            console,
            &self.runner,
            &self.ticket,
            self.attempt,
            AttemptEvent::End(AttemptEnd {
                status: self.status,
                detail: self.detail,
            }),
        )
        .await
    }
}

/// Show the workflow run of one ticket attempt as JSON.
#[derive(clap::Parser)]
#[command(name = "workflow:attempt")]
pub struct Attempt {
    #[arg(long)]
    ticket: String,
    #[arg(long, default_value_t = 1)]
    attempt: u32,
    #[arg(long, default_value = "claude-lanes")]
    runner: String,
}

#[laravel::console::command]
impl Attempt {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let Some(run) = find_attempt(&self.runner, &self.ticket, self.attempt).await? else {
            console.error("no workflow run for that ticket attempt");
            return Ok(1);
        };
        console.line(serde_json::to_string(&run)?);
        Ok(0)
    }
}

/// Work the `molly-tickets` queue until stopped, so the workflow dashboard sees a live worker.
#[derive(clap::Parser)]
#[command(name = "workflow:work")]
pub struct Work {}

#[laravel::console::command]
impl Work {
    async fn handle(self, _console: &mut Console) -> laravel::Result<u8> {
        let status = std::process::Command::new(std::env::current_exe()?)
            .args(["queue:work", "--queue=molly-tickets"])
            .envs(crate::settings())
            .status()?;
        Ok(status.code().unwrap_or(1) as u8)
    }
}
