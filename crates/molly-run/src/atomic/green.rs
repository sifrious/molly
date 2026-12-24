//! What an atomic task changes about the actions of [`next`](crate::next::next): a request over
//! the budget is refused, the code of an attempt is applied once, and a conclusion holds only
//! when the verified diff kept the locked test contract. None of it can turn a verdict into
//! `PASS`; it can only take one away.

use std::collections::BTreeMap;

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use super::effect::{self, Effect};
use super::gate::{differing, ended, lock, map};
use crate::command::Command;
use crate::next::{Action, Conclusion};
use crate::plan::Plan;
use crate::prompt::new_contents;
use crate::reply::Reply;
use crate::{Task, view};

/// What the run does instead of `action` in an atomic task: a model request over the budget
/// ends the run, and a conclusion is checked against the test lock. Other actions, and every
/// action of a workflow without RED, stay as they are.
#[must_use]
pub fn guard(plan: &Plan, entries: &[Value], action: Action) -> Action {
    if !plan.inputs.workflow.requires_red() {
        return action;
    }
    match action {
        Action::Ask { .. } if exhausted(plan, entries).is_some() => {
            Action::Conclude(conclude(plan, entries, last_verdict(entries)))
        }
        Action::Conclude(conclusion) => Action::Conclude(conclude(plan, entries, conclusion)),
        other => other,
    }
}

/// The conclusion of an atomic task: the verdict of the verifier, unless the verified diff
/// broke the test lock, and with the budget named when it ran out without a `PASS`.
#[must_use]
pub fn conclude(plan: &Plan, entries: &[Value], conclusion: Conclusion) -> Conclusion {
    if !plan.inputs.workflow.requires_red() {
        return conclusion;
    }
    let Conclusion { mut verdict, diff } = conclusion;
    let problems = green_problems(plan, entries, &diff);
    if !problems.is_empty() {
        verdict = violated(verdict, problems);
    }
    if verdict["outcome"] != "PASS" {
        if let Some(blocker) = exhausted(plan, entries) {
            add_blocker(&mut verdict, blocker);
        }
    }
    Conclusion { verdict, diff }
}

/// Why no further model request may be sent: every request that was sent counts, also one that
/// was lost with its process. `None` while the budget lasts.
#[must_use]
pub fn exhausted(plan: &Plan, entries: &[Value]) -> Option<String> {
    let sent = entries
        .iter()
        .filter(|entry| {
            entry["phase"].as_str() == Some("intent")
                && matches!(Command::parse(entry), Some(Command::ModelRequest { .. }))
        })
        .count();
    let limit = plan.inputs.workflow.max_attempts();
    (sent >= limit).then(|| {
        format!("budget_exhausted: {sent} of {limit} model requests sent, lost requests included")
    })
}

/// The apply of `code`: the attempt whose reply holds it, and its digest.
#[must_use]
pub fn apply_effect(plan: &Plan, entries: &[Value], code: &str) -> Effect {
    let replies: Vec<(usize, &Value)> = view::since_base(entries)
        .iter()
        .filter(|entry| entry["phase"].as_str() == Some("result"))
        .filter_map(|entry| match Command::parse(entry) {
            Some(Command::ModelRequest { attempt, .. }) => Some((attempt, &entry["result"])),
            _ => None,
        })
        .collect();
    let holds_code = |reply: &Value| match Reply::of(reply) {
        Reply::Code(found) => new_contents(&plan.inputs.task, &plan.pack, found) == code,
        _ => false,
    };
    let attempt = replies
        .iter()
        .rev()
        .find(|(_, reply)| holds_code(reply))
        .or(replies.last())
        .map_or(1, |(attempt, _)| *attempt);
    Effect::Apply {
        attempt,
        code_sha256: sha256_hex(code.as_bytes()),
    }
}

/// The diff that an earlier apply of exactly this effect recorded on this base. A run that has
/// it does not apply the code again.
#[must_use]
pub fn applied(entries: &[Value], effect: &Effect) -> Option<String> {
    effect::receipt(view::since_base(entries), effect)
        .and_then(|entry| entry["result"]["diff"].as_str())
        .map(str::to_owned)
}

/// The paths that a diff changes, from its `diff --git a/<path> b/<path>` lines.
#[must_use]
pub fn diff_paths(diff: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in diff.lines() {
        let Some(rest) = line.strip_prefix("diff --git a/") else {
            continue;
        };
        match rest.split_once(" b/") {
            Some((before, after)) => {
                paths.push(before.to_owned());
                if after != before {
                    paths.push(after.to_owned());
                }
            }
            None => paths.push(rest.to_owned()),
        }
    }
    paths
}

/// How the run ends when the budget ran out: with the last verdict on this base, or without any.
fn last_verdict(entries: &[Value]) -> Conclusion {
    let last = view::since_base(entries).iter().rev().find(|entry| {
        entry["phase"].as_str() == Some("result")
            && matches!(Command::parse(entry), Some(Command::Verify { .. }))
    });
    match last {
        Some(entry) => Conclusion {
            verdict: entry["result"]["verdict"].clone(),
            diff: entry["result"]["diff"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        },
        None => ended("NOT_RUN", vec!["no_valid_patch".to_owned()], String::new()),
    }
}

/// Why the verified diff does not keep the test lock. Empty when nothing was verified.
fn green_problems(plan: &Plan, entries: &[Value], diff: &str) -> Vec<String> {
    if diff.is_empty() {
        return Vec::new();
    }
    let since = view::since_base(entries);
    let Some(lock) = lock(since, &plan.base) else {
        return vec!["test_lock_violated: no test lock was recorded for this base".to_owned()];
    };
    let locked = map(&lock["protected_sha256"]);
    let mut problems = path_problems(&plan.inputs.task, diff);
    match verification(since, diff) {
        Some(result) => problems.extend(receipt_problems(lock, &locked, result, diff)),
        None => problems.push(
            "test_lock_violated: no verification receipt is about the concluded diff".to_owned(),
        ),
    }
    problems
}

/// A diff may change authorized files only, and never a protected one.
fn path_problems(task: &Task, diff: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for path in diff_paths(diff) {
        let protected = task
            .protected
            .iter()
            .any(|entry| molly_verify::matches_entry(entry, &path));
        if protected {
            problems.push(format!(
                "test_lock_violated: the diff changes the protected file {path}"
            ));
        } else if !task.authorized_files.contains(&path) {
            problems.push(format!(
                "unauthorized_file: the diff changes {path}, which authorized_files does not name"
            ));
        }
    }
    problems
}

/// The result of the last verification of exactly this diff on this base.
fn verification<'a>(entries: &'a [Value], diff: &str) -> Option<&'a Value> {
    entries
        .iter()
        .rev()
        .find(|entry| {
            entry["phase"].as_str() == Some("result")
                && matches!(Command::parse(entry), Some(Command::Verify { .. }))
                && entry["result"]["diff"].as_str() == Some(diff)
        })
        .map(|entry| &entry["result"])
}

/// Whether the verdict is about the locked base and this diff, the protected files at GREEN are
/// the locked ones, and a `PASS` checked their integrity itself.
fn receipt_problems(
    lock: &Value,
    locked: &BTreeMap<String, Option<String>>,
    result: &Value,
    diff: &str,
) -> Vec<String> {
    let verdict = &result["verdict"];
    let mut problems = Vec::new();
    if let Some(base) = verdict["frozen_base"].as_str() {
        if Some(base) != lock["base"].as_str() {
            problems.push(format!(
                "test_lock_violated: the verdict is about the base {base}, and the lock about {}",
                lock["base"]
            ));
        }
    }
    if let Some(verified) = verdict["diff_sha256"].as_str() {
        if verified != sha256_hex(diff.as_bytes()) {
            problems.push("test_lock_violated: the verdict is about another diff".to_owned());
        }
    }
    let at_green = map(&result["protected_sha256"]);
    if &at_green != locked {
        problems.push(format!(
            "test_lock_violated: at GREEN these protected files differ from the lock: {}",
            differing(locked, &at_green).join(", ")
        ));
    }
    let integrity = verdict["checks"].as_array().is_some_and(|checks| {
        checks
            .iter()
            .any(|check| check["check"] == "protected_integrity" && check["result"] == "pass")
    });
    if verdict["outcome"] == "PASS" && !integrity {
        problems.push(
            "test_lock_violated: the PASS has no protected_integrity check of the verifier"
                .to_owned(),
        );
    }
    problems
}

/// The verdict with the lock's problems: `FAIL`, and the verifier's own outcome kept beside it.
fn violated(verdict: Value, problems: Vec<String>) -> Value {
    let mut verdict = match verdict {
        Value::Object(_) => verdict,
        _ => json!({}),
    };
    let original = verdict["outcome"].clone();
    verdict["verifier_outcome"] = original;
    verdict["outcome"] = json!("FAIL");
    for problem in problems {
        add_blocker(&mut verdict, problem);
    }
    verdict
}

fn add_blocker(verdict: &mut Value, blocker: String) {
    if !verdict.is_object() {
        *verdict = json!({"outcome": "NOT_RUN"});
    }
    match verdict.get_mut("blockers").and_then(Value::as_array_mut) {
        Some(blockers) => {
            if !blockers
                .iter()
                .any(|known| known.as_str() == Some(&blocker))
            {
                blockers.push(json!(blocker));
            }
        }
        None => verdict["blockers"] = json!([blocker]),
    }
}
