use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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

#[derive(Debug, Serialize)]
pub(super) struct Outcome {
    pub(super) changed: bool,
    claim: Option<Ticket>,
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
    let Some(index) = (0..tasks.len()).find(|i| can_claim(tasks, *i)) else {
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

fn validate_build(repo: &str, sha_value: &str) -> Result<()> {
    if sha(sha_value) && repo_name(repo) {
        Ok(())
    } else {
        Err("invalid repository or commit".into())
    }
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
            task.stage = Stage::ReworkReady;
            Ok(true)
        }
        Event::Claim { .. } => Err("claim should be dispatched separately".into()),
    }
}

/// Pure transition: state is an owned value, and no outside state is modified.
pub(super) fn step(mut tasks: Vec<Ticket>, request: &Request) -> Result<(Vec<Ticket>, Outcome)> {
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
    Ok((
        tasks,
        Outcome {
            changed,
            claim: claimed,
        },
    ))
}
