//! `molly-gate`, the command line. The person commands are the only way a decision is written.
//!
//! ```text
//! molly-gate lock-test --task <task.json> --test <path> [--reason <text>] [--by <name>]
//!                      [--timeout-s <n>] -- <command that runs the test, with {junit}>
//! molly-gate approve --task <task.json> --run-id <id> (--verdict <verdict.json> --evidence <dir> | --without-pass) [--by <name>]
//! molly-gate decide --item <id> [--item <id> ...] --choice accepted|rejected|set_aside|reopened
//!                   [--note <text>] [--by <name>]
//! molly-gate pin-tier --task <task.json> --tier local|haiku|sonnet|opus [--reason <text>] [--by <name>]
//! molly-gate confirm-mapping --task <task.json> [--by <name>]
//! molly-gate project-decision --workspace <dir> --title <text> --body <text> [--task <name>]
//!                             [--by <name>]
//! molly-gate check --task <task.json> [--handoff <handoff.json>] [--approval --run-id <id>]
//! molly-gate approve-and-land --task <task.json> --run-id <id> --message <text>
//!                             --author-name <name> --author-email <email> [--by <name>]
//! molly-gate audit [--gate-home <dir>] [--witness]
//! molly-gate show [--gate-home <dir>] [--id <decision_id>] [--witness] [--witness]
//! ```
//!
//! Exit codes: 0 done; 1 the command refused or failed (JSON `{status: "error", code,
//! message}` on stdout); 2 usage; 6 a gate refused (`run-result.v1` `gate_refusal` on stdout,
//! the same document `molly-core run` prints with exit 6); 7 the audit found the log changed;
//! 8 the command was not run by a person at a terminal, and nothing was recorded.
//!
//! `approve-and-land` checks the approval, builds the commit from the approved bytes, asks the
//! person to confirm, and moves the branch with `git update-ref <branch> <commit> <parent>`. A
//! refusal is exit 6; a detached `HEAD` or a git failure is exit 1; no person is exit 8.
//!
//! The writing commands and `check` always use `~/.molly/gate` of the account
//! ([`GateHome::for_this_user`]); only the read-only `audit` and `show` take `--gate-home`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::commands::{
    CommandError, LandingError, LockRequest, Prepared, VerdictAt, land, lock_output,
    prepare_approval, prepare_choice, prepare_landing_in, prepare_lock, prepare_project_decision,
    record,
};
use crate::gate::{
    EXIT_GATE_REFUSED, TaskFacts, check_approval_in, check_before_run_in, check_handoff_in,
};
use crate::log::{GateHome, Record, read, unfinished};
use crate::person::Person;
use crate::time::{date, now_ms};

/// Exit code: the command was not run by a person, and nothing was recorded.
pub const EXIT_NOT_A_PERSON: i32 = 8;
/// Exit code: `audit` found the log changed by something other than the gate.
pub const EXIT_TAMPERED: i32 = 7;

/// What the process prints and exits with.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub code: i32,
    pub stdout: Option<Value>,
    pub stderr: String,
}

fn usage(message: &str) -> Outcome {
    Outcome {
        code: 2,
        stdout: None,
        stderr: format!("{message}\nRun molly-gate with no arguments for its commands.\n"),
    }
}

fn failed(error: &CommandError) -> Outcome {
    Outcome {
        code: 1,
        stdout: Some(json!({"status": "error", "code": error.code, "message": error.message})),
        stderr: format!("{error}\n"),
    }
}

const HELP: &str = "molly-gate approve-auto-lock [--by <name>] [--reason <text>]
molly-gate lock-test --task <task.json> --test <path> [--auto] [--reason <text>] [--by <name>] [--timeout-s <n>] -- <command with {junit}>
molly-gate approve --task <task.json> --run-id <id> (--verdict <evidence>/<id>/verdict.json --evidence <evidence> | --without-pass) [--by <name>]
molly-gate decide --item <id> [--item <id> ...] --choice accepted|rejected|set_aside|reopened [--note <text>] [--by <name>]
molly-gate pin-tier --task <task.json> --tier local|haiku|sonnet|opus [--reason <text>] [--by <name>]
molly-gate confirm-mapping --task <task.json> [--by <name>]
molly-gate project-decision --workspace <dir> --title <text> --body <text> [--task <name>] [--by <name>]
molly-gate check --task <task.json> [--handoff <handoff.json>] [--approval --run-id <id>]
molly-gate approve-and-land --task <task.json> --run-id <id> --message <text> --author-name <name> --author-email <email> [--without-pass] [--by <name>]
molly-gate audit [--gate-home <dir>] [--witness]
molly-gate show [--gate-home <dir>] [--id <decision_id>]
";

/// Options before `--`, and the words after it.
pub(crate) struct Args {
    options: Vec<(String, Option<String>)>,
    rest: Vec<String>,
}

const FLAGS: &[&str] = &["--approval", "--witness", "--without-pass", "--auto"];

pub(crate) fn parse(words: &[String]) -> Result<Args, String> {
    let mut options = Vec::new();
    let mut index = 0;
    while index < words.len() {
        let word = &words[index];
        if word == "--" {
            return Ok(Args {
                options,
                rest: words[index + 1..].to_vec(),
            });
        }
        if !word.starts_with("--") {
            return Err(format!("Unexpected argument {word}."));
        }
        if FLAGS.contains(&word.as_str()) {
            options.push((word.clone(), None));
            index += 1;
            continue;
        }
        let value = words
            .get(index + 1)
            .ok_or_else(|| format!("{word} needs a value."))?;
        options.push((word.clone(), Some(value.clone())));
        index += 2;
    }
    Ok(Args {
        options,
        rest: Vec::new(),
    })
}

impl Args {
    fn one(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .and_then(|(_, value)| value.as_deref())
    }

    fn all(&self, name: &str) -> Vec<String> {
        self.options
            .iter()
            .filter(|(key, _)| key == name)
            .filter_map(|(_, value)| value.clone())
            .collect()
    }

    fn flag(&self, name: &str) -> bool {
        self.options.iter().any(|(key, _)| key == name)
    }

    fn required(&self, name: &str) -> Result<&str, String> {
        self.one(name)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{name} is required."))
    }

    fn only(&self, allowed: &[&str]) -> Result<(), String> {
        match self
            .options
            .iter()
            .find(|(key, _)| !allowed.contains(&key.as_str()))
        {
            Some((key, _)) => Err(format!("Unknown option {key}.")),
            None => Ok(()),
        }
    }
}

fn user_home() -> Result<GateHome, Outcome> {
    GateHome::for_this_user().map_err(|failure| Outcome {
        code: 1,
        stdout: Some(
            json!({"status": "error", "code": "GATE_HOME_UNKNOWN", "message": failure.to_string()}),
        ),
        stderr: format!("{failure}\n"),
    })
}

/// Confirm with the person, then append. Nothing is written when the person is not there.
fn confirm_and_record(
    home: &GateHome,
    by: Option<&str>,
    prepared: Prepared,
) -> Result<Vec<Record>, Outcome> {
    let relaxed = crate::log::person_check_relaxed(home)
        .map_err(|failure| failed(&CommandError::from(failure)))?;
    let refused = |failure| failed(&CommandError::from(failure));
    let shown = unfinished(home).map_err(refused)?;
    let person = Person::confirm(by, &summary(shown.as_ref(), &prepared), relaxed)
        .map_err(|refused| not_a_person(&refused))?;
    // The question can stay open for minutes. Only a line that the person saw is completed.
    if unfinished(home).map_err(refused)? != shown {
        return Err(failed(&CommandError {
            code: "DECISION_LOG_CHANGED".to_owned(),
            message:
                "The log changed while Molly asked. Nothing was recorded. Run the command again."
                    .to_owned(),
        }));
    }
    record(home, &person, prepared).map_err(|failure| failed(&failure))
}

/// What the person confirms. A decision whose write did not finish comes first, because recording
/// this one makes that one count too.
pub(crate) fn summary(unfinished: Option<&Record>, prepared: &Prepared) -> String {
    match unfinished {
        None => prepared.summary.clone(),
        Some(record) => format!(
            "The write of an earlier decision did not finish: {} by {} at {}. This also completes it:\n{}\nStop here if you did not make that decision, and run molly-gate audit.\n\n{}",
            record.id,
            record.by["name"].as_str().unwrap_or("an unknown person"),
            record.at,
            record.body,
            prepared.summary
        ),
    }
}

/// Run one command line (without the program name).
pub fn run(words: &[String]) -> Outcome {
    let Some((command, words)) = words.split_first() else {
        return Outcome {
            code: 2,
            stdout: None,
            stderr: HELP.to_owned(),
        };
    };
    let args = match parse(words) {
        Ok(args) => args,
        Err(message) => return usage(&message),
    };
    let result = match command.as_str() {
        "approve-auto-lock" => approve_auto_lock(&args),
        "lock-test" => lock_test(&args),
        "approve" => approve(&args),
        "decide" => decide(&args),
        "pin-tier" => pin_tier(&args),
        "confirm-mapping" => confirm_mapping(&args),
        "project-decision" => project_decision(&args),
        "check" => check(&args),
        "approve-and-land" => approve_and_land(&args),
        "audit" => audit(&args),
        "show" => show(&args, crate::witness::check),
        _ => Err(usage(&format!("Unknown command {command}."))),
    };
    result.unwrap_or_else(|outcome| outcome)
}

fn bad(message: String) -> Outcome {
    usage(&message)
}

fn approve_auto_lock(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&["--by", "--reason"]).map_err(bad)?;
    let home = user_home()?;
    approve_auto_lock_in(args, home)
}

fn approve_auto_lock_in(args: &Args, home: GateHome) -> Result<Outcome, Outcome> {
    let relaxed = crate::log::person_check_relaxed(&home)
        .map_err(|failure| failed(&CommandError::from(failure)))?;
    let reason = args
        .one("--reason")
        .unwrap_or("Approved automatic step-4 test locking for the local Molly runner.")
        .trim()
        .to_owned();
    let summary = format!(
        "Approve automatic step-4 test locking in {}/settings.json.\nReason: {reason}\nThe runner may lock tests it authors via `molly-gate lock-test --auto`; locked tests remain immutable once locked.",
        home.dir().display()
    );
    let person = Person::confirm(args.one("--by"), &summary, relaxed)
        .map_err(|refused| not_a_person(&refused))?;
    let approved_at = crate::time::rfc3339(now_ms());
    let config = crate::log::AutoLockConfig {
        approved_by: person.name().to_owned(),
        approved_at: approved_at.clone(),
        reason: Some(reason.clone()),
    };
    let path = crate::log::write_auto_lock_config(&home, &config)
        .map_err(|failure| failed(&CommandError::from(failure)))?;
    Ok(Outcome {
        code: 0,
        stderr: format!(
            "Approved automatic test locking for {} at {} in {}.\n",
            config.approved_by,
            config.approved_at,
            path.display()
        ),
        stdout: Some(json!({
            "status": "approved",
            "settings_path": path.to_string_lossy(),
            "approved_by": config.approved_by,
            "approved_at": approved_at,
            "reason": reason,
        })),
    })
}

fn lock_test(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&[
        "--task",
        "--test",
        "--reason",
        "--by",
        "--timeout-s",
        "--auto",
    ])
    .map_err(bad)?;
    let timeout = match args.one("--timeout-s") {
        Some(text) => text
            .parse::<u64>()
            .ok()
            .filter(|seconds| (1..=3600).contains(seconds))
            .ok_or_else(|| usage("--timeout-s is 1 to 3600."))?,
        None => 600,
    };
    let auto = args.flag("--auto");
    let request = LockRequest {
        task_file: PathBuf::from(args.required("--task").map_err(bad)?),
        test: args.required("--test").map_err(bad)?.to_owned(),
        reason: args
            .one("--reason")
            .unwrap_or(if auto {
                "Auto-locked step-4 RED test under recorded auto_lock approval."
            } else {
                "Human approved the Pest test as the locked acceptance test."
            })
            .to_owned(),
        command: args.rest.clone(),
        timeout: Duration::from_secs(timeout),
    };
    let home = user_home()?;
    let lock = if auto {
        let record = crate::commands::record_auto_lock(&home, &request).map_err(|failure| {
            if failure.code == "AUTO_LOCK_NOT_APPROVED" {
                Outcome {
                    code: EXIT_NOT_A_PERSON,
                    stdout: Some(json!({
                        "status": "error",
                        "code": failure.code,
                        "message": failure.message,
                    })),
                    stderr: format!("{}\n", failure.message),
                }
            } else {
                failed(&failure)
            }
        })?;
        lock_output(&record)
    } else {
        let prepared = prepare_lock(&home, &request).map_err(|failure| failed(&failure))?;
        let records = confirm_and_record(&home, args.one("--by"), prepared)?;
        lock_output(&records[0])
    };
    Ok(Outcome {
        code: 0,
        stderr: format!(
            "Locked {} at {}. No run may change that file.\n",
            lock["test_path"].as_str().unwrap_or_default(),
            lock["digest"].as_str().unwrap_or_default()
        ),
        stdout: Some(lock),
    })
}

fn approve(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&[
        "--task",
        "--run-id",
        "--verdict",
        "--evidence",
        "--without-pass",
        "--by",
    ])
    .map_err(bad)?;
    let task_file = PathBuf::from(args.required("--task").map_err(bad)?);
    let run_id = args.required("--run-id").map_err(bad)?;
    // An approval is bound to the run's PASS, or says out loud that it is not.
    match (args.one("--verdict").is_some(), args.flag("--without-pass")) {
        (false, false) => {
            return Err(usage(
                "Give --verdict <evidence>/<run-id>/verdict.json, or --without-pass to approve without Molly's PASS.",
            ));
        }
        (true, true) => return Err(usage("Give --verdict or --without-pass, not both.")),
        _ => {}
    }
    if args.one("--verdict").is_some() != args.one("--evidence").is_some() {
        return Err(usage(
            "Give --evidence <dir> with --verdict: the evidence root the run wrote to, so the gate knows the verdict is the run's own.",
        ));
    }
    let home = user_home()?;
    let prepared = prepare_approval(
        &home,
        &task_file,
        run_id,
        args.one("--verdict")
            .zip(args.one("--evidence"))
            .map(|(file, evidence)| VerdictAt {
                evidence: Path::new(evidence),
                file: Path::new(file),
            }),
    )
    .map_err(|failure| failed(&failure))?;
    let records = confirm_and_record(&home, args.one("--by"), prepared)?;
    let record = &records[0];
    Ok(Outcome {
        code: 0,
        stdout: Some(json!({
            "task_id": record.body["task_id"],
            "run_id": record.body["run_id"],
            "approved": true,
            "digest": record.body["digest"],
            "decision_id": record.id,
            "approved_by": record.by["name"],
            "approved_at": record.at,
        })),
        stderr: format!(
            "Recorded approval {} for run {run_id}. Molly did not open a pull request.\n",
            record.id
        ),
    })
}

fn decide(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&["--item", "--choice", "--note", "--by"])
        .map_err(bad)?;
    let choice = args.required("--choice").map_err(bad)?;
    let home = user_home()?;
    let prepared = prepare_choice(&home, &args.all("--item"), choice, args.one("--note"))
        .map_err(|failure| failed(&failure))?;
    let records = confirm_and_record(&home, args.one("--by"), prepared)?;
    Ok(Outcome {
        code: 0,
        stdout: Some(json!({
            "decisions": records.iter().map(|record| json!({
                "decision_id": record.id,
                "item": record.body["item"],
                "choice": record.body["choice"],
            })).collect::<Vec<_>>(),
        })),
        stderr: String::new(),
    })
}

fn pin_tier(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&["--task", "--tier", "--reason", "--by"])
        .map_err(bad)?;
    let task_file = PathBuf::from(args.required("--task").map_err(bad)?);
    let tier = args.required("--tier").map_err(bad)?;
    let home = user_home()?;
    let prepared = crate::commands::prepare_pin(&home, &task_file, tier, args.one("--reason"))
        .map_err(|failure| failed(&failure))?;
    let records = confirm_and_record(&home, args.one("--by"), prepared)?;
    let record = &records[0];
    Ok(Outcome {
        code: 0,
        stdout: Some(json!({
            "tier": record.body["tier"],
            "pinned_by": record.by["name"],
            "decision_id": record.id,
            "reason": record.body["reason"],
        })),
        stderr: "Put this object in the hand-off as pinned_tier.\n".to_owned(),
    })
}

fn confirm_mapping(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&["--task", "--by"]).map_err(bad)?;
    let task_file = PathBuf::from(args.required("--task").map_err(bad)?);
    let home = user_home()?;
    let prepared =
        crate::commands::prepare_mapping(&home, &task_file).map_err(|failure| failed(&failure))?;
    let records = confirm_and_record(&home, args.one("--by"), prepared)?;
    let record = &records[0];
    Ok(Outcome {
        code: 0,
        stdout: Some(json!({
            "decision_id": record.id,
            "person": record.by["name"],
            "native_files": record.body["native_files"],
        })),
        stderr: String::new(),
    })
}

fn project_decision(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&["--workspace", "--title", "--body", "--task", "--by"])
        .map_err(bad)?;
    let workspace = PathBuf::from(args.required("--workspace").map_err(bad)?);
    let home = user_home()?;
    let prepared = prepare_project_decision(
        &home,
        &workspace,
        args.one("--title").unwrap_or_default(),
        args.one("--body").unwrap_or_default(),
        args.one("--task"),
        &date(now_ms()),
    )
    .map_err(|failure| failed(&failure))?;
    let records = confirm_and_record(&home, args.one("--by"), prepared)?;
    let record = &records[0];
    Ok(Outcome {
        code: 0,
        stdout: Some(json!({
            "path": workspace.join(record.body["file"].as_str().unwrap_or_default()).to_string_lossy(),
            "title": record.body["title"],
            "decision_id": record.id,
        })),
        stderr: "Decision saved. Commit that file if the project should keep it.\n".to_owned(),
    })
}

fn check(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&["--task", "--handoff", "--approval", "--run-id"])
        .map_err(bad)?;
    check_in(args, &user_home()?)
}

/// `molly-gate check` over `home`. The command passes the account's own gate folder and takes
/// none from its caller; tests pass a scratch one.
pub(crate) fn check_in(args: &Args, home: &GateHome) -> Result<Outcome, Outcome> {
    let home = home.clone();
    let task_file = PathBuf::from(args.required("--task").map_err(bad)?);
    let task = TaskFacts::read(&task_file).map_err(|text| Outcome {
        code: 1,
        stdout: Some(json!({"status": "error", "code": "TASK_INVALID", "message": text})),
        stderr: format!("{text}\n"),
    })?;
    let result = if args.flag("--approval") {
        let run_id = args.required("--run-id").map_err(bad)?;
        check_approval_in(&home, &task, &task_file, run_id)
    } else if let Some(handoff) = args.one("--handoff") {
        let document: Value = std::fs::read(handoff)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or_else(|| usage("--handoff is not a readable JSON file."))?;
        check_handoff_in(&home, &document, &task_file)
    } else {
        check_before_run_in(&home, &task, &task_file)
    };
    Ok(match result {
        Ok(pass) => Outcome {
            code: 0,
            stdout: Some(pass.to_json()),
            stderr: String::new(),
        },
        Err(refusal) => {
            let mut document = refusal.to_json();
            document["gate_home"] = json!(home.real_dir().to_string_lossy());
            Outcome {
                code: EXIT_GATE_REFUSED,
                stderr: format!("{}\n", refusal.message),
                stdout: Some(document),
            }
        }
    })
}

fn not_a_person(refused: &crate::person::NotAPerson) -> Outcome {
    Outcome {
        code: EXIT_NOT_A_PERSON,
        stdout: Some(
            json!({"status": "refused", "code": refused.code, "message": refused.message}),
        ),
        stderr: format!("{refused}\n"),
    }
}

fn landing_failed(failure: LandingError) -> Outcome {
    match failure {
        LandingError::Refused(refusal) => Outcome {
            code: EXIT_GATE_REFUSED,
            stderr: format!("{}\n", refusal.message),
            stdout: Some(refusal.to_json()),
        },
        LandingError::Failed(error) => failed(&error),
    }
}

/// Lifecycle stage 14, owned by a person: check the approval, build the commit from the
/// approved bytes, ask the person, then move the branch. Nothing is recorded in the log.
fn approve_and_land(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&[
        "--task",
        "--run-id",
        "--message",
        "--author-name",
        "--author-email",
        "--without-pass",
        "--by",
    ])
    .map_err(bad)?;
    let task_file = PathBuf::from(args.required("--task").map_err(bad)?);
    let run_id = args.required("--run-id").map_err(bad)?;
    let message = args.required("--message").map_err(bad)?;
    let author = (
        args.required("--author-name").map_err(bad)?,
        args.required("--author-email").map_err(bad)?,
    );
    // An agent session is refused before anything is read or built.
    crate::person::refuse_agent_environment(std::env::vars_os().map(|(key, _)| key))
        .map_err(|refused| not_a_person(&refused))?;
    let home = user_home()?;
    let plan = prepare_landing_in(
        &home,
        &task_file,
        run_id,
        message,
        author,
        args.flag("--without-pass"),
    )
    .map_err(landing_failed)?;
    let relaxed = crate::log::person_check_relaxed(&home)
        .map_err(|failure| failed(&CommandError::from(failure)))?;
    let person = Person::confirm(args.one("--by"), &plan.summary, relaxed)
        .map_err(|refused| not_a_person(&refused))?;
    let landed = land(&person, &plan).map_err(landing_failed)?;
    Ok(Outcome {
        code: 0,
        stderr: format!(
            "Landed approval {} on {} at {}. The index was left as it was; git reset -q makes it match the landed commit without touching files.\n",
            plan.approval_id, plan.branch, plan.commit
        ),
        stdout: Some(landed),
    })
}

fn read_only_home(args: &Args) -> Result<GateHome, Outcome> {
    match args.one("--gate-home") {
        Some(dir) => Ok(GateHome::at(dir)),
        None => user_home(),
    }
}

/// What `audit` finds wrong with one record that the chain itself does not show: a person
/// command always records an ancestry and a terminal code, so a record without them was not
/// written by molly-gate as released. `show` reports the same findings.
fn findings(record: &crate::log::Record) -> Vec<&'static str> {
    let confirmation_ok = match record.by["confirmation"].as_str() {
        Some("tty_code" | "tty_code_relaxed") => true,
        Some("auto_lock") => record.kind == "test_lock",
        _ => false,
    };
    let unattested = record.by["ancestry"].as_array().is_none_or(Vec::is_empty) || !confirmation_ok;
    if unattested {
        vec!["not_attested"]
    } else {
        Vec::new()
    }
}

fn audit(args: &Args) -> Result<Outcome, Outcome> {
    args.only(&["--gate-home", "--witness"]).map_err(bad)?;
    let home = read_only_home(args)?;
    let log = match read(&home) {
        Ok(log) => log,
        Err(failure) => {
            return Ok(Outcome {
                code: EXIT_TAMPERED,
                stdout: Some(json!({"status": "tampered", "message": failure.to_string()})),
                stderr: format!("{failure}\n"),
            });
        }
    };
    let mut document = json!({
        "status": "ok",
        "gate_home": home.real_dir().to_string_lossy(),
        "decisions": log.records.len(),
        "head": log.head.as_ref().map(|(seq, sha)| json!({"seq": seq, "sha256": sha})),
    });
    let mut code = 0;
    let flags: Vec<Value> = log
        .records
        .iter()
        .flat_map(|record| {
            findings(record)
                .into_iter()
                .map(|finding| json!({"decision_id": record.id, "finding": finding}))
        })
        .collect();
    if !flags.is_empty() {
        code = EXIT_TAMPERED;
        document["status"] = json!("flagged");
    }
    document["flags"] = json!(flags);
    let relaxed: Vec<&str> = log
        .records
        .iter()
        .filter(|record| record.by["confirmation"] == json!("tty_code_relaxed"))
        .map(|record| record.id.as_str())
        .collect();
    document["relaxed_person_check"] = json!(relaxed);
    let auto_locked: Vec<&str> = log
        .records
        .iter()
        .filter(|record| record.by["confirmation"] == json!("auto_lock"))
        .map(|record| record.id.as_str())
        .collect();
    document["auto_locked"] = json!(auto_locked);
    if args.flag("--witness") {
        let findings = crate::witness::check(&log);
        if !findings.is_empty() {
            code = EXIT_TAMPERED;
            document["status"] = json!("witness_mismatch");
        }
        document["witness"] = json!(findings);
    }
    Ok(Outcome {
        code,
        stdout: Some(document),
        stderr: String::new(),
    })
}

/// `molly-gate show`. With `--witness`, `witness` compares the log with the system log, as
/// `audit --witness` does, and each record it names gets the flag `witness_mismatch`; a finding
/// that names no record (`witness_unreadable`) flags the whole document. Without `--witness`
/// the witness is not read: a reader that needs it runs `audit --witness`.
pub(crate) fn show(
    args: &Args,
    witness: impl Fn(&crate::log::Log) -> Vec<Value>,
) -> Result<Outcome, Outcome> {
    args.only(&["--gate-home", "--id", "--witness"])
        .map_err(bad)?;
    let home = read_only_home(args)?;
    let log = read(&home).map_err(|failure| Outcome {
        code: EXIT_TAMPERED,
        stdout: Some(json!({"status": "tampered", "message": failure.to_string()})),
        stderr: format!("{failure}\n"),
    })?;
    let witnessed: Option<Vec<Value>> = args.flag("--witness").then(|| witness(&log));
    let unreadable = witnessed.as_ref().is_some_and(|found| {
        found
            .iter()
            .any(|finding| finding.get("decision_id").is_none())
    });
    let findings = |record: &crate::log::Record| {
        let mut flags = findings(record);
        if witnessed.as_ref().is_some_and(|found| {
            found
                .iter()
                .any(|finding| finding["decision_id"] == json!(record.id))
        }) {
            flags.push("witness_mismatch");
        }
        flags
    };
    let with_witness = |mut document: Value, flagged: &mut Vec<&'static str>| {
        if let Some(found) = &witnessed {
            document["witness"] = json!(found);
            if unreadable {
                flagged.push("witness_mismatch");
            }
        }
        if !flagged.is_empty() {
            document["status"] = json!("flagged");
        }
        document
    };
    // One verified record, for a reader (Merry) that should not parse the log itself.
    if let Some(id) = args.one("--id") {
        let Some(record) = log.find(id) else {
            return Ok(Outcome {
                code: 1,
                stdout: Some(json!({"status": "not_found", "decision_id": id})),
                stderr: format!("No decision {id} in the verified log.\n"),
            });
        };
        let flags = findings(record);
        let mut document = json!({
            "status": if flags.is_empty() { "ok" } else { "flagged" },
            "decision": {
                "id": record.id, "seq": record.seq, "kind": record.kind, "at": record.at,
                "by": record.by, "body": record.body, "sha256": record.sha256,
                "relaxed_person_check": record.by["confirmation"] == json!("tty_code_relaxed"),
                "flags": flags,
            },
        });
        if record.kind == "test_lock" {
            document["test_lock"] = crate::commands::lock_output(record);
        }
        let mut flags = flags;
        let document = with_witness(document, &mut flags);
        return Ok(flagged_or_ok(document, &flags));
    }
    // The same findings as audit, on each record listed: a reader that runs only show is told.
    let mut flagged: Vec<&'static str> = Vec::new();
    let decisions: Vec<Value> = log
        .records
        .iter()
        .map(|record| {
            let flags = findings(record);
            flagged.extend(&flags);
            json!({
                "id": record.id, "kind": record.kind, "at": record.at,
                "by": record.by["name"], "confirmation": record.by["confirmation"],
                "body": record.body, "flags": flags,
            })
        })
        .collect();
    let document = json!({
        "status": if flagged.is_empty() { "ok" } else { "flagged" },
        "decisions": decisions,
        "choices": crate::choice::latest(&log).into_iter().map(|(_, value)| value).collect::<Vec<_>>(),
    });
    let document = with_witness(document, &mut flagged);
    Ok(flagged_or_ok(document, &flagged))
}

/// Exit 7 with the document when any record shown is flagged, as `audit` exits; 0 otherwise.
fn flagged_or_ok(document: Value, flags: &[&str]) -> Outcome {
    if flags.is_empty() {
        return Outcome {
            code: 0,
            stdout: Some(document),
            stderr: String::new(),
        };
    }
    Outcome {
        code: EXIT_TAMPERED,
        stdout: Some(document),
        stderr: format!(
            "A decision shown is flagged ({}). Run molly-gate audit --witness.\n",
            flags.join(", ")
        ),
    }
}

#[cfg(test)]
mod auto_lock_approval_tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn approve_auto_lock_refuses_non_person_invocation() {
        const CHILD: &str = "MOLLY_TEST_ISOLATED_AUTO_LOCK";
        if std::env::var_os(CHILD).is_none() {
            // A separate process makes this a non-person invocation even in a person's terminal.
            // The refusal marker can only take authority away.
            let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cli::auto_lock_approval_tests::approve_auto_lock_refuses_non_person_invocation",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("MOLLY_GATE_REFUSE", "1")
            .output()
            .unwrap();
            assert!(
                output.status.success(),
                "stdout: {}\nstderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        let root = std::env::temp_dir().join(format!(
            "molly-gate-isolated-auto-lock-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let gate = root.join("gate");
        let out = approve_auto_lock_in(
            &parse(&["--by".to_owned(), "Mary".to_owned()]).unwrap(),
            GateHome::at(&gate),
        )
        .unwrap_or_else(|outcome| outcome);
        let wrote = gate.exists();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(out.code, EXIT_NOT_A_PERSON, "stderr: {}", out.stderr);
        assert!(!wrote, "a refused approval must not write the gate home");
    }
}
