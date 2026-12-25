//! Attempt budgets and the named stop (exit code 5).
//!
//! A task may have three attempts in all, across runs, and three failures with the same
//! fingerprint. Past either, the run stops before it sends the request, with a reason from
//! `contracts/wave0/exit-codes.json`. The rules are `src/Contracts/AttemptRefusal.php`
//! (`of`: the task limit first, then the failure budget) and
//! `src/Models/Task.php` `repeatedFailure` (how often the latest failure has happened).
//!
//! Nothing is stored for this. What earlier runs of the task used is worked out from their
//! journals, as [`Prior::from_state`] does, so a run that was killed and never resumed still
//! counts. [`Budget::refuse`] is pure, so [`crate::next::next_with`] stays a function of its
//! arguments.
//!
//! Draft PR #225 (MME-9707) is about PHP's seam verification steps, which Rust does not
//! have: in Rust every attempt is one model request and its one verification, so an attempt
//! is counted once whatever it verifies.

pub mod fingerprint;
pub mod report;

use std::path::Path;

use serde_json::{Value, json};

use crate::command::Command;
use crate::journal;
pub use fingerprint::Fingerprint;

/// The limits of PHP's `molly.max_attempts` and `molly.repair.per_failure` are 1 to 10; the
/// default for both is 3 (`config/molly.php`).
pub const DEFAULT_LIMIT: usize = 3;
pub const MAX_LIMIT: usize = 10;

/// The `error_kind` of a request whose provider was stopped by a signal while it worked.
pub(crate) const INTERRUPTED: &str = "interrupted";

/// Why a run stopped. The strings are `stop_reason` in `run-result.schema.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    TaskAttemptsExhausted,
    FingerprintAttemptsExhausted,
    EscalationExhausted,
    TokenCapReached,
    UsageWindowExhausted,
    MeteredNotAllowed,
    RouteRefused,
}

impl Reason {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::TaskAttemptsExhausted => "task_attempts_exhausted",
            Reason::FingerprintAttemptsExhausted => "fingerprint_attempts_exhausted",
            Reason::EscalationExhausted => "escalation_exhausted",
            Reason::TokenCapReached => "token_cap_reached",
            Reason::UsageWindowExhausted => "usage_window_exhausted",
            Reason::MeteredNotAllowed => "metered_not_allowed",
            Reason::RouteRefused => "route_refused",
        }
    }
}

/// A stop: the reason, what a person reads, and the fingerprint when one is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    pub reason: Reason,
    pub detail: String,
    pub fingerprint: Option<Fingerprint>,
}

impl Stop {
    /// The `stop` object of `run-result.v1`.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut stop = json!({"reason": self.reason.as_str(), "detail": self.detail});
        if let Some(fingerprint) = &self.fingerprint {
            stop["fingerprint"] = fingerprint.to_value();
        }
        stop
    }

    /// The verdict of a run that stopped: `NOT_RUN`, the stop, and the blocker
    /// `budget_stop:<reason>` that every reader of blockers sees. The run summary carries
    /// the stop and the process exits with code 5.
    #[must_use]
    pub fn to_verdict(&self) -> Value {
        json!({
            "outcome": "NOT_RUN",
            "blockers": [format!("budget_stop:{}", self.reason.as_str())],
            "stop": self.to_value(),
        })
    }
}

/// The `stop` of a concluded run's verdict or summary, when it stopped on a budget.
#[must_use]
pub fn stop_of(document: &Value) -> Option<&Value> {
    let stop = document.get("stop")?;
    (stop["reason"].is_string() && stop["detail"].is_string()).then_some(stop)
}

/// The two limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub attempts_per_task: usize,
    pub attempts_per_fingerprint: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            attempts_per_task: DEFAULT_LIMIT,
            attempts_per_fingerprint: DEFAULT_LIMIT,
        }
    }
}

impl Limits {
    /// No limit: what [`crate::next::next`] uses, so the per-run limit of the workflow
    /// alone decides.
    #[must_use]
    pub fn none() -> Self {
        Self {
            attempts_per_task: usize::MAX,
            attempts_per_fingerprint: usize::MAX,
        }
    }

    /// Limits from settings, refused unless each is from 1 to 10, as PHP refuses
    /// (`ATTEMPT_LIMIT_INVALID`, `REPAIR_BUDGET_INVALID`).
    ///
    /// # Errors
    ///
    /// The name of the limit that is out of range.
    pub fn checked(
        attempts_per_task: usize,
        attempts_per_fingerprint: usize,
    ) -> Result<Self, &'static str> {
        let valid = |limit: usize| (1..=MAX_LIMIT).contains(&limit);
        if !valid(attempts_per_task) {
            return Err("attempts_per_task");
        }
        if !valid(attempts_per_fingerprint) {
            return Err("attempts_per_fingerprint");
        }
        Ok(Self {
            attempts_per_task,
            attempts_per_fingerprint,
        })
    }
}

/// One earlier attempt, as `route.schema.json` `attempt.previous` holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Previous {
    /// Counted across the runs of the task, from 1, in the order they were sent.
    pub attempt: usize,
    pub run_id: String,
    /// `local`, `haiku`, `sonnet` or `opus`: the `tier` the request's inputs name, `local`
    /// when they name none (Ollama is the only provider that records no tier yet).
    pub tier: String,
    /// `PASS`, `FAIL`, `REVIEW_REQUIRED` or `NOT_RUN`: the verdict of its verification, and
    /// `NOT_RUN` when it had none.
    pub outcome: String,
    /// The fingerprint of a failed verification.
    pub fingerprint: Option<Fingerprint>,
}

impl Previous {
    #[must_use]
    pub fn to_value(&self) -> Value {
        json!({
            "attempt": self.attempt,
            "run_id": self.run_id,
            "tier": self.tier,
            "outcome": self.outcome,
            "fingerprint": self.fingerprint.as_ref().map(Fingerprint::to_value),
        })
    }
}

/// The `attempt` object of `route.schema.json`: this attempt's number across runs, and
/// every attempt before it. R2's `molly-route` reads it (`--history`).
#[derive(Debug, Clone, PartialEq)]
pub struct Attempts {
    pub number: usize,
    pub previous: Vec<Previous>,
}

impl Attempts {
    #[must_use]
    pub fn to_value(&self) -> Value {
        json!({
            "number": self.number,
            "previous": self.previous.iter().map(Previous::to_value).collect::<Vec<_>>(),
        })
    }
}

/// What names a task for its budget: the task id, the repository (and revision) it works
/// on, and the hand-off id when the run came from a hand-off. A task id is assigned by
/// Merry, never by a model, so a model cannot pick an id to start a fresh budget; the
/// repository and revision keep one id used on two repositories apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskKey {
    pub id: String,
    /// The repository's real path when the key was made from a task file
    /// ([`TaskKey::of_task_at`]), so `repo`, `./repo` and a link to it are one task.
    pub repo: String,
    pub revision: Option<String>,
    pub handoff_id: Option<String>,
    /// `repo` as the task file writes it, for runs from before the journal named its task:
    /// their frozen task.json has only this.
    pub given_repo: String,
}

impl TaskKey {
    /// The key with `repo` as the task writes it.
    #[must_use]
    pub fn of_task(task: &crate::Task, handoff_id: Option<&str>) -> Self {
        Self {
            id: task.id.clone(),
            repo: task.repo.clone(),
            revision: task.revision.clone(),
            handoff_id: handoff_id.map(str::to_owned),
            given_repo: task.repo.clone(),
        }
    }

    /// The key of the task in `task_file`: its repository resolved against the task file's
    /// folder, with every link and `..` resolved. A repository that is not there keeps the
    /// joined path.
    #[must_use]
    pub fn of_task_at(task: &crate::Task, task_file: &Path, handoff_id: Option<&str>) -> Self {
        let joined = task_file
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(&task.repo);
        let real = std::fs::canonicalize(&joined).unwrap_or(joined);
        Self {
            repo: real.to_string_lossy().into_owned(),
            ..Self::of_task(task, handoff_id)
        }
    }

    /// The same task: id, repository and revision.
    #[must_use]
    pub fn same_task(&self, other: &Self) -> bool {
        self.id == other.id && self.repo == other.repo && self.revision == other.revision
    }

    /// A frozen task.json of a run from before `task_key` names this task: compared with the
    /// repository as the task writes it.
    fn named_by_old_task_json(&self, found: &Self) -> bool {
        self.id == found.id
            && self.given_repo == found.given_repo
            && self.revision == found.revision
    }

    /// The digest that names this task's lease and ledger binding.
    #[must_use]
    pub fn digest(&self) -> String {
        molly_verify::sha256_hex(
            format!(
                "{}\0{}\0{}",
                self.id,
                self.repo,
                self.revision.as_deref().unwrap_or_default()
            )
            .as_bytes(),
        )
    }

    /// The `task_key` of a run's `started` entry: id, repository and revision.
    #[must_use]
    pub fn to_value(&self) -> Value {
        json!({"id": self.id, "repo": self.repo, "revision": self.revision})
    }

    /// From the frozen `task.json`, which has no hand-off id.
    fn from_task_json(dir: &Path) -> Option<Self> {
        let task: Value =
            serde_json::from_slice(&std::fs::read(dir.join("task.json")).ok()?).ok()?;
        let repo = task["repo"].as_str()?.to_owned();
        Some(Self {
            id: task["id"].as_str()?.to_owned(),
            repo: repo.clone(),
            revision: task["revision"].as_str().map(str::to_owned),
            handoff_id: None,
            given_repo: repo,
        })
    }
}

/// What earlier runs of the same task used.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Prior {
    /// Model requests sent, whatever became of them, except one that failed in transport
    /// with no response (nothing came back, and nothing was spent).
    pub attempts: usize,
    /// The fingerprint of every failed verification, oldest first.
    pub failures: Vec<Fingerprint>,
    /// Every attempt, oldest first.
    pub history: Vec<Previous>,
    /// Run folders that may hold attempts of this task and cannot be read: a damaged journal
    /// of this task, or a folder that cannot say which task it is and holds a model request.
    /// Each counts as one attempt with an unknown outcome, and while there is one no request
    /// is sent: a ledger that may be missing attempts must not read as an empty one.
    pub unreadable: Vec<std::path::PathBuf>,
    /// Run folders that hold model requests and cannot say which task they belong to: a
    /// task.json that is not the one the run started with, in a run from before the journal
    /// named its task, or a damaged journal without a task.json. Anybody who can write the
    /// state root can make one, so it counts against no task and stops nothing: the run-result
    /// names each in a `state_folder_unidentified` warning, and `molly-core state quarantine`
    /// moves it aside.
    pub unidentified: Vec<std::path::PathBuf>,
}

/// What reading one run folder found.
enum Folder {
    /// Not this task's, or nothing in it that counts.
    Skip,
    Run(Vec<Value>),
    /// This task's, and its attempts cannot be counted.
    Unreadable,
    /// It holds model requests and cannot say which task it belongs to, so this task's key
    /// cannot be excluded.
    Unidentified,
}

fn has_request(entries: &[Value]) -> bool {
    entries.iter().any(|entry| {
        entry["phase"] == "intent"
            && matches!(Command::parse(entry), Some(Command::ModelRequest { .. }))
    })
}

/// The `task_sha256` that the `started` entry froze, and the frozen `task.json`'s own.
fn task_file_matches(dir: &Path, entries: &[Value]) -> bool {
    let frozen = crate::view::started(entries).and_then(|started| started["task_sha256"].as_str());
    match (frozen, std::fs::read(dir.join("task.json"))) {
        (Some(frozen), Ok(bytes)) => molly_verify::sha256_hex(&bytes) == frozen,
        // No `started` entry yet, or no task.json: nothing to compare.
        _ => true,
    }
}

/// The task a run's `started` entry names (`task_key`), when it names one. Runs started before
/// the entry carried it name none.
fn started_key(entries: &[Value]) -> Option<TaskKey> {
    let key = &crate::view::started(entries)?["task_key"];
    let repo = key["repo"].as_str()?.to_owned();
    Some(TaskKey {
        id: key["id"].as_str()?.to_owned(),
        repo: repo.clone(),
        revision: key["revision"].as_str().map(str::to_owned),
        handoff_id: None,
        given_repo: repo,
    })
}

fn classify(dir: &Path, run_id: &str, key: &TaskKey) -> Folder {
    let named = TaskKey::from_task_json(dir);
    match journal::read(dir, run_id) {
        // A folder with no model request spent nothing, whatever task it belongs to.
        Ok(entries) if !has_request(&entries) => Folder::Skip,
        // The journal's `started` entry binds the run to its task: by key, and by the digest
        // of task.json. A task.json that was changed afterwards cannot move a run to another
        // task; the key in the journal still says whose attempts these are.
        Ok(entries) => match started_key(&entries) {
            Some(found) if found.same_task(key) => Folder::Run(entries),
            Some(_) => Folder::Skip,
            None if !task_file_matches(dir, &entries) => Folder::Unidentified,
            None => match named {
                Some(found) if key.named_by_old_task_json(&found) => Folder::Run(entries),
                Some(_) => Folder::Skip,
                None => Folder::Unidentified,
            },
        },
        Err(_) => match named {
            Some(found) if !key.named_by_old_task_json(&found) => Folder::Skip,
            Some(_) => Folder::Unreadable,
            None => {
                let text = std::fs::read(dir.join("journal.jsonl")).unwrap_or_default();
                let text = String::from_utf8_lossy(&text);
                let holds_request = text
                    .lines()
                    .any(|line| line.contains("\"model_request\"") && line.contains("\"intent\""));
                if holds_request {
                    Folder::Unidentified
                } else {
                    Folder::Skip
                }
            }
        },
    }
}

/// Why `molly-core state quarantine` may not move `dir`, a folder of `state_root`, or `None`
/// when it may. Only a folder the ledger cannot tie to any task ([`Prior::unidentified`]) is
/// moved, and only while no live lease holds it: a counted run of a task
/// (`state_folder_counted`) or a run in progress (`state_folder_in_use`) stays.
#[must_use]
pub fn quarantine_refusal(state_root: &Path, dir: &Path) -> Option<String> {
    let run_id = dir.file_name()?.to_string_lossy().into_owned();
    // A key no task has: a folder that is a run of some task reads as Skip, Run or Unreadable
    // for it, and only one that cannot name its task reads as Unidentified.
    let nobody = TaskKey {
        id: String::new(),
        repo: String::new(),
        revision: None,
        handoff_id: None,
        given_repo: String::new(),
    };
    if !matches!(classify(dir, &run_id, &nobody), Folder::Unidentified) {
        return Some(format!(
            "state_folder_counted: {} is a run the ledger can tie to its task, or holds no model request, so it counts in that task's budget. Only a folder named in a state_folder_unidentified warning is quarantined.",
            dir.display()
        ));
    }
    let task_leases = state_root.join(".task-leases");
    let task_held = std::fs::read_dir(&task_leases).ok().is_some_and(|listing| {
        listing
            .filter_map(Result::ok)
            .any(|entry| crate::durable::held(&entry.path(), Some(&run_id)))
    });
    if crate::durable::held(dir, None) || task_held {
        return Some(format!(
            "state_folder_in_use: a live lease holds {}, so a run may be working in it. Wait until it ends.",
            dir.display()
        ));
    }
    None
}

impl Prior {
    /// Read the other runs of `key` under `state_root`; see [`Prior::unreadable`] for what a
    /// folder that cannot be read does.
    #[must_use]
    pub fn from_state(state_root: &Path, key: &TaskKey, current_run: &str) -> Self {
        let mut runs: Vec<(u64, String, Vec<Value>)> = Vec::new();
        let mut unreadable: Vec<std::path::PathBuf> = Vec::new();
        let mut unidentified: Vec<std::path::PathBuf> = Vec::new();
        // A state root that cannot be listed, or an entry of it that cannot be read, may hide
        // attempts of this task: it counts as unreadable and stops the run, as a damaged journal
        // does. A state root that does not exist yet holds no attempts.
        let listing = match std::fs::read_dir(state_root) {
            Ok(listing) => listing.collect::<Vec<_>>(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => {
                unreadable.push(state_root.to_path_buf());
                Vec::new()
            }
        };
        for found in listing {
            let Ok(found) = found else {
                unreadable.push(state_root.to_path_buf());
                continue;
            };
            let run_id = found.file_name().to_string_lossy().into_owned();
            let dir = found.path();
            if run_id == current_run {
                continue;
            }
            match std::fs::metadata(&dir) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => continue,
                // A dangling link or an entry whose type cannot be read: it may be a run folder.
                Err(_) => {
                    unreadable.push(dir);
                    continue;
                }
            }
            match classify(&dir, &run_id, key) {
                Folder::Skip => {}
                Folder::Unreadable => unreadable.push(dir),
                Folder::Unidentified => unidentified.push(dir),
                Folder::Run(entries) => {
                    let first = entries
                        .first()
                        .and_then(|entry| entry["at_ms"].as_u64())
                        .unwrap_or(0);
                    runs.push((first, run_id, entries));
                }
            }
        }
        runs.sort_by(|left, right| (left.0, &left.1).cmp(&(right.0, &right.1)));
        let mut prior = Self::from_runs(runs.iter().map(|run| (run.1.as_str(), run.2.as_slice())));
        unidentified.sort();
        prior.unidentified = unidentified;
        unreadable.sort();
        for dir in unreadable {
            prior.attempts += 1;
            prior.history.push(Previous {
                attempt: prior.attempts,
                run_id: dir
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                tier: "local".to_owned(),
                outcome: "NOT_RUN".to_owned(),
                fingerprint: None,
            });
            prior.unreadable.push(dir);
        }
        prior
    }

    /// The same, from journals already read, each with its run id, in the order the runs
    /// were made.
    #[must_use]
    pub fn from_runs<'a>(runs: impl IntoIterator<Item = (&'a str, &'a [Value])>) -> Self {
        let mut prior = Self::default();
        for (run_id, entries) in runs {
            prior.add_run(run_id, entries);
        }
        prior
    }

    /// The same, for journals without run ids (`run` stands in for each).
    #[must_use]
    pub fn from_journals<'a>(journals: impl IntoIterator<Item = &'a [Value]>) -> Self {
        Self::from_runs(journals.into_iter().map(|entries| ("run", entries)))
    }

    fn add_run(&mut self, run_id: &str, entries: &[Value]) {
        let mut sent: Vec<(usize, String)> = Vec::new();
        for entry in entries {
            if entry["phase"].as_str() != Some("intent") {
                continue;
            }
            if let Some(Command::ModelRequest { attempt, .. }) = Command::parse(entry) {
                if !sent.iter().any(|(known, _)| *known == attempt) {
                    let tier = entry["inputs"]["tier"].as_str().unwrap_or("local");
                    sent.push((attempt, tier.to_owned()));
                }
            }
        }
        for (attempt, tier) in sent {
            // A request that got no response (the model could not be reached) used nothing.
            // A request with no result at all was lost, and counts. So does one whose provider
            // was interrupted while it worked.
            let no_response = entries
                .iter()
                .rev()
                .find(|entry| crate::view::is_reply(entry, attempt))
                .is_some_and(|entry| {
                    entry["result"]["error"].is_string()
                        && entry["result"]["error_kind"] != INTERRUPTED
                });
            if no_response {
                continue;
            }
            let verified = crate::view::judged(entries, attempt);
            let verdict = verified.as_ref().map(|verified| &verified["verdict"]);
            let outcome = verdict
                .and_then(|verdict| verdict["outcome"].as_str())
                .unwrap_or("NOT_RUN");
            let fingerprint = verdict.filter(|_| outcome == "FAIL").and_then(of_verdict);
            self.failures.extend(fingerprint.clone());
            self.attempts += 1;
            self.history.push(Previous {
                attempt: self.attempts,
                run_id: run_id.to_owned(),
                tier,
                outcome: outcome.to_owned(),
                fingerprint,
            });
        }
    }
}

/// The fingerprint of a failed verdict, `None` when its report is malformed.
#[must_use]
pub fn of_verdict(verdict: &Value) -> Option<Fingerprint> {
    fingerprint::of_value(&report::of_verdict(verdict)).ok()
}

/// The limits and what earlier runs used.
#[derive(Debug, Clone, PartialEq)]
pub struct Budget {
    pub limits: Limits,
    pub prior: Prior,
}

impl Budget {
    /// The run-result `warnings` about the state root: one `state_folder_unidentified` per
    /// folder that cannot say which task it belongs to.
    #[must_use]
    pub fn warnings(&self) -> Vec<Value> {
        self.prior
            .unidentified
            .iter()
            .map(|folder| {
                json!({
                    "code": "state_folder_unidentified",
                    "folder": folder.to_string_lossy(),
                    "detail": format!(
                        "{} holds model requests and cannot say which task it belongs to, so it was counted against no task. If it is not yours, move it aside: molly-core state quarantine {}",
                        folder.display(),
                        folder.display()
                    ),
                })
            })
            .collect()
    }

    /// No budget: only the workflow's own attempt limit applies.
    #[must_use]
    pub fn unbounded() -> Self {
        Self {
            limits: Limits::none(),
            prior: Prior::default(),
        }
    }

    /// The budget of a run of the task `key`: the default limits and what the other runs of
    /// it under `state_root` used.
    #[must_use]
    pub fn of_task(state_root: &Path, key: &TaskKey, run_id: &str) -> Self {
        Self {
            limits: Limits::default(),
            prior: Prior::from_state(state_root, key, run_id),
        }
    }

    /// The same budget with other limits, for example the workflow's `budget_limits()`.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The `attempt` object of `route.schema.json` for the next request of a run, whose
    /// journal so far is `entries`: earlier runs' attempts, then this run's.
    #[must_use]
    pub fn attempts(&self, run_id: &str, entries: &[Value]) -> Attempts {
        let mut all = self.prior.clone();
        all.add_run(run_id, entries);
        Attempts {
            number: all.attempts + 1,
            previous: all.history,
        }
    }

    /// May this run send another request? `sent` is the requests it has sent, and `failures`
    /// the fingerprints of its failed verifications. `AttemptRefusal::of`: the task limit
    /// first, then the failure budget for the latest failure.
    #[must_use]
    pub fn refuse(&self, sent: usize, failures: &[Fingerprint]) -> Option<Stop> {
        if let Some(first) = self.prior.unreadable.first() {
            return Some(Stop {
                reason: Reason::TaskAttemptsExhausted,
                detail: format!(
                    "{} run folder(s) of this task cannot be read, or cannot say which task they belong to (first: {}), so its attempts cannot be counted. Move it out of the state root to clear. No request was sent.",
                    self.prior.unreadable.len(),
                    first.display()
                ),
                fingerprint: None,
            });
        }
        let used = self.prior.attempts.saturating_add(sent);
        let all = self.prior.failures.iter().chain(failures);
        let latest = all.clone().last().cloned();
        let repeated = latest.as_ref().map_or(0, |latest| {
            all.filter(|failure| failure.digest == latest.digest)
                .count()
        });
        let task_spent = used >= self.limits.attempts_per_task;
        // When both are spent, the fingerprint is the more specific reason: it says what
        // keeps failing.
        if repeated >= self.limits.attempts_per_fingerprint {
            let also = if task_spent {
                format!(
                    " The task has also used {used} of {} allowed attempts.",
                    self.limits.attempts_per_task
                )
            } else {
                String::new()
            };
            return Some(Stop {
                reason: Reason::FingerprintAttemptsExhausted,
                detail: format!(
                    "The same failure has happened {repeated} times, which uses up the repair budget of {}.{also} No request was sent.",
                    self.limits.attempts_per_fingerprint
                ),
                fingerprint: latest,
            });
        }
        task_spent.then(|| Stop {
            reason: Reason::TaskAttemptsExhausted,
            detail: format!(
                "This task has used {used} of {} allowed attempts ({} in earlier runs). No request was sent.",
                self.limits.attempts_per_task, self.prior.attempts
            ),
            fingerprint: latest,
        })
    }
}
