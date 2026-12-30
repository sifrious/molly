//! The checks a run makes before it may start or land. Read only: nothing here writes.
//!
//! A refusal is exit 6 of `molly-core run` (`contracts/wave0/exit-codes.md`), printed as
//! `run-result.v1` `gate_refusal`: `{schema_version, error: "gate_refused", code, message,
//! command}`. `command` is for a person to run; Merry raises it as an ask and never runs it.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::digest::{
    BOOTSTRAP_VERSION, bootstrap_changes, bootstrap_hashes, file_sha256, is_bootstrap, sha256_hex,
    task_files,
};
use crate::log::{GateHome, Log, LogError, Record, read};
use crate::red::MISSING_BEHAVIOR;

/// The exit code of a gate refusal.
pub const EXIT_GATE_REFUSED: i32 = 6;

/// The six codes `run-result.schema.json` allows, in its order.
pub const CODES: [&str; 7] = [
    "RED_BASELINE_MISSING",
    "RED_BASELINE_INVALID",
    "AUTHORED_TEST_BROKEN",
    "HUMAN_APPROVAL_REQUIRED",
    "TEST_NOT_LOCKED",
    "APPROVAL_DIGEST_MISMATCH",
    "DECISION_LOG_INVALID",
];

/// A human gate that is not satisfied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
    pub command: String,
}

impl Refusal {
    /// The `gate_refusal` document of `run-result.v1`.
    pub fn to_json(&self) -> Value {
        json!({
            "schema_version": "run-result.v1",
            "error": "gate_refused",
            "code": self.code,
            "message": self.message,
            "command": self.command,
        })
    }

    /// The gap Merry files: `molly_gate_refused:<code>`.
    pub fn merry_gap(&self) -> String {
        format!("molly_gate_refused:{}", self.code)
    }
}

/// What a satisfied gate saw, for the run's evidence: the log head it read and the decisions
/// it relied on. A run that records these lets a later audit tell whether the log was
/// rewritten after the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    pub head: Option<(u64, String)>,
    pub decisions: Vec<String>,
}

impl Pass {
    pub fn to_json(&self) -> Value {
        json!({
            "head": self.head.as_ref().map(|(seq, sha)| json!({"seq": seq, "sha256": sha})),
            "decisions": self.decisions,
        })
    }
}

/// The task fields the gate reads. Other fields are ignored, as `molly_verify::Task` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskFacts {
    pub id: String,
    /// The repository directory, resolved against the task file's folder.
    pub repo: PathBuf,
    pub authorized_files: Vec<String>,
    pub protected: Vec<String>,
    pub required_tests: Option<Vec<String>>,
    /// The commit the run works on (`revision`), when the task names one.
    pub revision: Option<String>,
}

fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

impl TaskFacts {
    /// Read a Molly `task.json`.
    pub fn read(task_file: &Path) -> Result<TaskFacts, String> {
        let bytes = std::fs::read(task_file)
            .map_err(|error| format!("TASK_UNREADABLE: {}: {error}", task_file.display()))?;
        let task: Value =
            serde_json::from_slice(&bytes).map_err(|error| format!("TASK_INVALID: {error}"))?;
        Self::from_value(&task, task_file.parent().unwrap_or(Path::new(".")))
    }

    /// The facts of a task document whose `repo` is relative to `base`.
    pub fn from_value(task: &Value, base: &Path) -> Result<TaskFacts, String> {
        let text = |name: &str| {
            task.get(name)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("TASK_INVALID: the task has no {name}."))
        };
        let required_tests = match task.get("required_tests") {
            None | Some(Value::Null) => None,
            value => Some(strings(value).ok_or("TASK_INVALID: required_tests is not a list.")?),
        };
        Ok(TaskFacts {
            id: text("id")?,
            repo: base.join(text("repo")?),
            authorized_files: strings(task.get("authorized_files"))
                .ok_or("TASK_INVALID: authorized_files is not a list.")?,
            protected: strings(task.get("protected"))
                .ok_or("TASK_INVALID: protected is not a list.")?,
            required_tests,
            revision: match task.get("revision") {
                None | Some(Value::Null) => None,
                Some(Value::String(revision)) if !revision.is_empty() => Some(revision.clone()),
                Some(_) => {
                    return Err("TASK_INVALID: revision is not the id of a commit.".to_owned());
                }
            },
        })
    }

    /// The tests a run needs locked: `required_tests`, or every protected entry that names one
    /// file (no `*`).
    pub fn locked_tests(&self) -> Vec<String> {
        match &self.required_tests {
            Some(tests) => tests.clone(),
            None => self
                .protected
                .iter()
                .filter(|entry| !entry.contains('*'))
                .cloned()
                .collect(),
        }
    }

    /// Whether a protected entry covers `path` (`path` itself, or `dir/**`).
    pub fn protects(&self, path: &str) -> bool {
        self.protected.iter().any(|entry| {
            entry == path
                || entry
                    .strip_suffix("/**")
                    .is_some_and(|dir| path.starts_with(&format!("{dir}/")))
        })
    }
}

fn lock_command(task_file: &Path, test: &str) -> String {
    format!(
        "molly-gate lock-test --task {} --test {test} -- <the command that runs this test, with {{junit}} where the JUnit report goes>",
        task_file.display()
    )
}

fn approve_command(task_file: &Path, run_id: &str) -> String {
    format!(
        "molly-gate approve --task {} --run-id {run_id}",
        task_file.display()
    )
}

/// Refuse a gate folder inside the repository the run changes: whatever the run's code can
/// write, it could write a decision into.
fn outside_repo(home: &GateHome, repo: &Path) -> Result<(), String> {
    let repo = repo
        .canonicalize()
        .map_err(|error| format!("The repository cannot be read ({error})."))?;
    let mut probe = home.dir().to_path_buf();
    // The folder may not exist yet; check the nearest ancestor that does.
    let resolved = loop {
        if let Ok(path) = probe.canonicalize() {
            break path;
        }
        if !probe.pop() {
            break PathBuf::new();
        }
    };
    if resolved.starts_with(&repo) {
        return Err(
            "The decisions log is inside the repository the run changes, so the run could write its own decisions."
                .to_owned(),
        );
    }
    Ok(())
}

fn read_log(home: &GateHome, repo: &Path, code: &'static str) -> Result<Log, Refusal> {
    // run-result 1.1 has a code of its own for a log that fails its checks (contract issue
    // r5.md 1); an unreadable log keeps the gate's nearest code.
    outside_repo(home, repo).map_err(|message| Refusal {
        code: "DECISION_LOG_INVALID",
        message: format!("DECISION_LOG_INVALID: {message}"),
        command: "molly-gate audit".to_owned(),
    })?;
    read(home).map_err(|error| Refusal {
        code: match error {
            LogError::Tampered(_) | LogError::Interrupted(_) => "DECISION_LOG_INVALID",
            LogError::Io(_) => code,
            LogError::Refused(_) => "HUMAN_APPROVAL_REQUIRED",
        },
        message: error.to_string(),
        command: "molly-gate audit".to_owned(),
    })
}

fn check_locks(
    log: &Log,
    task: &TaskFacts,
    task_file: &Path,
    decisions: &mut Vec<String>,
) -> Result<(), Refusal> {
    let tests = task.locked_tests();
    if tests.is_empty() {
        return Err(Refusal {
            code: "TEST_NOT_LOCKED",
            message: format!(
                "TEST_NOT_LOCKED: Task {} names no required test, so there is no test a person locked.",
                task.id
            ),
            command: lock_command(task_file, "<tests/...>"),
        });
    }
    for test in &tests {
        if !task.protects(test) {
            return Err(Refusal {
                code: "TEST_NOT_LOCKED",
                message: format!(
                    "TEST_NOT_LOCKED: Task {} no longer protects {test}, so a run could change the locked test. Add it back to protected.",
                    task.id
                ),
                command: lock_command(task_file, test),
            });
        }
        let Some(lock) = log.latest("test_lock", |body| {
            body["task_id"] == json!(task.id) && body["test_path"] == json!(test)
        }) else {
            return Err(Refusal {
                code: "TEST_NOT_LOCKED",
                message: format!(
                    "TEST_NOT_LOCKED: No person has locked {test} for task {}.",
                    task.id
                ),
                command: lock_command(task_file, test),
            });
        };
        // An earlier version allowed automatic replacement. Only a person's new lock can
        // replace such a lock.
        if lock.by["confirmation"] == json!("auto_lock")
            && log.records.iter().any(|earlier| {
                earlier.seq < lock.seq
                    && earlier.kind == "test_lock"
                    && earlier.body["task_id"] == json!(task.id)
                    && earlier.body["test_path"] == json!(test)
            })
        {
            return Err(Refusal {
                code: "HUMAN_APPROVAL_REQUIRED",
                message: format!(
                    "HUMAN_APPROVAL_REQUIRED: {} automatically replaced an earlier lock of {test} for task {}. A person must lock the test again.",
                    lock.id, task.id
                ),
                command: lock_command(task_file, test),
            });
        }
        let baseline = &lock.body["red_baseline"];
        if !baseline.is_object() {
            return Err(Refusal {
                code: "RED_BASELINE_MISSING",
                message: format!(
                    "RED_BASELINE_MISSING: The lock {} of {test} has no RED baseline.",
                    lock.id
                ),
                command: lock_command(task_file, test),
            });
        }
        if baseline["classification"] != json!(MISSING_BEHAVIOR) {
            return Err(Refusal {
                code: "RED_BASELINE_INVALID",
                message: format!(
                    "RED_BASELINE_INVALID: The RED baseline of {test} is {}, not missing_behavior.",
                    baseline["classification"]
                ),
                command: lock_command(task_file, test),
            });
        }
        let locked = lock.body["digest"].as_str().unwrap_or_default();
        let now = file_sha256(&task.repo, test);
        match now {
            Ok(Some(now)) if now == locked => {}
            Ok(Some(now)) => {
                return Err(Refusal {
                    code: "APPROVAL_DIGEST_MISMATCH",
                    message: format!(
                        "APPROVAL_DIGEST_MISMATCH: {test} changed after it was locked ({} locked {locked}, the file is now {now}). Lock it again after you read the change.",
                        lock.id
                    ),
                    command: lock_command(task_file, test),
                });
            }
            Ok(None) => {
                return Err(Refusal {
                    code: "APPROVAL_DIGEST_MISMATCH",
                    message: format!(
                        "APPROVAL_DIGEST_MISMATCH: {test} was locked by {} and no longer exists.",
                        lock.id
                    ),
                    command: lock_command(task_file, test),
                });
            }
            Err(error) => {
                return Err(Refusal {
                    code: "APPROVAL_DIGEST_MISMATCH",
                    message: format!("APPROVAL_DIGEST_MISMATCH: {error}"),
                    command: lock_command(task_file, test),
                });
            }
        }
        if lock.body["bootstrap_version"] != json!(BOOTSTRAP_VERSION) {
            return Err(Refusal {
                code: "APPROVAL_DIGEST_MISMATCH",
                message: format!(
                    "APPROVAL_DIGEST_MISMATCH: {} locked {test} before the current list of bootstrap files (every file the verifier protects, at any depth), so it cannot say whether they changed. Lock the test again.",
                    lock.id
                ),
                command: lock_command(task_file, test),
            });
        }
        let bootstrap = bootstrap_hashes(&task.repo).map_err(|error| Refusal {
            code: "APPROVAL_DIGEST_MISMATCH",
            message: format!("APPROVAL_DIGEST_MISMATCH: {error}"),
            command: lock_command(task_file, test),
        })?;
        let changed = bootstrap_changes(&lock.body["bootstrap"], &bootstrap);
        if !changed.is_empty() {
            return Err(Refusal {
                code: "APPROVAL_DIGEST_MISMATCH",
                message: format!(
                    "APPROVAL_DIGEST_MISMATCH: {} changed after {test} was locked ({}), so the locked test may no longer run as it did. Lock it again after you read the change.",
                    changed.join(", "),
                    lock.id
                ),
                command: lock_command(task_file, test),
            });
        }
        if let Some(revision) = &task.revision {
            check_revision(task, task_file, test, revision, lock)?;
        }
        decisions.push(lock.id.clone());
    }
    Ok(())
}

/// A task with a `revision` runs on that commit, not on the work tree, so the locked test and
/// the test bootstrap must be in the commit exactly as the person locked them. Otherwise the
/// run would verify a test nobody locked.
fn check_revision(
    task: &TaskFacts,
    task_file: &Path,
    test: &str,
    revision: &str,
    lock: &Record,
) -> Result<(), Refusal> {
    let refuse = |code: &'static str, text: String| Refusal {
        code,
        message: format!("{code}: {text}"),
        command: lock_command(task_file, test),
    };
    let hash = |path: &str| {
        crate::worktree::blob_at(&task.repo, revision, path)
            .map(|bytes| bytes.map(|bytes| sha256_hex(&bytes)))
            .map_err(|error| refuse("APPROVAL_DIGEST_MISMATCH", error))
    };
    let locked = lock.body["digest"].as_str().unwrap_or_default();
    match hash(test)? {
        Some(at) if at == locked => {}
        Some(at) => {
            return Err(refuse(
                "APPROVAL_DIGEST_MISMATCH",
                format!(
                    "{test} in revision {revision}, the commit the run works on, is not the locked test ({} locked {locked}, the commit has {at}). Commit the locked test and name that commit, or lock the committed one.",
                    lock.id
                ),
            ));
        }
        None => {
            return Err(refuse(
                "TEST_NOT_LOCKED",
                format!(
                    "Revision {revision}, the commit the run works on, has no {test}, so the run could not run the test {} locked.",
                    lock.id
                ),
            ));
        }
    }
    let mut at_revision = serde_json::Map::new();
    let listed = crate::worktree::paths_at(&task.repo, revision)
        .map_err(|error| refuse("APPROVAL_DIGEST_MISMATCH", error))?;
    for path in listed.iter().filter(|path| is_bootstrap(path)) {
        at_revision.insert(path.clone(), json!(hash(path)?));
    }
    let changed = bootstrap_changes(&lock.body["bootstrap"], &Value::Object(at_revision));
    if !changed.is_empty() {
        return Err(refuse(
            "APPROVAL_DIGEST_MISMATCH",
            format!(
                "{} in revision {revision} differ from what {test} was locked with ({}), so the locked test would not run as it did.",
                changed.join(", "),
                lock.id
            ),
        ));
    }
    Ok(())
}

/// The real path of the gate folder that [`check_before_run`], [`check_handoff`] and
/// [`check_approval`] read: `~/.molly/gate` of this account, its home taken from the user
/// database. `None` when that database cannot be read. Printed by `molly-core capabilities`
/// and in every `gate_refusal` of `molly-core run`, so a caller that reads the log elsewhere
/// (`molly-gate audit --gate-home`) can see that it is not the folder the run reads. There is
/// no way to point a run at another folder.
#[must_use]
pub fn this_users_gate_home() -> Option<PathBuf> {
    GateHome::for_this_user().ok().map(|home| home.real_dir())
}

/// The gate home of the account running this process, or the refusal a check gives when it
/// cannot be read. Every public check resolves it itself: no caller can point a check at a log
/// it prepared.
fn this_users_home(code: &'static str) -> Result<GateHome, Refusal> {
    GateHome::for_this_user().map_err(|error| Refusal {
        code,
        message: format!("{code}: {error}"),
        command: "molly-gate audit".to_owned(),
    })
}

/// Before a run: every test the task needs is locked by a person, with a `missing_behavior`
/// RED baseline, is still protected by the task, and is byte for byte the file that was locked.
pub fn check_before_run(task: &TaskFacts, task_file: &Path) -> Result<Pass, Refusal> {
    check_before_run_in(&this_users_home("TEST_NOT_LOCKED")?, task, task_file)
}

pub(crate) fn check_before_run_in(
    home: &GateHome,
    task: &TaskFacts,
    task_file: &Path,
) -> Result<Pass, Refusal> {
    let log = read_log(home, &task.repo, "TEST_NOT_LOCKED")?;
    let mut decisions = Vec::new();
    check_locks(&log, task, task_file, &mut decisions)?;
    Ok(Pass {
        head: log.head.clone(),
        decisions,
    })
}

/// Before a run from a hand-off: [`check_before_run`] on the task file, whose JSON the
/// hand-off's `task` must equal, and the hand-off's `test_lock` must be the decision it names,
/// field for field. A hand-off cannot carry a lock no person made, or a task of its own.
pub fn check_handoff(handoff: &Value, task_file: &Path) -> Result<Pass, Refusal> {
    check_handoff_in(&this_users_home("TEST_NOT_LOCKED")?, handoff, task_file)
}

pub(crate) fn check_handoff_in(
    home: &GateHome,
    handoff: &Value,
    task_file: &Path,
) -> Result<Pass, Refusal> {
    let refuse = |message: String| Refusal {
        code: "TEST_NOT_LOCKED",
        message: format!("TEST_NOT_LOCKED: {message}"),
        command: "molly-gate audit".to_owned(),
    };
    let task = TaskFacts::read(task_file).map_err(refuse)?;
    let on_disk: Value = std::fs::read(task_file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    if handoff["task"] != on_disk {
        return Err(refuse(format!(
            "The hand-off's task is not the task in {}. A run checks the task file it was given.",
            task_file.display()
        )));
    }
    let log = read_log(home, &task.repo, "TEST_NOT_LOCKED")?;
    let claimed = &handoff["test_lock"];
    let id = claimed["decision_id"].as_str().unwrap_or_default();
    let Some(record) = log.find(id).filter(|record| record.kind == "test_lock") else {
        return Err(refuse(format!(
            "The hand-off names lock decision {id:?}, which is not in the decisions log."
        )));
    };
    let body = &record.body;
    let same = body["task_id"] == json!(task.id)
        && body["test_path"] == claimed["test_path"]
        && body["digest"] == claimed["digest"]
        && body["red_baseline"] == claimed["red_baseline"]
        && record.by["name"] == claimed["locked_by"]
        && json!(record.at) == claimed["locked_at"];
    if !same {
        return Err(refuse(format!(
            "The hand-off's test_lock does not match decision {id} in the decisions log."
        )));
    }
    check_mapping(&log, handoff, &task).map_err(|message| Refusal {
        code: "HUMAN_APPROVAL_REQUIRED",
        message: format!("HUMAN_APPROVAL_REQUIRED: {message}"),
        command: "molly-gate confirm-mapping --task <task.json>".to_owned(),
    })?;
    let mut decisions = Vec::new();
    check_locks(&log, &task, task_file, &mut decisions)?;
    if !decisions.contains(&record.id) {
        return Err(refuse(format!(
            "Decision {id} is not the latest lock of its test."
        )));
    }
    Ok(Pass {
        head: log.head.clone(),
        decisions,
    })
}

/// A hand-off's `pinned_tier` is a person's decision only when the decisions log holds it: a
/// `tier_pin` record (`molly-gate pin-tier`) with the pin's `decision_id`, whose tier is the
/// pinned tier, whose task and repository are this run's, and whose person is `pinned_by`. Read
/// only; the router (R2) cannot check this itself, so the run's route step calls it before a
/// pinned hand-off is routed, and stops `route_refused` on `Err`. Returns the decision id.
pub fn resolve_pin(pin: &Value, repo: &Path, task_id: &str) -> Result<String, String> {
    let home = this_users_home("HUMAN_APPROVAL_REQUIRED").map_err(|refusal| refusal.message)?;
    resolve_pin_in(&home, pin, repo, task_id)
}

pub(crate) fn resolve_pin_in(
    home: &GateHome,
    pin: &Value,
    repo: &Path,
    task_id: &str,
) -> Result<String, String> {
    let id = pin["decision_id"].as_str().unwrap_or_default();
    let tier = pin["tier"].as_str().unwrap_or_default();
    let by = pin["pinned_by"].as_str().unwrap_or_default();
    if id.is_empty() || tier.is_empty() || by.is_empty() {
        return Err("The pin names no decision, tier or person.".to_owned());
    }
    let real = repo
        .canonicalize()
        .map_err(|error| format!("The repository cannot be read ({error})."))?;
    let log = read_log(home, repo, "HUMAN_APPROVAL_REQUIRED").map_err(|refusal| refusal.message)?;
    let Some(record) = log.find(id) else {
        return Err(format!(
            "The pin names decision {id:?}, which is not in the decisions log."
        ));
    };
    if record.kind != "tier_pin"
        || record.body["tier"] != json!(tier)
        || record.body["task_id"] != json!(task_id)
        || record.body["repo"] != json!(real.to_string_lossy())
        || record.by["name"] != json!(by)
    {
        return Err(format!(
            "Decision {id} is not {by}'s pin of task {task_id} in {} to the {tier} tier, so the pin is not a person's decision.",
            real.display()
        ));
    }
    Ok(record.id.clone())
}

/// A hand-off that says a person confirmed its mapping must name a `mapping_confirmation` of
/// that person for this task, this repository and exactly these native files.
fn check_mapping(log: &Log, handoff: &Value, task: &TaskFacts) -> Result<(), String> {
    let mapping = &handoff["mapping"];
    if mapping["confirmed_by"] != json!("person") {
        return Ok(());
    }
    let person = mapping["person"].as_str().unwrap_or_default();
    let mut files: Vec<String> = mapping["native_files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let real = task
        .repo
        .canonicalize()
        .map_err(|error| format!("The repository cannot be read ({error})."))?;
    let confirmed = log.latest("mapping_confirmation", |body| {
        body["task_id"] == json!(task.id)
            && body["repo"] == json!(real.to_string_lossy())
            && body["native_files"] == json!(files)
    });
    match confirmed {
        Some(record) if record.by["name"] == json!(person) => Ok(()),
        _ => Err(format!(
            "The hand-off says {person:?} confirmed the mapping of task {}, and the decisions log has no such confirmation of these native files. Run molly-gate confirm-mapping --task <task.json>.",
            task.id
        )),
    }
}

/// Before a change lands: a person approved exactly these bytes for this run. The approval
/// names the run, every file it covers and their digest; any later change to any of them, a
/// different run, or a task that now names other files voids it.
pub fn check_approval(task: &TaskFacts, task_file: &Path, run_id: &str) -> Result<Pass, Refusal> {
    check_approval_in(
        &this_users_home("HUMAN_APPROVAL_REQUIRED")?,
        task,
        task_file,
        run_id,
    )
}

pub(crate) fn check_approval_in(
    home: &GateHome,
    task: &TaskFacts,
    task_file: &Path,
    run_id: &str,
) -> Result<Pass, Refusal> {
    check_approval_record_in(home, task, task_file, run_id).map(|approved| approved.pass)
}

/// What [`check_approval_record`] verified: the [`Pass`], the approval record it checked, and
/// the `HEAD` and branch its work-tree snapshot recorded, which the work tree still matches.
/// Landing builds its commit from these.
#[derive(Debug, Clone, PartialEq)]
pub struct Approved {
    pub pass: Pass,
    pub approval: Record,
    /// The commit `HEAD` named at approval, `None` in a repository with no commit.
    pub head: Option<String>,
    /// The ref `HEAD` named at approval (`refs/heads/<branch>`), `None` for a detached `HEAD`.
    pub head_ref: Option<String>,
}

/// [`check_approval`], returning the verified approval record and its snapshot's `HEAD` and
/// branch as well. Read only.
pub fn check_approval_record(
    task: &TaskFacts,
    task_file: &Path,
    run_id: &str,
) -> Result<Approved, Refusal> {
    check_approval_record_in(
        &this_users_home("HUMAN_APPROVAL_REQUIRED")?,
        task,
        task_file,
        run_id,
    )
}

pub(crate) fn check_approval_record_in(
    home: &GateHome,
    task: &TaskFacts,
    task_file: &Path,
    run_id: &str,
) -> Result<Approved, Refusal> {
    let log = read_log(home, &task.repo, "HUMAN_APPROVAL_REQUIRED")?;
    let mut decisions = Vec::new();
    check_locks(&log, task, task_file, &mut decisions)?;
    let command = approve_command(task_file, run_id);
    let Some(approval) = log.latest("approval", |body| {
        body["task_id"] == json!(task.id) && body["run_id"] == json!(run_id)
    }) else {
        return Err(Refusal {
            code: "HUMAN_APPROVAL_REQUIRED",
            message: format!(
                "HUMAN_APPROVAL_REQUIRED: No person has approved run {run_id} of task {}.",
                task.id
            ),
            command,
        });
    };
    let (test, paths) = approval_scope(task);
    if approval.body["test_path"] != json!(test) || approval.body["paths"] != json!(paths) {
        return Err(Refusal {
            code: "APPROVAL_DIGEST_MISMATCH",
            message: format!(
                "APPROVAL_DIGEST_MISMATCH: Approval {} covers other files than the task names now.",
                approval.id
            ),
            command,
        });
    }
    let (hashes, digest) = task_files(&task.repo, &test, &paths).map_err(|error| Refusal {
        code: "APPROVAL_DIGEST_MISMATCH",
        message: format!("APPROVAL_DIGEST_MISMATCH: {error}"),
        command: command.clone(),
    })?;
    if approval.body["digest"] != json!(digest) {
        let changed: Vec<String> = hashes
            .iter()
            .filter(|(path, hash)| approval.body["files"][path.as_str()] != json!(hash))
            .map(|(path, _)| path.clone())
            .collect();
        return Err(Refusal {
            code: "APPROVAL_DIGEST_MISMATCH",
            message: format!(
                "APPROVAL_DIGEST_MISMATCH: {} changed after approval {}. Approve the files as they are now.",
                changed.join(", "),
                approval.id
            ),
            command,
        });
    }
    let now = crate::worktree::snapshot(&task.repo).map_err(|error| Refusal {
        code: "APPROVAL_DIGEST_MISMATCH",
        message: format!("APPROVAL_DIGEST_MISMATCH: Molly could not read the work tree: {error}"),
        command: command.clone(),
    })?;
    let approved_tree = approval.body["worktree_sha256"]
        .as_str()
        .ok_or_else(|| Refusal {
            code: "APPROVAL_DIGEST_MISMATCH",
            message: format!(
                "APPROVAL_DIGEST_MISMATCH: Approval {} names no work-tree snapshot.",
                approval.id
            ),
            command: command.clone(),
        })
        .and_then(|sha| {
            crate::log::read_snapshot(home, sha).map_err(|error| Refusal {
                code: "APPROVAL_DIGEST_MISMATCH",
                message: format!(
                    "APPROVAL_DIGEST_MISMATCH: The snapshot of approval {} cannot be used: {error}",
                    approval.id
                ),
                command: command.clone(),
            })
        })?;
    let moved = crate::worktree::differences(&approved_tree, &now);
    if !moved.is_empty() {
        return Err(Refusal {
            code: "APPROVAL_DIGEST_MISMATCH",
            message: format!(
                "APPROVAL_DIGEST_MISMATCH: The work tree changed after approval {}: {}. Approve it as it is now.",
                approval.id,
                moved.join("; ")
            ),
            command,
        });
    }
    decisions.push(approval.id.clone());
    let text = |field: &str| approved_tree[field].as_str().map(str::to_owned);
    Ok(Approved {
        pass: Pass {
            head: log.head.clone(),
            decisions,
        },
        approval: approval.clone(),
        head: text("head"),
        head_ref: text("head_ref"),
    })
}

/// What an approval covers: the first locked test, then the other locked tests and every
/// authorized file (`DigestTaskFiles::handle`: the test, then the task's paths).
pub fn approval_scope(task: &TaskFacts) -> (String, Vec<String>) {
    let tests = task.locked_tests();
    let test = tests.first().cloned().unwrap_or_default();
    let mut paths: Vec<String> = tests.iter().skip(1).cloned().collect();
    for path in &task.authorized_files {
        if !paths.contains(path) && *path != test {
            paths.push(path.clone());
        }
    }
    (test, paths)
}
