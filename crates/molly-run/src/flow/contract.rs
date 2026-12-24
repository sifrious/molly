//! Portable durable workflow contracts: plain JSON records for a pinned definition, a run,
//! one stage attempt, a lease and a trace event.
//!
//! Nothing here needs a server or another scheduler. The lease rules are pure functions on
//! [`LeaseContract`], so they are checked the same way wherever the records are stored.

use std::fmt;

use serde::{Deserialize, Serialize};

/// What a run is pinned to. It is written once, when the run is created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedDefinition {
    pub workflow_name: String,
    pub workflow_version: u32,
    pub workflow_sha256: String,
    pub policy_version: String,
    pub policy_sha256: String,
    /// The digest of the frozen acceptance criteria the run is judged against.
    pub criteria_sha256: String,
    /// The workflow file exactly as it was when the run was created.
    pub workflow_yaml: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Created,
    Running,
    WaitingApproval,
    Succeeded,
    Failed,
    /// A stage was running when the process stopped. A person decides with
    /// [`ReconcileAction`] whether to retry it or abort.
    UnknownOutcome,
    Escalated,
}

impl RunStatus {
    /// True when nothing more happens to the run.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            RunStatus::Succeeded | RunStatus::Failed | RunStatus::Escalated
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Pending,
    Running,
    WaitingApproval,
    Passed,
    Failed,
    Skipped,
    UnknownOutcome,
}

/// What a stage executor reports for one attempt. It is stored verbatim in the
/// [`StageRecord`], and the engine derives the stage status from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum StageOutcome {
    /// The stage did its work. From a model stage this is a self-report and proves nothing
    /// about the code.
    Passed,
    Failed {
        reason: String,
    },
    /// The tests fail on the frozen base for the reason the task describes. Accepted only
    /// from `tests.materialize` and `verification.red`.
    RedConfirmed {
        evidence_digest: String,
    },
    /// The independent verifier passed the candidate. Accepted only from
    /// `verification.independent`.
    VerifiedGreen {
        verdict_digest: String,
    },
    /// The stage asks a person to take over.
    Escalate {
        reason: String,
    },
}

/// One stage attempt. Its `effect_id` is unique within the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageRecord {
    pub stage_id: String,
    pub uses: String,
    pub attempt: usize,
    pub effect_id: String,
    pub status: StageStatus,
    pub verdict_digest: Option<String>,
    pub tokens_used: u64,
    pub elapsed_s: u64,
    pub error: Option<String>,
    /// The digest of the change a code-changing stage made.
    #[serde(default)]
    pub diff_sha256: Option<String>,
    /// The executor's report, once there is one.
    #[serde(default)]
    pub outcome: Option<StageOutcome>,
}

impl StageRecord {
    /// The deterministic id of one stage attempt. An executor can use it as an idempotency
    /// key.
    #[must_use]
    pub fn effect_id(run_id: &str, stage_id: &str, attempt: usize) -> String {
        format!("{run_id}:{stage_id}:attempt-{attempt}")
    }

    /// True when the attempt has an outcome that replay can reuse.
    #[must_use]
    pub const fn is_settled(&self) -> bool {
        matches!(
            self.status,
            StageStatus::Passed | StageStatus::Failed | StageStatus::Skipped
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approved,
    Rejected,
}

impl fmt::Display for ApprovalDecision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ApprovalDecision::Approved => "approved",
            ApprovalDecision::Rejected => "rejected",
        })
    }
}

/// What to do with an attempt whose outcome is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReconcileAction {
    /// Dispatch the same effect id again. The executor gets `reconciling: true` and can use
    /// the effect id to find out whether the first try took effect.
    Retry,
    /// End the run as failed. The attempt stays `UnknownOutcome`.
    Abort,
}

impl fmt::Display for ReconcileAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ReconcileAction::Retry => "retry",
            ReconcileAction::Abort => "abort",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRecord {
    pub stage_id: String,
    pub effect_id: String,
    pub decision: ApprovalDecision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileRecord {
    pub stage_id: String,
    pub effect_id: String,
    pub action: ReconcileAction,
}

/// One durable RED-to-GREEN task run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRunRecord {
    pub run_id: String,
    pub task_id: String,
    pub pinned: PinnedDefinition,
    pub status: RunStatus,
    pub red_verified: bool,
    pub independent_green: bool,
    pub total_tokens_used: u64,
    pub total_elapsed_s: u64,
    pub total_attempts: usize,
    /// Every stage attempt in dispatch order. Replay walks this list.
    pub stages: Vec<StageRecord>,
    #[serde(default)]
    pub approvals: Vec<ApprovalRecord>,
    #[serde(default)]
    pub reconciliations: Vec<ReconcileRecord>,
    /// Why the run ended or paused, in one sentence.
    #[serde(default)]
    pub reason: Option<String>,
}

impl WorkflowRunRecord {
    #[must_use]
    pub fn new(run_id: &str, task_id: &str, pinned: PinnedDefinition) -> Self {
        Self {
            run_id: run_id.to_owned(),
            task_id: task_id.to_owned(),
            pinned,
            status: RunStatus::Created,
            red_verified: false,
            independent_green: false,
            total_tokens_used: 0,
            total_elapsed_s: 0,
            total_attempts: 0,
            stages: Vec::new(),
            approvals: Vec::new(),
            reconciliations: Vec::new(),
            reason: None,
        }
    }

    /// The attempt with this effect id.
    #[must_use]
    pub fn attempt(&self, effect_id: &str) -> Option<&StageRecord> {
        self.stages
            .iter()
            .find(|record| record.effect_id == effect_id)
    }
}

/// Who may write a run, and until when. Each acquisition gets a higher `fencing_token`, and a
/// write that presents an older one is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseContract {
    pub lease_id: String,
    pub run_id: String,
    pub holder: String,
    pub acquired_at_s: u64,
    pub expires_at_s: u64,
    pub fencing_token: u64,
}

/// Why a lease was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseRejection {
    /// Another holder has a live lease.
    AlreadyLeased { holder: String, expires_at_s: u64 },
    /// The lease ran out before this write.
    Expired { expires_at_s: u64, now_s: u64 },
    /// A newer lease replaced this one.
    StaleFence { presented: u64, current: u64 },
    /// The run has no lease, or it is another run's lease.
    NotHeld,
    /// A lease must last at least one second.
    InvalidTtl,
}

impl fmt::Display for LeaseRejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LeaseRejection::AlreadyLeased {
                holder,
                expires_at_s,
            } => write!(
                formatter,
                "already_leased: {holder} holds the run until {expires_at_s}"
            ),
            LeaseRejection::Expired {
                expires_at_s,
                now_s,
            } => write!(
                formatter,
                "lease_expired: the lease ran out at {expires_at_s}, and it is {now_s}"
            ),
            LeaseRejection::StaleFence { presented, current } => write!(
                formatter,
                "stale_fence: fencing token {presented} was replaced by {current}"
            ),
            LeaseRejection::NotHeld => formatter.write_str("not_held: this run has no such lease"),
            LeaseRejection::InvalidTtl => {
                formatter.write_str("invalid_ttl: a lease lasts at least one second")
            }
        }
    }
}

impl LeaseContract {
    /// True while the lease authorizes writes.
    #[must_use]
    pub const fn is_live(&self, now_s: u64) -> bool {
        now_s < self.expires_at_s
    }

    /// Take the run's lease. A live lease of another holder refuses it. The same holder may
    /// take its own lease again after a restart, and gets a new fencing token.
    ///
    /// # Errors
    ///
    /// [`LeaseRejection::AlreadyLeased`] or [`LeaseRejection::InvalidTtl`].
    pub fn acquire(
        current: Option<&LeaseContract>,
        run_id: &str,
        holder: &str,
        now_s: u64,
        ttl_s: u64,
    ) -> Result<LeaseContract, LeaseRejection> {
        if ttl_s == 0 {
            return Err(LeaseRejection::InvalidTtl);
        }
        if let Some(current) = current {
            if current.is_live(now_s) && current.holder != holder {
                return Err(LeaseRejection::AlreadyLeased {
                    holder: current.holder.clone(),
                    expires_at_s: current.expires_at_s,
                });
            }
        }
        let fencing_token = current.map_or(1, |current| current.fencing_token + 1);
        Ok(LeaseContract {
            lease_id: format!("lease:{run_id}:{fencing_token}"),
            run_id: run_id.to_owned(),
            holder: holder.to_owned(),
            acquired_at_s: now_s,
            expires_at_s: now_s.saturating_add(ttl_s),
            fencing_token,
        })
    }

    /// Check that this lease still authorizes writes against the stored one.
    ///
    /// # Errors
    ///
    /// [`LeaseRejection::NotHeld`], [`LeaseRejection::StaleFence`] or
    /// [`LeaseRejection::Expired`].
    pub fn check_fence(
        &self,
        current: Option<&LeaseContract>,
        now_s: u64,
    ) -> Result<(), LeaseRejection> {
        let Some(current) = current else {
            return Err(LeaseRejection::NotHeld);
        };
        if current.run_id != self.run_id {
            return Err(LeaseRejection::NotHeld);
        }
        if current.fencing_token != self.fencing_token || current.lease_id != self.lease_id {
            return Err(LeaseRejection::StaleFence {
                presented: self.fencing_token,
                current: current.fencing_token,
            });
        }
        if !current.is_live(now_s) {
            return Err(LeaseRejection::Expired {
                expires_at_s: current.expires_at_s,
                now_s,
            });
        }
        Ok(())
    }

    /// Extend a live lease. The fencing token stays the same.
    ///
    /// # Errors
    ///
    /// The errors of [`LeaseContract::check_fence`], or [`LeaseRejection::InvalidTtl`].
    pub fn renew(
        &self,
        current: Option<&LeaseContract>,
        now_s: u64,
        ttl_s: u64,
    ) -> Result<LeaseContract, LeaseRejection> {
        if ttl_s == 0 {
            return Err(LeaseRejection::InvalidTtl);
        }
        self.check_fence(current, now_s)?;
        Ok(LeaseContract {
            expires_at_s: now_s.saturating_add(ttl_s),
            ..self.clone()
        })
    }

    /// End the lease now, so another holder can take the run at once.
    ///
    /// # Errors
    ///
    /// The errors of [`LeaseContract::check_fence`].
    pub fn release(
        &self,
        current: Option<&LeaseContract>,
        now_s: u64,
    ) -> Result<LeaseContract, LeaseRejection> {
        self.check_fence(current, now_s)?;
        Ok(LeaseContract {
            expires_at_s: now_s,
            ..self.clone()
        })
    }
}

/// One append-only line of `trace.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceLine {
    pub seq: u64,
    pub run_id: String,
    #[serde(flatten)]
    pub event: TraceEvent,
}

/// Something the engine decided or observed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum TraceEvent {
    RunCreated {
        workflow_name: String,
        workflow_sha256: String,
        policy_version: String,
        policy_sha256: String,
        criteria_sha256: String,
    },
    RunStarted {
        resumed: bool,
        recorded_attempts: usize,
        fencing_token: u64,
    },
    BatchStarted {
        group: String,
        stages: Vec<String>,
    },
    BudgetChecked {
        stage_id: String,
        attempts: usize,
        max_total_attempts: Option<usize>,
        tokens: u64,
        max_tokens: Option<u64>,
        elapsed_s: u64,
        max_duration_s: Option<u64>,
        within: bool,
    },
    StageDispatched {
        stage_id: String,
        uses: String,
        effect_id: String,
        attempt: usize,
        reconciling: bool,
    },
    StageCompleted {
        stage_id: String,
        effect_id: String,
        status: StageStatus,
        tokens_used: u64,
        elapsed_s: u64,
        error: Option<String>,
    },
    /// A recorded attempt was reused on resume instead of being executed again.
    StageReplayed {
        stage_id: String,
        effect_id: String,
        status: StageStatus,
    },
    StageSkipped {
        stage_id: String,
        condition: String,
    },
    StageRetried {
        stage_id: String,
        failed_attempt: usize,
        error: Option<String>,
    },
    RetryLoop {
        from: String,
        to: String,
        iteration: usize,
    },
    AttemptsExhausted {
        stage_id: String,
        max_attempts: usize,
    },
    ApprovalRequested {
        stage_id: String,
        effect_id: String,
    },
    ApprovalDecided {
        stage_id: String,
        effect_id: String,
        decision: ApprovalDecision,
    },
    /// The engine checked who may claim RED, GREEN, a change, or the right to finalize.
    VerificationAuthority {
        stage_id: String,
        claim: String,
        accepted: bool,
        reason: String,
    },
    UnknownOutcome {
        stage_id: String,
        effect_id: String,
    },
    Reconciled {
        stage_id: String,
        effect_id: String,
        action: ReconcileAction,
    },
    RunFinished {
        status: RunStatus,
        reason: Option<String>,
    },
}

/// Trace events in order, with views that tests and reports compare.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecutionTrace {
    pub events: Vec<TraceEvent>,
}

impl ExecutionTrace {
    /// The stage ids that were dispatched to the executor, in order.
    #[must_use]
    pub fn dispatched(&self) -> Vec<String> {
        self.events
            .iter()
            .filter_map(|event| match event {
                TraceEvent::StageDispatched { stage_id, .. } => Some(stage_id.clone()),
                _ => None,
            })
            .collect()
    }

    /// The effect ids that were dispatched to the executor, in order.
    #[must_use]
    pub fn dispatched_effects(&self) -> Vec<String> {
        self.events
            .iter()
            .filter_map(|event| match event {
                TraceEvent::StageDispatched { effect_id, .. } => Some(effect_id.clone()),
                _ => None,
            })
            .collect()
    }

    #[must_use]
    pub fn skipped(&self) -> Vec<String> {
        self.events
            .iter()
            .filter_map(|event| match event {
                TraceEvent::StageSkipped { stage_id, .. } => Some(stage_id.clone()),
                _ => None,
            })
            .collect()
    }

    /// The effect ids reused from the record instead of executed.
    #[must_use]
    pub fn replayed(&self) -> Vec<String> {
        self.events
            .iter()
            .filter_map(|event| match event {
                TraceEvent::StageReplayed { effect_id, .. } => Some(effect_id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Each parallel batch as its group and stage ids.
    #[must_use]
    pub fn batches(&self) -> Vec<(String, Vec<String>)> {
        self.events
            .iter()
            .filter_map(|event| match event {
                TraceEvent::BatchStarted { group, stages } => Some((group.clone(), stages.clone())),
                _ => None,
            })
            .collect()
    }

    #[must_use]
    pub fn retry_loops(&self) -> usize {
        self.events
            .iter()
            .filter(|event| matches!(event, TraceEvent::RetryLoop { .. }))
            .count()
    }

    /// True when an event matches `predicate`.
    pub fn any(&self, predicate: impl Fn(&TraceEvent) -> bool) -> bool {
        self.events.iter().any(predicate)
    }
}
