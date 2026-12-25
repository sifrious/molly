//! Execute a pinned workflow through a caller's [`StageExecutor`], durably.
//!
//! The engine keeps no scheduler state on disk. On every call it walks the pinned stage graph
//! from the start and, while the run's record has an attempt for the next dispatch, reuses
//! that attempt's outcome instead of executing it again. Where the record ends, it executes.
//! Because the workflow is pinned and the walk is deterministic, a resumed run takes the same
//! decisions as the first process did.
//!
//! Every attempt is written as `Running` before the executor is called, and with its outcome
//! after. An attempt still `Running` on resume becomes `UnknownOutcome`, and the run waits for
//! a [`ReconcileAction`].
//!
//! The engine, not the executor, decides what counts: only `verification.independent` can
//! report GREEN, only a RED check can confirm RED, only `agent.patch` and `agent.repair` can
//! change code, and `evidence.finalize` runs only after GREEN.

use std::time::Instant;

use super::FlowError;
use super::contract::{
    ApprovalDecision, ApprovalRecord, ExecutionTrace, LeaseContract, ReconcileAction,
    ReconcileRecord, RunStatus, StageOutcome, StageRecord, StageStatus, TraceEvent, TraceLine,
    WorkflowRunRecord,
};
use super::loader::{Flow, PlannedStage};
use super::schema::{Condition, Escalation, FlowDefinition, FlowStage, StageKind};
use super::store::{FlowStore, LoadedRun, now_s};

/// The lease length when a stage names no longer timeout.
pub const DEFAULT_LEASE_TTL_S: u64 = 300;
/// Added to a stage's own timeout when the lease is renewed for it.
const LEASE_MARGIN_S: u64 = 60;
/// A guard against a scheduler bug. A valid graph converges long before this.
const MAX_SCHEDULER_STEPS: usize = 100_000;

/// Runs one stage attempt. The engine calls it and records what it reports.
pub trait StageExecutor {
    fn execute(&mut self, request: &StageRequest<'_>) -> StageReport;
}

/// What the executor gets for one attempt.
#[derive(Debug, Clone)]
pub struct StageRequest<'a> {
    pub run_id: &'a str,
    pub task_id: &'a str,
    pub stage_id: &'a str,
    pub kind: StageKind,
    pub stage: &'a FlowStage,
    pub definition: &'a FlowDefinition,
    /// `<run_id>:<stage_id>:attempt-<n>`. Use it as an idempotency key.
    pub effect_id: &'a str,
    pub attempt: usize,
    /// The stage's model, or the `agent.patch` model for another agent stage.
    pub model: Option<&'a str>,
    pub workflow_sha256: &'a str,
    pub criteria_sha256: &'a str,
    /// True when this effect id ran before with an unknown outcome and a person chose to
    /// retry it.
    pub reconciling: bool,
}

/// What the executor reports for one attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageReport {
    pub outcome: StageOutcome,
    pub tokens_used: u64,
    pub elapsed_s: u64,
    /// The digest of the change, for a stage that changed code.
    pub diff_sha256: Option<String>,
}

impl StageReport {
    fn with_outcome(outcome: StageOutcome) -> Self {
        Self {
            outcome,
            tokens_used: 0,
            elapsed_s: 0,
            diff_sha256: None,
        }
    }

    #[must_use]
    pub fn passed() -> Self {
        Self::with_outcome(StageOutcome::Passed)
    }

    #[must_use]
    pub fn failed(reason: impl Into<String>) -> Self {
        Self::with_outcome(StageOutcome::Failed {
            reason: reason.into(),
        })
    }

    #[must_use]
    pub fn red_confirmed(evidence_digest: impl Into<String>) -> Self {
        Self::with_outcome(StageOutcome::RedConfirmed {
            evidence_digest: evidence_digest.into(),
        })
    }

    #[must_use]
    pub fn verified_green(verdict_digest: impl Into<String>) -> Self {
        Self::with_outcome(StageOutcome::VerifiedGreen {
            verdict_digest: verdict_digest.into(),
        })
    }

    #[must_use]
    pub fn escalate(reason: impl Into<String>) -> Self {
        Self::with_outcome(StageOutcome::Escalate {
            reason: reason.into(),
        })
    }

    #[must_use]
    pub fn with_tokens(mut self, tokens_used: u64) -> Self {
        self.tokens_used = tokens_used;
        self
    }

    #[must_use]
    pub fn with_elapsed(mut self, elapsed_s: u64) -> Self {
        self.elapsed_s = elapsed_s;
        self
    }

    #[must_use]
    pub fn with_diff(mut self, diff_sha256: impl Into<String>) -> Self {
        self.diff_sha256 = Some(diff_sha256.into());
        self
    }
}

/// The run after one engine call, and what that call traced.
#[derive(Debug, Clone)]
pub struct RunReport {
    pub record: WorkflowRunRecord,
    pub trace: ExecutionTrace,
}

/// Drives runs stored in a [`FlowStore`].
#[derive(Debug, Clone)]
pub struct FlowEngine<'s> {
    store: &'s FlowStore,
    holder: String,
    lease_ttl_s: u64,
}

enum Decision {
    Approval(ApprovalDecision),
    Reconcile(ReconcileAction),
}

impl<'s> FlowEngine<'s> {
    /// An engine that leases runs as `holder`.
    #[must_use]
    pub fn new(store: &'s FlowStore, holder: impl Into<String>) -> Self {
        Self {
            store,
            holder: holder.into(),
            lease_ttl_s: DEFAULT_LEASE_TTL_S,
        }
    }

    #[must_use]
    pub fn with_lease_ttl(mut self, lease_ttl_s: u64) -> Self {
        self.lease_ttl_s = lease_ttl_s.max(1);
        self
    }

    /// Start or resume a run until it ends or waits for a person.
    ///
    /// # Errors
    ///
    /// Pin, lease, store and history errors. A run that fails a safety check is not an error:
    /// it ends `Failed` with a reason.
    pub fn run(
        &self,
        run_id: &str,
        executor: &mut dyn StageExecutor,
    ) -> Result<RunReport, FlowError> {
        self.drive(run_id, None, executor)
    }

    /// Record a person's decision on the attempt the run waits for, then continue.
    ///
    /// # Errors
    ///
    /// [`FlowError::Decision`] when the run does not wait for approval, and the errors of
    /// [`FlowEngine::run`].
    pub fn approve(
        &self,
        run_id: &str,
        decision: ApprovalDecision,
        executor: &mut dyn StageExecutor,
    ) -> Result<RunReport, FlowError> {
        self.drive(run_id, Some(Decision::Approval(decision)), executor)
    }

    /// Decide what to do with an attempt whose outcome is unknown, then continue.
    ///
    /// # Errors
    ///
    /// [`FlowError::Decision`] when the run has no unknown outcome, and the errors of
    /// [`FlowEngine::run`].
    pub fn reconcile(
        &self,
        run_id: &str,
        action: ReconcileAction,
        executor: &mut dyn StageExecutor,
    ) -> Result<RunReport, FlowError> {
        self.drive(run_id, Some(Decision::Reconcile(action)), executor)
    }

    fn drive(
        &self,
        run_id: &str,
        decision: Option<Decision>,
        executor: &mut dyn StageExecutor,
    ) -> Result<RunReport, FlowError> {
        let LoadedRun { record, flow } = self.store.load_run(run_id)?;
        if record.status.is_terminal() {
            if decision.is_some() {
                return Err(FlowError::Decision(format!(
                    "run {run_id} has ended ({:?}), so there is nothing to decide",
                    record.status
                )));
            }
            return Ok(RunReport {
                record,
                trace: ExecutionTrace::default(),
            });
        }

        let lease = self
            .store
            .acquire_lease(run_id, &self.holder, now_s(), self.lease_ttl_s)?;
        let next_seq = self
            .store
            .read_trace(run_id)?
            .last()
            .map_or(0, |line| line.seq + 1);
        let mut driver = Driver::new(self.store, &flow, executor, record, lease, next_seq);
        driver.lease_ttl_s = self.lease_ttl_s;

        let result = match decision {
            Some(decision) => driver.decide(decision),
            None => Ok(()),
        }
        .and_then(|()| driver.drive());
        // A lease lost during the run cannot be released, and the error already says so.
        let _ = self.store.release_lease(&driver.lease, now_s());
        result?;

        Ok(RunReport {
            record: driver.record,
            trace: ExecutionTrace {
                events: driver.emitted,
            },
        })
    }
}

enum Step {
    Continue,
    Stop(RunStatus, Option<String>),
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    NotRun,
    Passed,
    Failed,
}

/// What the engine makes of one recorded attempt. A pure function of the record and the
/// stage, so replay reaches the same judgement as the first run.
struct Judgement {
    status: StageStatus,
    digest: Option<String>,
    error: Option<String>,
    /// The executor claimed something its stage may not claim.
    violation: bool,
    escalate: bool,
}

impl Judgement {
    fn passed(digest: Option<String>) -> Self {
        Self {
            status: StageStatus::Passed,
            digest,
            error: None,
            violation: false,
            escalate: false,
        }
    }

    fn failed(error: impl Into<String>) -> Self {
        Self {
            status: StageStatus::Failed,
            digest: None,
            error: Some(error.into()),
            violation: false,
            escalate: false,
        }
    }
}

fn judge(stage: &PlannedStage, record: &StageRecord) -> Judgement {
    let kind = stage.kind;
    let id = &stage.id;
    let outcome = record.outcome.clone().unwrap_or(StageOutcome::Failed {
        reason: "no outcome was recorded".to_owned(),
    });

    let violation = match &outcome {
        StageOutcome::VerifiedGreen { .. } if kind != StageKind::VerificationIndependent => {
            Some(format!(
                "stage {id:?} ({kind}) reported verified GREEN, and only verification.independent may"
            ))
        }
        StageOutcome::RedConfirmed { .. } if !kind.confirms_red() => Some(format!(
            "stage {id:?} ({kind}) reported a confirmed RED, and only tests.materialize and verification.red may"
        )),
        _ if record.diff_sha256.is_some() && !kind.is_mutating() => Some(format!(
            "stage {id:?} ({kind}) reported a change, and only agent.patch and agent.repair may change code"
        )),
        _ => None,
    };
    if let Some(violation) = violation {
        return Judgement {
            violation: true,
            ..Judgement::failed(violation)
        };
    }
    if let Some(limit) = stage.source.max_tokens {
        if record.tokens_used > limit {
            return Judgement::failed(format!(
                "used {} tokens, over the stage limit of {limit}",
                record.tokens_used
            ));
        }
    }
    if let Some(limit) = stage.source.timeout_s {
        if record.elapsed_s > limit {
            return Judgement::failed(format!("ran {}s, over timeout_s {limit}", record.elapsed_s));
        }
    }

    match outcome {
        StageOutcome::Passed if kind == StageKind::VerificationIndependent => Judgement::failed(
            "verification.independent reported Passed without a verdict digest. Only VerifiedGreen counts as GREEN",
        ),
        StageOutcome::Passed if kind.confirms_red() => Judgement::failed(
            "the RED check reported Passed without evidence. Only RedConfirmed counts as RED",
        ),
        StageOutcome::Passed => Judgement::passed(None),
        StageOutcome::RedConfirmed {
            evidence_digest: digest,
        }
        | StageOutcome::VerifiedGreen {
            verdict_digest: digest,
        } => {
            if digest.trim().is_empty() {
                Judgement::failed("the report has an empty digest")
            } else {
                Judgement::passed(Some(digest))
            }
        }
        StageOutcome::Failed { reason } => Judgement::failed(reason),
        StageOutcome::Escalate { reason } => Judgement {
            escalate: true,
            ..Judgement::failed(reason)
        },
    }
}

/// The claim a violating report made, for the trace.
fn claim(record: &StageRecord) -> &'static str {
    match record.outcome {
        Some(StageOutcome::VerifiedGreen { .. }) => "verified_green",
        Some(StageOutcome::RedConfirmed { .. }) => "red_confirmed",
        _ => "change_code",
    }
}

struct Driver<'a> {
    store: &'a FlowStore,
    flow: &'a Flow,
    executor: &'a mut dyn StageExecutor,
    record: WorkflowRunRecord,
    lease: LeaseContract,
    lease_ttl_s: u64,
    next_seq: u64,
    unsaved: Vec<TraceLine>,
    emitted: Vec<TraceEvent>,
    /// The next recorded attempt that replay has not reached.
    cursor: usize,
    /// True while a recorded attempt is replayed, so its consequences are not traced twice.
    quiet: bool,
    settled: Vec<Option<StageStatus>>,
    last: Vec<Option<StageStatus>>,
    dispatches: Vec<usize>,
    allowance: Vec<usize>,
    verdict: Verdict,
    red_verified: bool,
    independent_green: bool,
    diff_non_empty: bool,
    tokens: u64,
    elapsed: u64,
    attempts: usize,
}

impl<'a> Driver<'a> {
    fn new(
        store: &'a FlowStore,
        flow: &'a Flow,
        executor: &'a mut dyn StageExecutor,
        record: WorkflowRunRecord,
        lease: LeaseContract,
        next_seq: u64,
    ) -> Self {
        let count = flow.stages.len();
        Self {
            store,
            flow,
            executor,
            record,
            lease,
            lease_ttl_s: DEFAULT_LEASE_TTL_S,
            next_seq,
            unsaved: Vec::new(),
            emitted: Vec::new(),
            cursor: 0,
            quiet: false,
            settled: vec![None; count],
            last: vec![None; count],
            dispatches: vec![0; count],
            allowance: flow.stages.iter().map(|stage| stage.max_attempts).collect(),
            verdict: Verdict::NotRun,
            red_verified: false,
            independent_green: false,
            diff_non_empty: false,
            tokens: 0,
            elapsed: 0,
            attempts: 0,
        }
    }

    fn replaying(&self) -> bool {
        self.quiet || self.cursor < self.record.stages.len()
    }

    /// Trace an event.
    fn emit(&mut self, event: TraceEvent) {
        self.unsaved.push(TraceLine {
            seq: self.next_seq,
            run_id: self.record.run_id.clone(),
            event: event.clone(),
        });
        self.next_seq += 1;
        self.emitted.push(event);
    }

    /// Trace a decision, unless it is a decision replay takes again.
    fn note(&mut self, event: TraceEvent) {
        if !self.replaying() {
            self.emit(event);
        }
    }

    fn commit(&mut self) -> Result<(), FlowError> {
        self.record.red_verified = self.red_verified;
        self.record.independent_green = self.independent_green;
        self.record.total_tokens_used = self.tokens;
        self.record.total_elapsed_s = self.elapsed;
        self.record.total_attempts = self.attempts;
        self.store
            .commit(&self.lease, now_s(), &self.record, &self.unsaved)?;
        self.unsaved.clear();
        Ok(())
    }

    fn decide(&mut self, decision: Decision) -> Result<(), FlowError> {
        let run_id = self.record.run_id.clone();
        if matches!(decision, Decision::Reconcile(_)) {
            // This process holds the lease, so an attempt still marked Running belongs to a
            // process that stopped. Its outcome is unknown.
            if let Some(position) = self
                .record
                .stages
                .iter()
                .rposition(|attempt| attempt.status == StageStatus::Running)
            {
                self.record.stages[position].status = StageStatus::UnknownOutcome;
                self.record.status = RunStatus::UnknownOutcome;
                let attempt = &self.record.stages[position];
                let event = TraceEvent::UnknownOutcome {
                    stage_id: attempt.stage_id.clone(),
                    effect_id: attempt.effect_id.clone(),
                };
                self.emit(event);
            }
        }
        let (waiting, what) = match decision {
            Decision::Approval(_) => (StageStatus::WaitingApproval, "approval"),
            Decision::Reconcile(_) => (StageStatus::UnknownOutcome, "reconciliation"),
        };
        let expected = match decision {
            Decision::Approval(_) => RunStatus::WaitingApproval,
            Decision::Reconcile(_) => RunStatus::UnknownOutcome,
        };
        let position = self
            .record
            .stages
            .iter()
            .rposition(|attempt| attempt.status == waiting)
            .filter(|_| self.record.status == expected)
            .ok_or_else(|| {
                FlowError::Decision(format!(
                    "run {run_id} does not wait for {what} (it is {:?})",
                    self.record.status
                ))
            })?;
        let stage_id = self.record.stages[position].stage_id.clone();
        let effect_id = self.record.stages[position].effect_id.clone();

        match decision {
            Decision::Approval(decision) => {
                self.record.approvals.push(ApprovalRecord {
                    stage_id: stage_id.clone(),
                    effect_id: effect_id.clone(),
                    decision,
                });
                self.emit(TraceEvent::ApprovalDecided {
                    stage_id: stage_id.clone(),
                    effect_id,
                    decision,
                });
                let attempt = &mut self.record.stages[position];
                if decision == ApprovalDecision::Approved {
                    attempt.status = StageStatus::Pending;
                } else {
                    attempt.status = StageStatus::Skipped;
                    attempt.error = Some("approval rejected".to_owned());
                    self.end(
                        RunStatus::Failed,
                        Some(format!("approval for stage {stage_id:?} was rejected")),
                    );
                }
            }
            Decision::Reconcile(action) => {
                self.record.reconciliations.push(ReconcileRecord {
                    stage_id: stage_id.clone(),
                    effect_id: effect_id.clone(),
                    action,
                });
                self.emit(TraceEvent::Reconciled {
                    stage_id: stage_id.clone(),
                    effect_id,
                    action,
                });
                if action == ReconcileAction::Retry {
                    self.record.stages[position].status = StageStatus::Pending;
                } else {
                    self.end(
                        RunStatus::Failed,
                        Some(format!(
                            "stage {stage_id:?} had an unknown outcome, and the run was aborted"
                        )),
                    );
                }
            }
        }
        self.commit()
    }

    fn end(&mut self, status: RunStatus, reason: Option<String>) {
        self.record.status = status;
        self.record.reason.clone_from(&reason);
        self.emit(TraceEvent::RunFinished { status, reason });
    }

    fn drive(&mut self) -> Result<(), FlowError> {
        if self.record.status.is_terminal() {
            return Ok(());
        }
        self.emit(TraceEvent::RunStarted {
            resumed: !self.record.stages.is_empty(),
            recorded_attempts: self.record.stages.len(),
            fencing_token: self.lease.fencing_token,
        });
        self.record.status = RunStatus::Running;
        self.record.reason = None;
        self.commit()?;

        match self.schedule()? {
            Step::Stop(status, reason) => self.end(status, reason),
            Step::Pause | Step::Continue => {}
        }
        self.commit()
    }

    fn is_ready(&self, index: usize) -> bool {
        self.settled[index].is_none()
            && self.flow.stages[index]
                .deps
                .iter()
                .all(|dependency| self.settled[*dependency].is_some())
    }

    fn schedule(&mut self) -> Result<Step, FlowError> {
        let flow = self.flow;
        for _ in 0..MAX_SCHEDULER_STEPS {
            if self.settled.iter().all(Option::is_some) {
                return Ok(self.conclusion());
            }
            let ready: Vec<usize> = (0..flow.stages.len())
                .filter(|index| self.is_ready(*index))
                .collect();
            let Some(&first) = ready.first() else {
                return Ok(Step::Stop(
                    RunStatus::Failed,
                    Some("no stage can run, so the stage graph is stuck".to_owned()),
                ));
            };
            let batch: Vec<usize> = match &flow.stages[first].source.parallel_group {
                Some(group) => {
                    let batch: Vec<usize> = ready
                        .iter()
                        .copied()
                        .filter(|index| {
                            flow.stages[*index].source.parallel_group.as_ref() == Some(group)
                        })
                        .collect();
                    self.note(TraceEvent::BatchStarted {
                        group: group.clone(),
                        stages: batch
                            .iter()
                            .map(|index| flow.stages[*index].id.clone())
                            .collect(),
                    });
                    batch
                }
                None => vec![first],
            };
            for index in batch {
                if !self.is_ready(index) {
                    continue;
                }
                match self.step(index)? {
                    Step::Continue => {}
                    other => return Ok(other),
                }
            }
        }
        Ok(Step::Stop(
            RunStatus::Failed,
            Some("the scheduler did not converge".to_owned()),
        ))
    }

    fn conclusion(&self) -> Step {
        let finalize = self.flow.finalize_index();
        if self.settled[finalize] == Some(StageStatus::Passed) && self.independent_green {
            Step::Stop(RunStatus::Succeeded, None)
        } else {
            Step::Stop(
                RunStatus::Failed,
                Some("evidence.finalize did not pass".to_owned()),
            )
        }
    }

    fn holds(&self, condition: &Condition) -> bool {
        let stage_was = |id: &str, status: StageStatus| {
            self.flow
                .index_of(id)
                .is_some_and(|index| self.last[index] == Some(status))
        };
        match condition {
            Condition::Always => true,
            Condition::VerificationPassed => {
                self.verdict == Verdict::Passed && self.independent_green
            }
            Condition::VerificationFailed => self.verdict == Verdict::Failed,
            Condition::RedMeaningful => self.red_verified,
            Condition::DiffNonEmpty => self.diff_non_empty,
            Condition::StagePassed(id) => stage_was(id, StageStatus::Passed),
            Condition::StageFailed(id) => stage_was(id, StageStatus::Failed),
        }
    }

    fn settle(&mut self, index: usize, status: StageStatus) {
        self.settled[index] = Some(status);
        self.last[index] = Some(status);
    }

    fn refuse(&mut self, stage_id: &str, claim: &str, reason: String) -> Step {
        self.note(TraceEvent::VerificationAuthority {
            stage_id: stage_id.to_owned(),
            claim: claim.to_owned(),
            accepted: false,
            reason: reason.clone(),
        });
        Step::Stop(RunStatus::Failed, Some(reason))
    }

    fn step(&mut self, index: usize) -> Result<Step, FlowError> {
        let flow = self.flow;
        let stage = &flow.stages[index];

        if !self.holds(&stage.when) {
            self.note(TraceEvent::StageSkipped {
                stage_id: stage.id.clone(),
                condition: stage.when.to_string(),
            });
            self.settle(index, StageStatus::Skipped);
            return Ok(Step::Continue);
        }
        if stage.kind == StageKind::EvidenceFinalize && !self.independent_green {
            return Ok(self.refuse(
                &stage.id,
                "finalize",
                "evidence.finalize needs GREEN from verification.independent, and there is none"
                    .to_owned(),
            ));
        }
        if stage.kind.is_mutating() && !self.red_verified {
            return Ok(self.refuse(
                &stage.id,
                "change_code",
                format!(
                    "stage {:?} changes code, and no meaningful RED was verified first",
                    stage.id
                ),
            ));
        }
        if let Some(unmet) = stage
            .requires
            .iter()
            .find(|condition| !self.holds(condition))
        {
            return Ok(Step::Stop(
                RunStatus::Failed,
                Some(format!(
                    "stage {:?} requires {unmet}, which does not hold",
                    stage.id
                )),
            ));
        }
        if self.dispatches[index] >= self.allowance[index] {
            self.note(TraceEvent::AttemptsExhausted {
                stage_id: stage.id.clone(),
                max_attempts: stage.max_attempts,
            });
            self.settle(index, StageStatus::Failed);
            let reason = format!(
                "stage {:?} used all of its {} attempts",
                stage.id, stage.max_attempts
            );
            return Ok(self.unhandled_failure(index, reason));
        }
        if let Some(reason) = self.budget_exceeded(index) {
            return Ok(Step::Stop(RunStatus::Escalated, Some(reason)));
        }
        let attempt = self.dispatches[index] + 1;
        self.dispatch(index, attempt)
    }

    fn budget_exceeded(&mut self, index: usize) -> Option<String> {
        let budgets = &self.flow.definition.budgets;
        let over_attempts = budgets
            .max_total_attempts
            .filter(|max| self.attempts + 1 > *max)
            .map(|max| format!("budget exhausted: max_total_attempts {max} reached"));
        let over_tokens = budgets
            .max_tokens
            .filter(|max| self.tokens >= *max)
            .map(|max| {
                format!(
                    "budget exhausted: {} tokens used of max_tokens {max}",
                    self.tokens
                )
            });
        let over_time = budgets
            .max_duration_s
            .filter(|max| self.elapsed >= *max)
            .map(|max| {
                format!(
                    "budget exhausted: {}s used of max_duration_s {max}",
                    self.elapsed
                )
            });
        let reason = over_attempts.or(over_tokens).or(over_time);
        self.note(TraceEvent::BudgetChecked {
            stage_id: self.flow.stages[index].id.clone(),
            attempts: self.attempts,
            max_total_attempts: budgets.max_total_attempts,
            tokens: self.tokens,
            max_tokens: budgets.max_tokens,
            elapsed_s: self.elapsed,
            max_duration_s: budgets.max_duration_s,
            within: reason.is_none(),
        });
        reason
    }

    fn dispatch(&mut self, index: usize, attempt: usize) -> Result<Step, FlowError> {
        let flow = self.flow;
        let stage = &flow.stages[index];
        let effect_id = StageRecord::effect_id(&self.record.run_id, &stage.id, attempt);

        if let Some(recorded) = self.record.stages.get(self.cursor).cloned() {
            if recorded.effect_id != effect_id {
                return Err(FlowError::History(format!(
                    "the engine reached {effect_id}, and the record has {} next",
                    recorded.effect_id
                )));
            }
            return match recorded.status {
                StageStatus::Passed | StageStatus::Failed => self.replay(index, &recorded),
                StageStatus::Running => {
                    self.record.stages[self.cursor].status = StageStatus::UnknownOutcome;
                    self.emit(TraceEvent::UnknownOutcome {
                        stage_id: stage.id.clone(),
                        effect_id,
                    });
                    Ok(self.pause_unknown(&stage.id))
                }
                StageStatus::UnknownOutcome => Ok(self.pause_unknown(&stage.id)),
                StageStatus::WaitingApproval => Ok(self.pause_approval(&stage.id)),
                StageStatus::Pending => {
                    let reconciling = self
                        .record
                        .reconciliations
                        .iter()
                        .any(|item| item.effect_id == effect_id);
                    self.execute(index, attempt, reconciling)
                }
                StageStatus::Skipped => Err(FlowError::History(format!(
                    "{effect_id} was rejected, so the run should have ended"
                ))),
            };
        }

        let status = if stage.needs_approval {
            StageStatus::WaitingApproval
        } else {
            StageStatus::Pending
        };
        self.record.stages.push(StageRecord {
            stage_id: stage.id.clone(),
            uses: stage.kind.uses().to_owned(),
            attempt,
            effect_id: effect_id.clone(),
            status,
            verdict_digest: None,
            tokens_used: 0,
            elapsed_s: 0,
            error: None,
            diff_sha256: None,
            outcome: None,
        });
        if stage.needs_approval {
            self.emit(TraceEvent::ApprovalRequested {
                stage_id: stage.id.clone(),
                effect_id,
            });
            return Ok(self.pause_approval(&stage.id));
        }
        self.execute(index, attempt, false)
    }

    fn pause_unknown(&mut self, stage_id: &str) -> Step {
        self.record.status = RunStatus::UnknownOutcome;
        self.record.reason = Some(format!(
            "stage {stage_id:?} was running when the process stopped. Retry or abort it"
        ));
        Step::Pause
    }

    fn pause_approval(&mut self, stage_id: &str) -> Step {
        self.record.status = RunStatus::WaitingApproval;
        self.record.reason = Some(format!("stage {stage_id:?} waits for approval"));
        Step::Pause
    }

    /// Reuse a recorded attempt. The executor is not called.
    fn replay(&mut self, index: usize, recorded: &StageRecord) -> Result<Step, FlowError> {
        let stage = &self.flow.stages[index];
        let judgement = judge(stage, recorded);
        if judgement.status != recorded.status {
            return Err(FlowError::History(format!(
                "{} was recorded as {:?}, and the pinned workflow judges it {:?}",
                recorded.effect_id, recorded.status, judgement.status
            )));
        }
        self.cursor += 1;
        self.emit(TraceEvent::StageReplayed {
            stage_id: recorded.stage_id.clone(),
            effect_id: recorded.effect_id.clone(),
            status: recorded.status,
        });
        self.quiet = true;
        let step = self.apply(index, recorded, &judgement);
        self.quiet = false;
        Ok(step)
    }

    /// Run the attempt at the cursor: persist `Running`, call the executor, persist the outcome.
    fn execute(
        &mut self,
        index: usize,
        attempt: usize,
        reconciling: bool,
    ) -> Result<Step, FlowError> {
        let flow = self.flow;
        let stage = &flow.stages[index];
        let position = self.cursor;

        let stage_timeout = stage
            .source
            .timeout_s
            .or(stage.source.request_timeout_s)
            .unwrap_or(0);
        let ttl = self
            .lease_ttl_s
            .max(stage_timeout.saturating_add(LEASE_MARGIN_S));
        self.lease = self.store.renew_lease(&self.lease, now_s(), ttl)?;

        self.record.stages[position].status = StageStatus::Running;
        self.record.status = RunStatus::Running;
        self.record.reason = None;
        let effect_id = self.record.stages[position].effect_id.clone();
        self.emit(TraceEvent::StageDispatched {
            stage_id: stage.id.clone(),
            uses: stage.kind.uses().to_owned(),
            effect_id: effect_id.clone(),
            attempt,
            reconciling,
        });
        self.commit()?;

        let request = StageRequest {
            run_id: &self.record.run_id,
            task_id: &self.record.task_id,
            stage_id: &stage.id,
            kind: stage.kind,
            stage: &stage.source,
            definition: &flow.definition,
            effect_id: &effect_id,
            attempt,
            model: flow.model_for(index),
            workflow_sha256: &self.record.pinned.workflow_sha256,
            criteria_sha256: &self.record.pinned.criteria_sha256,
            reconciling,
        };
        let started = Instant::now();
        let report = self.executor.execute(&request);
        let measured_s = started.elapsed().as_secs();

        let mut recorded = self.record.stages[position].clone();
        recorded.outcome = Some(report.outcome);
        recorded.tokens_used = report.tokens_used;
        recorded.elapsed_s = report.elapsed_s.max(measured_s);
        recorded.diff_sha256 = report.diff_sha256;
        let judgement = judge(stage, &recorded);
        recorded.status = judgement.status;
        recorded.verdict_digest.clone_from(&judgement.digest);
        recorded.error.clone_from(&judgement.error);
        self.record.stages[position] = recorded.clone();
        self.cursor = position + 1;

        self.emit(TraceEvent::StageCompleted {
            stage_id: stage.id.clone(),
            effect_id,
            status: recorded.status,
            tokens_used: recorded.tokens_used,
            elapsed_s: recorded.elapsed_s,
            error: recorded.error.clone(),
        });
        let step = self.apply(index, &recorded, &judgement);
        self.commit()?;
        Ok(step)
    }

    /// Update the run from one judged attempt and decide what happens next.
    fn apply(&mut self, index: usize, recorded: &StageRecord, judgement: &Judgement) -> Step {
        let flow = self.flow;
        let stage = &flow.stages[index];
        self.dispatches[index] = recorded.attempt;
        self.attempts += 1;
        self.tokens = self.tokens.saturating_add(recorded.tokens_used);
        self.elapsed = self.elapsed.saturating_add(recorded.elapsed_s);

        if judgement.violation {
            self.settle(index, StageStatus::Failed);
            let reason = judgement.error.clone().unwrap_or_default();
            return self.refuse(&stage.id, claim(recorded), reason);
        }

        let passed = judgement.status == StageStatus::Passed;
        match stage.kind {
            StageKind::VerificationIndependent => {
                if passed {
                    self.verdict = Verdict::Passed;
                    self.independent_green = true;
                    self.note(TraceEvent::VerificationAuthority {
                        stage_id: stage.id.clone(),
                        claim: "verified_green".to_owned(),
                        accepted: true,
                        reason: "verification.independent reported GREEN with a verdict digest"
                            .to_owned(),
                    });
                } else {
                    self.verdict = Verdict::Failed;
                    self.independent_green = false;
                    if recorded.outcome == Some(StageOutcome::Passed) {
                        self.note(TraceEvent::VerificationAuthority {
                            stage_id: stage.id.clone(),
                            claim: "verified_green".to_owned(),
                            accepted: false,
                            reason: judgement.error.clone().unwrap_or_default(),
                        });
                    }
                }
            }
            kind if kind.confirms_red() && passed => {
                self.red_verified = true;
                self.note(TraceEvent::VerificationAuthority {
                    stage_id: stage.id.clone(),
                    claim: "red_confirmed".to_owned(),
                    accepted: true,
                    reason: format!("{kind} confirmed a meaningful RED"),
                });
            }
            kind if kind.is_mutating() && passed => {
                if recorded.diff_sha256.is_some() {
                    self.diff_non_empty = true;
                }
                // The code changed, so an earlier GREEN no longer describes it.
                self.independent_green = false;
                self.verdict = Verdict::NotRun;
            }
            _ => {}
        }

        if judgement.escalate {
            self.settle(index, StageStatus::Failed);
            return Step::Stop(RunStatus::Escalated, judgement.error.clone());
        }
        if passed {
            self.settle(index, StageStatus::Passed);
            if let Some(target) = stage.retry_to {
                self.rewind(index, target);
            }
            return Step::Continue;
        }
        if stage.kind.is_verdict() {
            self.settle(index, StageStatus::Failed);
            return Step::Continue;
        }
        if self.dispatches[index] < self.allowance[index] {
            self.note(TraceEvent::StageRetried {
                stage_id: stage.id.clone(),
                failed_attempt: recorded.attempt,
                error: judgement.error.clone(),
            });
            return Step::Continue;
        }
        self.settle(index, StageStatus::Failed);
        let reason = format!(
            "stage {:?} failed: {}",
            stage.id,
            judgement.error.clone().unwrap_or_default()
        );
        self.unhandled_failure(index, reason)
    }

    /// Run `target` and everything after it again. Each of those stages gets a fresh set of
    /// attempts, except retry sources, so every loop ends.
    fn rewind(&mut self, source: usize, target: usize) {
        let flow = self.flow;
        self.note(TraceEvent::RetryLoop {
            from: flow.stages[source].id.clone(),
            to: flow.stages[target].id.clone(),
            iteration: self.dispatches[source],
        });
        let mut again = flow.descendants(target);
        again.push(target);
        for index in again {
            self.settled[index] = None;
            if index != source && !flow.is_retry_source(index) {
                self.allowance[index] = self.dispatches[index] + flow.stages[index].max_attempts;
            }
        }
    }

    fn unhandled_failure(&self, index: usize, reason: String) -> Step {
        if self.flow.handles_failure_of(index) {
            return Step::Continue;
        }
        match self.flow.stages[index].escalation {
            Escalation::Human => Step::Stop(RunStatus::Escalated, Some(reason)),
            Escalation::Fail => Step::Stop(RunStatus::Failed, Some(reason)),
        }
    }
}
