#[path = "maintenance.rs"]
mod maintenance;
use maintenance::{Pending, Plan, Window};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Spec {
    ticket: String,
    repo: String,
    writes: BTreeSet<String>,
    dependencies: BTreeSet<String>,
    required_checks: BTreeSet<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "stage")]
enum Stage {
    Ready,
    Building {
        worker: String,
    },
    AwaitingPush {
        sha: String,
    },
    ReviewHeld {
        sha: String,
        verifier_sha256: String,
        diff_sha256: String,
        review_sha256: String,
    },
    AwaitingCi {
        sha: String,
        passed: BTreeSet<String>,
    },
    NeedsBuildRework {
        reason: BuildFailure,
    },
    NeedsRework {
        sha: String,
        failed_check: String,
    },
    ReworkReady,
    Verified {
        sha: String,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Ticket {
    spec: Spec,
    attempt: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_evidence: Option<String>,
    #[serde(skip)]
    used_triage: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    maintenance_plan: Option<Plan>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    maintenance: BTreeMap<u32, Window>,
    #[serde(flatten)]
    stage: Stage,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum BuildFailure {
    PacketInvalid,
    RunFailed,
    EvidenceInvalid,
    ScopeRefused,
    CommitFailed,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
enum FailedStep {
    Ci { sha: String, check: String },
    Build { reason: BuildFailure },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum RetryClassification {
    Retryable,
}

const MAX_ATTEMPTS: u32 = 3;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    Enqueue {
        spec: Spec,
    },
    Claim {
        worker: String,
    },
    Built {
        ticket: String,
        worker: String,
        attempt: u32,
        repo: String,
        sha: String,
    },
    BuildFailed {
        ticket: String,
        worker: String,
        attempt: u32,
        repo: String,
        reason: BuildFailure,
    },
    ReviewHold {
        ticket: String,
        repo: String,
        attempt: u32,
        sha: String,
        verifier_sha256: String,
        diff_sha256: String,
        review_sha256: String,
    },
    ReviewSendBack {
        ticket: String,
        repo: String,
        attempt: u32,
        sha: String,
        verifier_sha256: String,
        diff_sha256: String,
        review_sha256: String,
        notes_sha256: String,
    },
    Pushed {
        ticket: String,
        attempt: u32,
        repo: String,
        sha: String,
    },
    Ci {
        ticket: String,
        attempt: u32,
        repo: String,
        sha: String,
        check: String,
        success: bool,
    },
    CiBatch {
        ticket: String,
        attempt: u32,
        repo: String,
        sha: String,
        checks: BTreeMap<String, bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        run_id: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        run_attempt: Option<u32>,
    },
    TriagedRetry {
        ticket: String,
        attempt: u32,
        repo: String,
        classification: RetryClassification,
        failure: FailedStep,
        evidence_sha256: String,
    },
    PlanMaintenance {
        ticket: String,
        plan: Plan,
    },
    Merged {
        ticket: String,
        attempt: u32,
        repo: String,
        verified_sha: String,
        merge_sha: String,
        at: u64,
        evidence_sha256: String,
    },
    MaintenanceVerification {
        ticket: String,
        attempt: u32,
        repo: String,
        merge_sha: String,
        at: u64,
        evidence_sha256: String,
        terminal_failure: bool,
    },
    MaintenanceFollowUp {
        ticket: String,
        attempt: u32,
        repo: String,
        merge_sha: String,
        at: u64,
        evidence_sha256: String,
    },
    MaintenanceSummary {
        ticket: String,
        attempt: u32,
        repo: String,
        merge_sha: String,
        at: u64,
        evidence_sha256: String,
    },
    MaintenanceStatus {
        ticket: String,
        attempt: Option<u32>,
        at: u64,
    },
    Retry {
        ticket: String,
        attempt: u32,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    event: Event,
    /// When a transition releases a slot, try to give that slot another eligible task now.
    next_worker: Option<String>,
}

impl Request {
    pub(super) fn is_private_review_hold(&self) -> bool {
        matches!(self.event, Event::ReviewHold { .. })
    }

    pub(super) fn private_review_hold(hold: ReviewHoldReceipt) -> Self {
        Self {
            event: Event::ReviewHold {
                ticket: hold.ticket,
                repo: hold.repo,
                attempt: hold.attempt,
                sha: hold.sha,
                verifier_sha256: hold.verifier_sha256,
                diff_sha256: hold.diff_sha256,
                review_sha256: hold.review_sha256,
            },
            next_worker: None,
        }
    }

    pub(super) fn is_private_review_send_back(&self) -> bool {
        matches!(self.event, Event::ReviewSendBack { .. })
    }

    pub(super) fn private_review_send_back(receipt: ReviewSendBackReceipt) -> Self {
        Self {
            event: Event::ReviewSendBack {
                ticket: receipt.ticket,
                repo: receipt.repo,
                attempt: receipt.attempt,
                sha: receipt.sha,
                verifier_sha256: receipt.verifier_sha256,
                diff_sha256: receipt.diff_sha256,
                review_sha256: receipt.review_sha256,
                notes_sha256: receipt.notes_sha256,
            },
            next_worker: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReviewHoldReceipt {
    pub(super) schema: String,
    ticket: String,
    repo: String,
    attempt: u32,
    sha: String,
    verifier_sha256: String,
    diff_sha256: String,
    review_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReviewSendBackReceipt {
    pub(super) schema: String,
    ticket: String,
    repo: String,
    attempt: u32,
    sha: String,
    verifier_sha256: String,
    diff_sha256: String,
    review_sha256: String,
    notes_sha256: String,
}

#[derive(Debug, Serialize)]
pub(super) struct Outcome {
    pub(super) changed: bool,
    claim: Option<Ticket>,
    #[serde(skip_serializing_if = "Option::is_none")]
    maintenance: Option<Window>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending: Option<Pending>,
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && value != "."
        && value != ".."
}

fn repo_name(value: &str) -> bool {
    let Some((owner, repo)) = value.split_once('/') else {
        return false;
    };
    identifier(owner) && identifier(repo) && value == value.to_ascii_lowercase()
}

fn sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_spec(spec: &Spec) -> bool {
    identifier(&spec.ticket)
        && repo_name(&spec.repo)
        && !spec.writes.is_empty()
        && spec
            .writes
            .iter()
            .all(|p| p.len() <= 240 && p.split('/').all(identifier))
        && !spec.dependencies.contains(&spec.ticket)
        && spec.dependencies.iter().all(|d| identifier(d))
        && !spec.required_checks.is_empty()
        && spec
            .required_checks
            .iter()
            .all(|c| !c.trim().is_empty() && c.len() <= 128 && !c.chars().any(char::is_control))
}

fn overlapping(a: &str, b: &str) -> bool {
    let a = a.to_ascii_lowercase();
    let b = b.to_ascii_lowercase();
    a == b
        || a.strip_prefix(&b).is_some_and(|rest| rest.starts_with('/'))
        || b.strip_prefix(&a).is_some_and(|rest| rest.starts_with('/'))
}

fn can_claim(tasks: &[Ticket], index: usize) -> bool {
    let task = &tasks[index];
    matches!(task.stage, Stage::Ready | Stage::ReworkReady)
        && task.spec.dependencies.iter().all(|id| {
            tasks
                .iter()
                .any(|d| d.spec.ticket == *id && matches!(d.stage, Stage::Verified { .. }))
        })
        && !tasks.iter().enumerate().any(|(i, pending)| {
            i != index
                && pending.spec.repo == task.spec.repo
                && matches!(
                    pending.stage,
                    Stage::Building { .. }
                        | Stage::AwaitingPush { .. }
                        | Stage::ReviewHeld { .. }
                        | Stage::AwaitingCi { .. }
                        | Stage::NeedsBuildRework { .. }
                        | Stage::NeedsRework { .. }
                        | Stage::ReworkReady
                )
                && pending.spec.writes.iter().any(|left| {
                    task.spec
                        .writes
                        .iter()
                        .any(|right| overlapping(left, right))
                })
        })
}

fn assigned<'a>(tasks: &'a [Ticket], worker: &str) -> Option<&'a Ticket> {
    tasks
        .iter()
        .find(|t| matches!(&t.stage, Stage::Building {worker: owner} if owner == worker))
}

fn claim(tasks: &mut [Ticket], worker: &str) -> Result<Option<Ticket>> {
    if !identifier(worker) {
        return Err("invalid worker identifier".into());
    }
    if assigned(tasks, worker).is_some() {
        return Ok(None);
    }
    let eligible = || (0..tasks.len()).filter(|i| can_claim(tasks, *i));
    let Some(index) = eligible()
        .find(|i| {
            matches!(tasks[*i].stage, Stage::ReworkReady) && tasks[*i].retry_evidence.is_some()
        })
        .or_else(|| eligible().next())
    else {
        return Ok(None);
    };
    let task = &mut tasks[index];
    task.attempt = task
        .attempt
        .checked_add(1)
        .ok_or("attempt counter exhausted")?;
    task.stage = Stage::Building {
        worker: worker.to_owned(),
    };
    Ok(Some(task.clone()))
}

fn enqueue(tasks: &mut Vec<Ticket>, spec: &Spec) -> Result<bool> {
    if !valid_spec(spec) {
        return Err("invalid pipeline task specification".into());
    }
    if let Some(existing) = tasks.iter().find(|t| t.spec.ticket == spec.ticket) {
        return if existing.spec == *spec {
            Ok(false)
        } else {
            Err("ticket scope is already pinned".into())
        };
    }
    tasks.push(Ticket {
        spec: spec.clone(),
        attempt: 0,
        retry_evidence: None,
        used_triage: BTreeSet::new(),
        maintenance_plan: None,
        maintenance: BTreeMap::new(),
        stage: Stage::Ready,
    });
    Ok(true)
}

fn bind(task: &mut Ticket, worker: &str, attempt: u32, repo: &str, commit: &str) -> bool {
    if task.attempt != attempt
        || task.spec.repo != repo
        || !matches!(&task.stage, Stage::Building {worker: owner} if owner == worker)
    {
        return false;
    }
    task.stage = Stage::AwaitingPush {
        sha: commit.to_owned(),
    };
    true
}

fn pushed(task: &mut Ticket, attempt: u32, repo: &str, commit: &str) -> bool {
    if task.attempt != attempt
        || task.spec.repo != repo
        || !matches!(&task.stage, Stage::AwaitingPush {sha} if sha == commit)
    {
        return false;
    }
    task.stage = Stage::AwaitingCi {
        sha: commit.to_owned(),
        passed: BTreeSet::new(),
    };
    true
}

fn checked(
    task: &mut Ticket,
    attempt: u32,
    repo: &str,
    commit: &str,
    check: &str,
    success: bool,
) -> bool {
    let Stage::AwaitingCi {
        sha: expected,
        passed,
    } = &mut task.stage
    else {
        return false;
    };
    if expected != commit
        || task.attempt != attempt
        || task.spec.repo != repo
        || !task.spec.required_checks.contains(check)
        || passed.contains(check)
    {
        return false;
    }
    if !success {
        task.stage = Stage::NeedsRework {
            sha: commit.to_owned(),
            failed_check: check.to_owned(),
        };
    } else {
        passed.insert(check.to_owned());
        if *passed == task.spec.required_checks {
            task.stage = Stage::Verified {
                sha: commit.to_owned(),
            };
        }
    }
    true
}

fn validate_digest(digest: &str) -> Result<()> {
    if digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Ok(());
    }
    Err("invalid evidence digest".into())
}

fn validate_build(repo: &str, sha_value: &str) -> Result<()> {
    if sha(sha_value) && repo_name(repo) {
        Ok(())
    } else {
        Err("invalid repository or commit".into())
    }
}

fn triaged_retry(
    task: &mut Ticket,
    attempt: u32,
    repo: &str,
    failure: &FailedStep,
    evidence: &str,
) -> bool {
    let current = match (&task.stage, failure) {
        (
            Stage::NeedsBuildRework {
                reason: BuildFailure::RunFailed,
            },
            FailedStep::Build {
                reason: BuildFailure::RunFailed,
            },
        ) => true,
        (
            Stage::NeedsRework { sha, failed_check },
            FailedStep::Ci {
                sha: expected,
                check,
            },
        ) => sha == expected && failed_check == check,
        _ => false,
    };
    if !current
        || task.attempt != attempt
        || task.spec.repo != repo
        || attempt >= MAX_ATTEMPTS
        || !task.used_triage.insert(evidence.to_owned())
    {
        return false;
    }
    task.retry_evidence = Some(evidence.to_owned());
    task.stage = Stage::ReworkReady;
    true
}

fn report_ci_batch(
    task: &mut Ticket,
    attempt: u32,
    repo: &str,
    sha: &str,
    checks: &BTreeMap<String, bool>,
) -> bool {
    if task.spec.repo != repo
        || task.attempt != attempt
        || !matches!(&task.stage, Stage::AwaitingCi { sha: expected, .. } if expected == sha)
        || !checks.keys().eq(task.spec.required_checks.iter())
    {
        return false;
    }
    task.stage = match checks.iter().find(|(_, succeeded)| !*succeeded) {
        Some((failed_check, _)) => Stage::NeedsRework {
            sha: sha.to_owned(),
            failed_check: failed_check.clone(),
        },
        None => Stage::Verified {
            sha: sha.to_owned(),
        },
    };
    true
}

fn transition(tasks: &mut Vec<Ticket>, event: &Event) -> Result<bool> {
    match event {
        Event::Enqueue { spec } => enqueue(tasks, spec),
        Event::Built {
            ticket,
            worker,
            attempt,
            repo,
            sha,
        } => {
            validate_build(repo, sha)?;
            Ok(tasks
                .iter_mut()
                .find(|t| t.spec.ticket == *ticket)
                .is_some_and(|t| bind(t, worker, *attempt, repo, sha)))
        }
        Event::BuildFailed {
            ticket,
            worker,
            attempt,
            repo,
            reason,
        } => {
            if !repo_name(repo) {
                return Err("invalid build repository".into());
            }
            let Some(task) = tasks.iter_mut().find(|t| t.spec.ticket == *ticket) else {
                return Ok(false);
            };
            if task.attempt != *attempt
                || task.spec.repo != *repo
                || !matches!(&task.stage, Stage::Building {worker: owner} if owner == worker)
            {
                return Ok(false);
            }
            task.stage = Stage::NeedsBuildRework {
                reason: reason.clone(),
            };
            Ok(true)
        }
        Event::ReviewHold {
            ticket,
            repo,
            attempt,
            sha,
            verifier_sha256,
            diff_sha256,
            review_sha256,
        } => {
            validate_build(repo, sha)?;
            validate_digest(verifier_sha256)?;
            validate_digest(diff_sha256)?;
            validate_digest(review_sha256)?;
            let Some(task) = tasks.iter_mut().find(|t| t.spec.ticket == *ticket) else {
                return Ok(false);
            };
            if task.attempt != *attempt
                || task.spec.repo != *repo
                || !matches!(&task.stage, Stage::AwaitingPush { sha: current } if current == sha)
            {
                return Ok(false);
            }
            task.stage = Stage::ReviewHeld {
                sha: sha.clone(),
                verifier_sha256: verifier_sha256.clone(),
                diff_sha256: diff_sha256.clone(),
                review_sha256: review_sha256.clone(),
            };
            Ok(true)
        }
        Event::ReviewSendBack {
            ticket,
            repo,
            attempt,
            sha,
            verifier_sha256,
            diff_sha256,
            review_sha256,
            notes_sha256,
        } => {
            validate_build(repo, sha)?;
            validate_digest(verifier_sha256)?;
            validate_digest(diff_sha256)?;
            validate_digest(review_sha256)?;
            validate_digest(notes_sha256)?;
            let Some(task) = tasks.iter_mut().find(|t| t.spec.ticket == *ticket) else {
                return Ok(false);
            };
            let held = Stage::ReviewHeld {
                sha: sha.clone(),
                verifier_sha256: verifier_sha256.clone(),
                diff_sha256: diff_sha256.clone(),
                review_sha256: review_sha256.clone(),
            };
            // The notes digest is spent once per ticket, so a replayed receipt
            // cannot send a later held candidate back.
            if task.stage != held
                || task.attempt != *attempt
                || task.spec.repo != *repo
                || task.attempt >= MAX_ATTEMPTS
                || !task.used_triage.insert(notes_sha256.clone())
            {
                return Ok(false);
            }
            task.retry_evidence = Some(notes_sha256.clone());
            task.stage = Stage::ReworkReady;
            Ok(true)
        }
        Event::Pushed {
            ticket,
            attempt,
            repo,
            sha,
        } => {
            validate_build(repo, sha)?;
            Ok(tasks
                .iter_mut()
                .find(|t| t.spec.ticket == *ticket)
                .is_some_and(|t| pushed(t, *attempt, repo, sha)))
        }
        Event::Ci {
            ticket,
            attempt,
            repo,
            sha,
            check,
            success,
        } => {
            validate_build(repo, sha)?;
            Ok(tasks
                .iter_mut()
                .find(|t| t.spec.ticket == *ticket)
                .is_some_and(|t| checked(t, *attempt, repo, sha, check, *success)))
        }
        Event::CiBatch {
            ticket,
            attempt,
            repo,
            sha,
            checks,
            run_id,
            run_attempt,
        } => {
            validate_build(repo, sha)?;
            if !matches!((run_id, run_attempt), (None, None) | (Some(1..), Some(1..))) {
                return Err("CI run id and attempt must be positive and supplied together".into());
            }
            Ok(tasks
                .iter_mut()
                .find(|t| t.spec.ticket == *ticket)
                .is_some_and(|t| report_ci_batch(t, *attempt, repo, sha, checks)))
        }
        Event::TriagedRetry {
            ticket,
            attempt,
            repo,
            classification: RetryClassification::Retryable,
            failure,
            evidence_sha256,
        } => {
            if !repo_name(repo)
                || evidence_sha256.len() != 64
                || !evidence_sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err("invalid triage repository or evidence digest".into());
            }
            Ok(tasks
                .iter_mut()
                .find(|t| t.spec.ticket == *ticket)
                .is_some_and(|t| triaged_retry(t, *attempt, repo, failure, evidence_sha256)))
        }
        Event::PlanMaintenance { ticket, plan } => {
            if !plan.valid() {
                return Err("invalid maintenance duration or cadence".into());
            }
            let Some(task) = tasks.iter_mut().find(|t| t.spec.ticket == *ticket) else {
                return Ok(false);
            };
            if task.maintenance_plan.is_some() {
                return Ok(false);
            }
            task.maintenance_plan = Some(plan.clone());
            Ok(true)
        }
        Event::Merged {
            ticket,
            attempt,
            repo,
            verified_sha,
            merge_sha,
            at,
            evidence_sha256,
        } => {
            validate_build(repo, verified_sha)?;
            validate_build(repo, merge_sha)?;
            validate_digest(evidence_sha256)?;
            let Some(task) = tasks.iter_mut().find(|t| t.spec.ticket == *ticket) else {
                return Ok(false);
            };
            if task.attempt != *attempt
                || task.spec.repo != *repo
                || !matches!(&task.stage, Stage::Verified {sha} if sha == verified_sha)
                || task.maintenance.contains_key(attempt)
                || task
                    .maintenance
                    .values()
                    .any(|w| w.started_at > *at || w.evidence.contains(evidence_sha256))
            {
                return Ok(false);
            }
            let Some(plan) = &task.maintenance_plan else {
                return Ok(false);
            };
            task.maintenance.insert(
                *attempt,
                Window::new(
                    *attempt,
                    merge_sha.clone(),
                    evidence_sha256.clone(),
                    *at,
                    plan,
                )
                .ok_or("maintenance window time overflow")?,
            );
            Ok(true)
        }
        Event::MaintenanceVerification {
            ticket,
            attempt,
            repo,
            merge_sha,
            at,
            evidence_sha256,
            ..
        }
        | Event::MaintenanceFollowUp {
            ticket,
            attempt,
            repo,
            merge_sha,
            at,
            evidence_sha256,
        }
        | Event::MaintenanceSummary {
            ticket,
            attempt,
            repo,
            merge_sha,
            at,
            evidence_sha256,
        } => {
            validate_build(repo, merge_sha)?;
            validate_digest(evidence_sha256)?;
            let Some(task) = tasks
                .iter_mut()
                .find(|t| t.spec.ticket == *ticket && t.spec.repo == *repo)
            else {
                return Ok(false);
            };
            let (Some(window), Some(plan)) =
                (task.maintenance.get_mut(attempt), &task.maintenance_plan)
            else {
                return Ok(false);
            };
            if window.attempt != *attempt
                || window.merge_sha != *merge_sha
                || window.summary.is_some()
                || window.evidence.contains(evidence_sha256)
            {
                return Ok(false);
            }
            match event {
                Event::MaintenanceVerification {
                    terminal_failure, ..
                } if window.active(*at) => {
                    window.last_verification = Some(evidence_sha256.clone());
                    window.next_check_at = at
                        .saturating_add(plan.check_every_seconds)
                        .min(window.ends_at);
                    if *terminal_failure && window.terminal_failure.is_none() {
                        window.terminal_failure = Some(evidence_sha256.clone());
                        if task.attempt == *attempt {
                            if let Stage::Verified { sha } = &task.stage {
                                task.stage = Stage::NeedsRework {
                                    sha: sha.clone(),
                                    failed_check: "maintenance".into(),
                                };
                            }
                        }
                    }
                }
                Event::MaintenanceFollowUp { .. }
                    if window.active(*at) && window.last_verification.is_some() =>
                {
                    window.last_follow_up = Some(evidence_sha256.clone());
                }
                Event::MaintenanceSummary { .. } if *at >= window.ends_at => {
                    window.summary = Some(evidence_sha256.clone());
                }
                _ => return Ok(false),
            }
            window.last_at = *at;
            window.evidence.insert(evidence_sha256.clone());
            Ok(true)
        }
        Event::MaintenanceStatus { .. } => Ok(false),
        Event::Retry { ticket, attempt } => {
            let Some(task) = tasks.iter_mut().find(|t| t.spec.ticket == *ticket) else {
                return Ok(false);
            };
            if task.attempt != *attempt
                || !matches!(
                    task.stage,
                    Stage::NeedsRework { .. } | Stage::NeedsBuildRework { .. }
                )
            {
                return Ok(false);
            }
            task.retry_evidence = None;
            task.stage = Stage::ReworkReady;
            Ok(true)
        }
        Event::Claim { .. } => Err("claim should be dispatched separately".into()),
    }
}

/// Pure transition: state is an owned value, and no outside state is modified.
pub(super) fn step(mut tasks: Vec<Ticket>, request: &Request) -> Result<(Vec<Ticket>, Outcome)> {
    if (request.is_private_review_hold() || request.is_private_review_send_back())
        && request.next_worker.is_some()
    {
        return Err("private review receipts cannot delegate work".into());
    }
    let (changed, claimed) = match &request.event {
        Event::Claim { worker } => {
            // Same identity can recover the already committed lease after losing the response.
            if let Some(existing) = assigned(&tasks, worker) {
                let claim = Some(existing.clone());
                return Ok((
                    tasks,
                    Outcome {
                        changed: false,
                        claim,
                        maintenance: None,
                        pending: None,
                    },
                ));
            }
            let claimed = claim(&mut tasks, worker)?;
            (claimed.is_some(), claimed)
        }
        event => {
            let changed = transition(&mut tasks, event)?;
            let claimed = match &request.next_worker {
                Some(worker) if changed => claim(&mut tasks, worker)?,
                _ => None,
            };
            (changed, claimed)
        }
    };
    let (maintenance, pending) = match &request.event {
        Event::MaintenanceStatus {
            ticket,
            attempt,
            at,
        } => {
            let window = tasks
                .iter()
                .find(|t| t.spec.ticket == *ticket)
                .and_then(|t| match attempt {
                    Some(attempt) => t.maintenance.get(attempt),
                    None => t.maintenance.last_key_value().map(|(_, window)| window),
                })
                .cloned();
            let pending = window.as_ref().and_then(|w| {
                if w.summary.is_some() || *at < w.last_at {
                    None
                } else if *at >= w.ends_at {
                    Some(Pending::RecordSummary {
                        not_before: w.ends_at,
                    })
                } else if w.next_check_at < w.ends_at {
                    Some(Pending::Verify {
                        due_at: w.next_check_at,
                        before: w.ends_at,
                    })
                } else {
                    None
                }
            });
            (window, pending)
        }
        _ => (None, None),
    };
    Ok((
        tasks,
        Outcome {
            changed,
            claim: claimed,
            maintenance,
            pending,
        },
    ))
}
