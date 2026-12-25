//! What an atomic task needs before the model is asked, decided from the journal: the record of
//! the context, a meaningful RED on the unpatched base, and a locked, approved test contract.
//! And what the processes before this one began and never finished.

use std::collections::BTreeMap;

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use super::effect::{self, Effect};
use super::workflow;
use crate::command::Command;
use crate::dispatch::Boundary;
use crate::next::{Conclusion, hopeless};
use crate::plan::Plan;
use crate::view;

/// The one thing an atomic task needs now, before [`next`](crate::next::next) is asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Gate {
    /// Record the context that the model gets on this base.
    Context,
    /// Append this entry: an earlier process began an effect or a verification and died before
    /// its result.
    Settle(Value),
    /// Run the RED verification of the base.
    Red(Effect),
    /// Record what RED proved about each pinned test of a workflow (`workflow/red.json`).
    RedRecord,
    /// Lock the protected files at the base.
    Lock,
    /// Freeze the contract of a workflow over its RED record (`workflow/contract.json`).
    Freeze,
    /// Approve the frozen contract at the workflow's boundary (`workflow/approval.json`).
    Approve,
    /// Stop at the human boundary: no consent approves the frozen contract. Nothing is
    /// implemented and the model is not asked.
    Await,
    /// Record that the implementation of a workflow starts.
    Implement,
    /// The run ends here, before anything else is asked or applied.
    Refuse(Conclusion),
    /// Nothing is missing: the run goes on with `next`.
    Open,
}

/// How often one effect or one verification may be lost with its process. A run that loses it
/// again stops with `NOT_RUN` instead of starting it a third time.
pub const MAX_LOST: usize = 2;

/// What an atomic task needs now. A workflow without `verification.red` needs nothing, unless its
/// task is a single dispatch.
#[must_use]
pub fn gate(plan: &Plan, entries: &[Value]) -> Gate {
    if !super::applies(plan) {
        return Gate::Open;
    }
    if let Some(entry) = unsettled(entries, plan.epoch) {
        return Gate::Settle(entry);
    }
    if let Some(entry) = workflow::owed_response(entries) {
        return Gate::Settle(entry);
    }
    if let Some(refusal) = lost_too_often(entries) {
        return Gate::Refuse(refusal);
    }
    // `next` ends such a run with its own blockers, before anything is sent.
    if !hopeless(plan).is_empty() {
        return Gate::Open;
    }
    let since = view::since_base(entries);
    if context(since, &plan.base).is_none() {
        return Gate::Context;
    }
    let red = Effect::Red {
        base: plan.base.clone(),
    };
    let Some(receipt) = effect::receipt(since, &red) else {
        return Gate::Red(red);
    };
    let verdict = &receipt["result"]["verdict"];
    let dispatch = plan.inputs.task.workflow.as_ref();
    // A dispatch judges RED by its own record. Only a RED in which nothing ran ends it before that.
    if dispatch.is_none() || verdict["red"]["reason"] == "red_not_run" {
        if let Some(refusal) = red_refusal(verdict) {
            return Gate::Refuse(refusal);
        }
    }
    if dispatch.is_some() {
        match workflow::red(since) {
            None => return Gate::RedRecord,
            Some(entry) if entry["phase"] == "red_not_proven" => {
                return Gate::Refuse(workflow::not_proven(plan, entry));
            }
            Some(_) => {}
        }
    }
    let Some(lock) = lock(since, &plan.base) else {
        return Gate::Lock;
    };
    let problems = lock_problems(lock);
    if !problems.is_empty() {
        return Gate::Refuse(ended("NOT_RUN", problems, String::new()));
    }
    if let Some(dispatch) = dispatch {
        if workflow::frozen(since).is_none() {
            return Gate::Freeze;
        }
        if workflow::approved(since).is_none() {
            let approvable =
                dispatch.approval_boundary == Boundary::Fixture || plan.inputs.consent.is_some();
            return if approvable {
                Gate::Approve
            } else {
                Gate::Await
            };
        }
        if workflow::started(since).is_none() {
            return Gate::Implement;
        }
    }
    if let Some(refusal) = apply_refusal(since, lock) {
        return Gate::Refuse(refusal);
    }
    Gate::Open
}

/// The `context_selected` entry of this base, if one was written.
#[must_use]
pub fn context<'a>(entries: &'a [Value], base: &str) -> Option<&'a Value> {
    facts(entries, "context_selected").find(|entry| entry["base"].as_str() == Some(base))
}

/// The `test_locked` entry of this base, if one was written. Only the first counts.
#[must_use]
pub fn lock<'a>(entries: &'a [Value], base: &str) -> Option<&'a Value> {
    facts(entries, "test_locked").find(|entry| entry["base"].as_str() == Some(base))
}

fn facts<'a>(entries: &'a [Value], phase: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    entries
        .iter()
        .filter(move |entry| entry["phase"].as_str() == Some(phase))
}

/// The entry that records the context the model gets: every file by its path and digest, what
/// the budget left out, and one digest over all of it.
#[must_use]
pub fn context_entry(plan: &Plan) -> Value {
    let items: Vec<Value> = plan
        .pack
        .iter()
        .map(|item| {
            json!({
                "path": item.path,
                "lines": item.lines.map(|lines| lines.to_string()),
                "reason": item.reason,
                "sha256": sha256_hex(item.content.as_bytes()),
                "bytes": item.content.len(),
            })
        })
        .collect();
    let context_sha256 = sha256_hex(json!([items, plan.dropped]).to_string().as_bytes());
    json!({
        "phase": "context_selected",
        "base": plan.base,
        "strategy": plan.inputs.workflow.retrieval.strategy,
        "max_context_tokens": plan.inputs.workflow.retrieval.max_context_tokens,
        "items": items,
        "dropped": plan.dropped,
        "context_sha256": context_sha256,
    })
}

/// The immutable test lock: the protected files as this process read them at the base, as the
/// verifier read them at RED, and as somebody approved them in the task. A workflow pins only its
/// protected tests, and the lock names the workflow.
#[must_use]
pub fn lock_entry(plan: &Plan, red: &Value, at_base: &BTreeMap<String, Option<String>>) -> Value {
    let verdict = &red["result"]["verdict"];
    let task = &plan.inputs.task;
    let (approved_by, approved_sha256) = match (&task.workflow, &task.test_contract) {
        (Some(dispatch), _) => (
            Some(format!(
                "workflow {} contract {}",
                dispatch.id, dispatch.contract_sha256
            )),
            Some(dispatch.pinned()),
        ),
        (None, Some(contract)) => (
            Some(contract.approved_by.clone()),
            Some(contract.protected_sha256.clone()),
        ),
        (None, None) => (None, None),
    };
    let red_effect = Effect::Red {
        base: plan.base.clone(),
    };
    let mut entry = json!({
        "phase": "test_locked",
        "base": plan.base,
        "red_id": red_effect.id(&plan.run_id),
        "red_verdict_sha256": sha256_hex(verdict.to_string().as_bytes()),
        "failing_tests": verdict["red"]["failing_tests"],
        "protected_sha256": at_base,
        "verifier_protected_sha256": verdict["protected_sha256"],
        "approved_by": approved_by,
        "approved_sha256": approved_sha256,
        "lock_sha256": sha256_hex(json!(at_base).to_string().as_bytes()),
    });
    if let Some(dispatch) = &task.workflow {
        entry["workflow_id"] = json!(dispatch.id);
    }
    entry
}

/// Why a test lock does not hold, empty when it does: nobody approved it, the approval is about
/// other files or other bytes, or the verifier read other files than this process.
#[must_use]
pub fn lock_problems(lock: &Value) -> Vec<String> {
    let at_base = map(&lock["protected_sha256"]);
    let mut problems = Vec::new();
    if at_base.is_empty() {
        problems.push(
            "test_lock_empty: the base has no protected file, so there is nothing to lock"
                .to_owned(),
        );
    }
    if map(&lock["verifier_protected_sha256"]) != at_base {
        problems.push(format!(
            "test_lock_disagreement: the verifier and the run read different protected files at the base: {}",
            differing(&at_base, &map(&lock["verifier_protected_sha256"])).join(", ")
        ));
    }
    match lock["approved_sha256"].as_object() {
        None => problems.push(format!(
            "test_contract_missing: the task approves no test contract. Approve these protected files in test_contract.protected_sha256 to run it: {}",
            at_base
                .iter()
                .map(|(path, digest)| format!("{path}={}", digest.as_deref().unwrap_or("not a regular file")))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Some(_) => problems.extend(contract_mismatches(
            &at_base,
            &map(&lock["approved_sha256"]),
            lock["workflow_id"].is_string(),
        )),
    }
    problems
}

/// Each file whose bytes at the base are not the approved ones. A workflow pins its protected
/// tests only (`pinned_only`), so another protected file is locked at the base without approval.
fn contract_mismatches(
    at_base: &BTreeMap<String, Option<String>>,
    approved: &BTreeMap<String, Option<String>>,
    pinned_only: bool,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, digest) in at_base {
        match approved.get(path) {
            None if pinned_only => {}
            None => problems.push(format!(
                "test_contract_mismatch: {path} is protected at the base and not in the approved contract"
            )),
            Some(expected) if expected != digest => problems.push(format!(
                "test_contract_mismatch: {path} has SHA-256 {} at the base, and the approved contract says {}",
                digest.as_deref().unwrap_or("none"),
                expected.as_deref().unwrap_or("none")
            )),
            Some(_) => {}
        }
    }
    for path in approved.keys().filter(|path| !at_base.contains_key(*path)) {
        problems.push(format!(
            "test_contract_mismatch: {path} is in the approved contract and not protected at the base"
        ));
    }
    problems
}

/// The paths whose digests differ between two maps, or that only one of them has.
pub(crate) fn differing(
    left: &BTreeMap<String, Option<String>>,
    right: &BTreeMap<String, Option<String>>,
) -> Vec<String> {
    let paths: std::collections::BTreeSet<&String> = left
        .keys()
        .chain(right.keys())
        .filter(|path| left.get(*path) != right.get(*path))
        .collect();
    paths.into_iter().cloned().collect()
}

/// A JSON object of digests as a map. A digest that is no string, such as `null` for a file
/// that is not a regular file, is `None`.
pub(crate) fn map(value: &Value) -> BTreeMap<String, Option<String>> {
    value
        .as_object()
        .map(|object| {
            object
                .iter()
                .map(|(path, digest)| (path.clone(), digest.as_str().map(str::to_owned)))
                .collect()
        })
        .unwrap_or_default()
}

/// The end of a run whose RED does not count, `None` when it does.
fn red_refusal(verdict: &Value) -> Option<Conclusion> {
    if verdict["red"]["meaningful"] == true {
        return None;
    }
    let reason = verdict["red"]["reason"].as_str().unwrap_or("red_not_run");
    let mut blockers = vec![format!("{reason}: {}", explain(reason))];
    if let Some(found) = verdict["blockers"].as_array() {
        blockers.extend(found.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    Some(ended("NOT_RUN", blockers, String::new()))
}

/// What a refused RED means for the task.
fn explain(reason: &str) -> &'static str {
    match reason {
        "red_base_passes" => {
            "the protected tests already pass on the unpatched base, so the task asks for nothing that is missing"
        }
        "red_unconfirmed" => {
            "the commands exit 0 on the unpatched base, and nobody confirmed which tests ran"
        }
        "red_build_failed" => {
            "the tests do not build on the unpatched base, so their failure says nothing about the missing behaviour"
        }
        "red_no_protected_test_failed" => {
            "only tests outside the protected files failed on the unpatched base"
        }
        "red_unreliable" => {
            "a command timed out, hit a limit, left its sandbox or changed a protected file on the unpatched base"
        }
        _ => "the verifier could not run the commands on the unpatched base",
    }
}

/// The end of a run whose apply broke a rule: it went through a link, or the protected files of
/// the candidate are no longer the locked ones. The model's code never reaches the verifier.
fn apply_refusal(entries: &[Value], lock: &Value) -> Option<Conclusion> {
    let locked = map(&lock["protected_sha256"]);
    for entry in effect::results(entries, "apply") {
        let result = &entry["result"];
        let attempt = &entry["inputs"]["attempt"];
        let diff = result["diff"].as_str().unwrap_or_default().to_owned();
        if let Some(refused) = result["refused"].as_str() {
            return Some(ended(
                "FAIL",
                vec![format!("apply_refused: {refused}")],
                diff,
            ));
        }
        let after = map(&result["protected_sha256"]);
        if after != locked {
            let blocker = format!(
                "test_lock_violated: after the apply of attempt {attempt} these protected files differ from the lock: {}",
                differing(&locked, &after).join(", ")
            );
            return Some(ended("FAIL", vec![blocker], diff));
        }
    }
    None
}

/// The end of a run that lost one effect or one verification [`MAX_LOST`] times, `None` while
/// each was lost less often.
fn lost_too_often(entries: &[Value]) -> Option<Conclusion> {
    let mut lost: BTreeMap<String, usize> = BTreeMap::new();
    for entry in entries {
        let what = match entry["phase"].as_str() {
            Some("interrupted") => Effect::parse(entry)
                .map(|effect| format!("the {} effect {}", effect.kind(), effect.inputs())),
            Some("reconciled") => Some(format!(
                "the verification of attempt {} with diff {}",
                entry["attempt"], entry["diff_sha256"]
            )),
            _ => None,
        };
        if let Some(what) = what {
            *lost.entry(what).or_default() += 1;
        }
    }
    let blockers: Vec<String> = lost
        .into_iter()
        .filter(|(_, times)| *times >= MAX_LOST)
        .map(|(what, times)| {
            format!(
                "effect_lost_repeatedly: {what} was lost with its process {times} times, so the run stops instead of starting it again"
            )
        })
        .collect();
    (!blockers.is_empty()).then(|| ended("NOT_RUN", blockers, String::new()))
}

/// The first effect or verification of an earlier process that has neither a result nor an
/// entry that settles it, as the entry that settles it now.
fn unsettled(entries: &[Value], epoch: u64) -> Option<Value> {
    entries.iter().enumerate().find_map(|(index, entry)| {
        if entry["phase"].as_str() != Some("intent") {
            return None;
        }
        let lost_epoch = entry["epoch"].as_u64().filter(|lost| *lost < epoch)?;
        let later = entries.get(index + 1..).unwrap_or_default();
        if let Some(effect) = Effect::parse(entry) {
            let settled = later.iter().any(|later| {
                Effect::parse(later).as_ref() == Some(&effect)
                    && match later["phase"].as_str() {
                        Some("result") => true,
                        Some("interrupted") => later["lost_epoch"].as_u64() == Some(lost_epoch),
                        _ => false,
                    }
            });
            return (!settled).then(|| effect::interrupted(&effect, lost_epoch));
        }
        let Some(Command::Verify {
            attempt,
            diff_sha256,
        }) = Command::parse(entry)
        else {
            return None;
        };
        let settled = later.iter().any(|later| {
            let verified = later["phase"].as_str() == Some("result")
                && Command::parse(later)
                    == Some(Command::Verify {
                        attempt,
                        diff_sha256: diff_sha256.clone(),
                    });
            let reconciled = later["phase"].as_str() == Some("reconciled")
                && later["attempt"].as_u64() == Some(attempt as u64)
                && later["diff_sha256"].as_str() == Some(diff_sha256.as_str())
                && later["lost_epoch"].as_u64() == Some(lost_epoch);
            verified || reconciled
        });
        (!settled).then(|| {
            json!({
                "phase": "reconciled",
                "effect": "verify",
                "attempt": attempt,
                "diff_sha256": diff_sha256,
                "lost_epoch": lost_epoch,
                "note": "The verifier of the lost process works on its own copy, so its verdict is unknown and changed nothing. The diff is verified again.",
            })
        })
    })
}

/// How a run ends before or instead of a verdict.
pub(crate) fn ended(outcome: &str, blockers: Vec<String>, diff: String) -> Conclusion {
    Conclusion {
        verdict: json!({"outcome": outcome, "blockers": blockers}),
        diff,
    }
}
