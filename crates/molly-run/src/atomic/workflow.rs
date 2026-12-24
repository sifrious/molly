//! The stages of a single dispatch (MME-9861), decided from the plan and the journal.
//!
//! A task with a `workflow` section runs as an atomic task, and its journal also records the
//! stages that Burdgen checks, in this order: `red_proven`, `contract_frozen`, `approved`,
//! `implementation_started`, `green_verified` and `receipt_written`. Each of the first three
//! entries carries its stage record, and the evidence bundle writes those records as
//! `workflow/red.json`, `workflow/contract.json` and `workflow/approval.json`. Each record is
//! bound to the one before it by the SHA-256 of its bytes, and `workflow/receipt.json`
//! (`molly.workflow-receipt.v1`) binds all of them with `verdict.json`.
//!
//! A human boundary without consent stops the run after the contract is frozen
//! (`awaiting_approval`), before anything is implemented and before the model is asked. A RED that
//! does not prove what `MollyRedRecord` asks for ends the run as `RED_NOT_PROVEN`. Every model
//! request is bracketed by `model_request` and `model_response` entries with one `request_id`, so a
//! request with no response is an effect that nobody can rule out.

use std::collections::BTreeMap;

use molly_verify::sha256_hex;
use serde_json::{Value, json};

use super::green::diff_paths;
use crate::command::Command;
use crate::dispatch::{Boundary, Consent, Dispatch};
use crate::next::Conclusion;
use crate::plan::Plan;

/// The schema of `workflow/receipt.json`.
pub const RECEIPT_SCHEMA: &str = "molly.workflow-receipt.v1";

/// The journal phases of a finished dispatch, in the order Burdgen checks them.
pub const PHASES: [&str; 6] = [
    "red_proven",
    "contract_frozen",
    "approved",
    "implementation_started",
    "green_verified",
    "receipt_written",
];

/// Every journal phase that only a dispatch writes.
pub const ALL_PHASES: [&str; 11] = [
    "red_proven",
    "red_not_proven",
    "contract_frozen",
    "awaiting_approval",
    "approved",
    "implementation_started",
    "model_request",
    "model_response",
    "green_verified",
    "green_failed",
    "receipt_written",
];

/// The phases whose entry carries a stage record, with the file of the bundle that holds it.
const RECORDS: [(&str, &str); 4] = [
    ("red_proven", "workflow/red.json"),
    ("red_not_proven", "workflow/red.json"),
    ("contract_frozen", "workflow/contract.json"),
    ("approved", "workflow/approval.json"),
];

/// The first entry of one of these phases.
fn first<'a>(entries: &'a [Value], phases: &[&str]) -> Option<&'a Value> {
    entries.iter().find(|entry| {
        entry["phase"]
            .as_str()
            .is_some_and(|phase| phases.contains(&phase))
    })
}

/// The entry that says what RED proved: `red_proven` or `red_not_proven`.
#[must_use]
pub fn red(entries: &[Value]) -> Option<&Value> {
    first(entries, &["red_proven", "red_not_proven"])
}

/// The `contract_frozen` entry.
#[must_use]
pub fn frozen(entries: &[Value]) -> Option<&Value> {
    first(entries, &["contract_frozen"])
}

/// The `approved` entry.
#[must_use]
pub fn approved(entries: &[Value]) -> Option<&Value> {
    first(entries, &["approved"])
}

/// The `implementation_started` entry.
#[must_use]
pub fn started(entries: &[Value]) -> Option<&Value> {
    first(entries, &["implementation_started"])
}

/// Whether the run waits at its boundary: it stopped there and nothing approved it since.
#[must_use]
pub fn awaiting(entries: &[Value]) -> bool {
    first(entries, &["awaiting_approval"]).is_some() && approved(entries).is_none()
}

/// The bytes of a stage record, as the evidence bundle writes it.
#[must_use]
pub fn record_bytes(record: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(record).unwrap_or_default()
}

/// The journal entry of a stage with its record and the digest of the record's bytes.
#[must_use]
pub fn sealed(phase: &str, record: Value) -> Value {
    let record_sha256 = sha256_hex(&record_bytes(&record));
    json!({"phase": phase, "record": record, "record_sha256": record_sha256})
}

/// Whether the digest of a stage entry is the digest of its record. The hash chain covers the last
/// line of a journal only through the line after it.
#[must_use]
pub fn record_intact(entry: &Value) -> bool {
    !RECORDS
        .iter()
        .any(|(phase, _)| entry["phase"].as_str() == Some(phase))
        || entry["record_sha256"].as_str()
            == Some(sha256_hex(&record_bytes(&entry["record"])).as_str())
}

/// The stage records of the journal, each by its file in the bundle.
#[must_use]
pub fn records(entries: &[Value]) -> Vec<(String, Value)> {
    [red(entries), frozen(entries), approved(entries)]
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let phase = entry["phase"].as_str()?;
            let (_, file) = RECORDS.iter().find(|(known, _)| *known == phase)?;
            Some(((*file).to_owned(), entry["record"].clone()))
        })
        .collect()
}

/// `workflow/red.json`: each pinned test with the digest of its bytes at the verification revision
/// and the cases that the independent verifier reported for it, and the RED command with its exit
/// code and times. `outcome` is `RED`; [`red_problems`] decides whether it stays.
#[must_use]
pub fn red_record(
    plan: &Plan,
    dispatch: &Dispatch,
    verdict: &Value,
    at_base: &BTreeMap<String, Option<String>>,
) -> Value {
    let reported = verdict["red"]["files"].as_array();
    let tests: Vec<Value> = dispatch
        .protected_tests
        .iter()
        .map(|pinned| {
            let cases = reported
                .and_then(|files| files.iter().find(|file| file["path"] == *pinned.path))
                .map_or_else(|| json!([]), |file| file["cases"].clone());
            json!({
                "path": pinned.path,
                "sha256": at_base.get(&pinned.path).cloned().flatten(),
                "result": result(&cases),
                "cases": cases,
            })
        })
        .collect();
    json!({
        "stage": "red",
        "workflow_id": dispatch.id,
        "source_revision": dispatch.source_revision,
        "verification_revision": plan.inputs.task.revision,
        "outcome": "RED",
        "tests": tests,
        "command": red_command(verdict),
    })
}

/// What became of one test file: the status of its cases when they all have the same one, such as
/// `failed`, `errored` when one of them errored, `partial` for any other mix, and `not_run` without
/// a case.
fn result(cases: &Value) -> String {
    let statuses: Vec<&str> = cases
        .as_array()
        .map(|cases| {
            cases
                .iter()
                .map(|case| case["status"].as_str().unwrap_or("unknown"))
                .collect()
        })
        .unwrap_or_default();
    match statuses.split_first() {
        None => "not_run".to_owned(),
        Some((first, rest)) if rest.iter().all(|status| status == first) => (*first).to_owned(),
        Some(_) if statuses.contains(&"errored") => "errored".to_owned(),
        Some(_) => "partial".to_owned(),
    }
}

/// The RED command: the first test command that failed on the base, or the first test command.
fn red_command(verdict: &Value) -> Value {
    let commands: Vec<&Value> = verdict["commands"]
        .as_array()
        .map(|commands| {
            commands
                .iter()
                .filter(|record| record["kind"] != "gate")
                .collect()
        })
        .unwrap_or_default();
    let chosen = commands
        .iter()
        .find(|record| record["exit_code"].as_i64().is_some_and(|code| code != 0))
        .or_else(|| commands.first());
    match chosen {
        Some(record) => json!({
            "cmd": record["cmd"],
            "exit_code": record["exit_code"],
            "started_at": record["started_at"],
            "finished_at": record["finished_at"],
        }),
        None => json!({"cmd": [], "exit_code": null, "started_at": null, "finished_at": null}),
    }
}

/// Why a RED record does not prove meaningful RED for this dispatch, by the rule that Burdgen
/// applies to the same bytes (`MollyRedRecord`). Empty when it does. Each problem starts with its
/// code: `red_not_proven`, `test_bytes_mismatch` or `red_record_invalid`.
#[must_use]
pub fn red_problems(plan: &Plan, dispatch: &Dispatch, record: &Value) -> Vec<String> {
    let invalid = |why: &str| format!("red_record_invalid: {why}");
    if record["stage"] != "red" || record["workflow_id"] != *dispatch.id {
        return vec![invalid("it is not the RED record of this workflow")];
    }
    if record["source_revision"] != *dispatch.source_revision
        || record["verification_revision"].as_str() != plan.inputs.task.revision.as_deref()
    {
        return vec![invalid(
            "it was not captured at the original source and verification revisions",
        )];
    }
    let Some(tests) = record["tests"].as_array() else {
        return vec![invalid("it names no list of tests")];
    };
    let pinned = dispatch.pinned();
    let mut problems = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for test in tests {
        let path = test["path"].as_str().unwrap_or_default();
        let Some(digest) = pinned.get(path).filter(|_| !seen.contains(&path)) else {
            problems.push(invalid(
                "it names a test that the contract does not protect, or one twice",
            ));
            continue;
        };
        seen.push(path);
        if test["sha256"].as_str() != Some(digest.as_str()) {
            problems.push(format!(
                "test_bytes_mismatch: RED ran other bytes of the protected test {path} than the contract pins"
            ));
            continue;
        }
        if test["result"] != "failed" {
            problems.push(format!(
                "red_not_proven: the protected test {path} did not fail before implementation ({}), so RED is not meaningful",
                test["result"]
            ));
        }
        problems.extend(case_problems(path, &test["cases"]));
    }
    for path in pinned.keys().filter(|path| !seen.contains(&path.as_str())) {
        problems.push(format!("red_not_proven: RED was not proven for {path}"));
    }
    let command = &record["command"];
    let exit_code = command["exit_code"].as_i64();
    if record["outcome"] != "RED" || !exit_code.is_some_and(|code| (1..=255).contains(&code)) {
        problems.push(format!(
            "red_not_proven: the RED command exited with {}, and only 1 to 255 shows a failure",
            command["exit_code"]
        ));
    }
    let argv = command["cmd"].as_array();
    if argv.is_none_or(|argv| {
        argv.is_empty()
            || argv
                .iter()
                .any(|word| word.as_str().is_none_or(str::is_empty))
    }) {
        problems.push(invalid("it names no RED command"));
    }
    match (
        instant(&command["started_at"]),
        instant(&command["finished_at"]),
    ) {
        (Some(started), Some(finished)) if finished < started => problems.push(invalid(
            "it says that the RED command finished before it started",
        )),
        (Some(_), Some(_)) => {}
        _ => problems.push(invalid(
            "it does not give the start and finish of the RED command as RFC 3339 UTC times",
        )),
    }
    problems
}

/// Why the cases of one test do not show that it failed. One problem of each kind at most.
fn case_problems(path: &str, cases: &Value) -> Vec<String> {
    let Some(cases) = cases.as_array().filter(|cases| !cases.is_empty()) else {
        return vec![format!(
            "red_record_invalid: it names no cases for the protected test {path}"
        )];
    };
    let mut problems = Vec::new();
    if cases.iter().any(|case| {
        case["name"]
            .as_str()
            .is_none_or(|name| name.trim().is_empty())
    }) {
        problems.push(format!(
            "red_record_invalid: it names a case of {path} without a name"
        ));
    }
    if let Some(case) = cases.iter().find(|case| case["status"] != "failed") {
        problems.push(format!(
            "red_not_proven: the case {} of the protected test {path} did not fail before implementation ({})",
            case["name"], case["status"]
        ));
    }
    let described = |case: &Value| {
        case["failure_class"]
            .as_str()
            .is_some_and(|class| !class.trim().is_empty())
            && (case["message"].is_null() || case["message"].is_string())
            && (case["duration_ms"].is_null() || case["duration_ms"].is_u64())
    };
    if let Some(case) = cases
        .iter()
        .find(|case| case["status"] == "failed" && !described(case))
    {
        problems.push(format!(
            "red_record_invalid: it does not say how the case {} of {path} failed",
            case["name"]
        ));
    }
    problems
}

/// An RFC 3339 time in UTC as seconds since 1970 and nanoseconds, or `None` when it is not one:
/// date, `T`, time, 0 to 9 fractional digits, and `Z` or `+00:00`, as `MollyRedRecord` reads it.
#[must_use]
pub fn instant(value: &Value) -> Option<(i64, u32)> {
    let text = value.as_str()?;
    let rest = text
        .strip_suffix('Z')
        .or_else(|| text.strip_suffix("+00:00"))?;
    let (date, time) = rest.split_once('T')?;
    let (clock, fraction) = match time.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (time, None),
    };
    let number = |text: &str, digits: usize| {
        (text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse::<i64>().ok())
            .flatten()
    };
    let mut date = date.split('-');
    let (year, month, day) = (
        number(date.next()?, 4)?,
        number(date.next()?, 2)?,
        number(date.next()?, 2)?,
    );
    let mut clock = clock.split(':');
    let (hour, minute, second) = (
        number(clock.next()?, 2)?,
        number(clock.next()?, 2)?,
        number(clock.next()?, 2)?,
    );
    if date.next().is_some() || clock.next().is_some() {
        return None;
    }
    let nanos = match fraction {
        Some(digits)
            if (1..=9).contains(&digits.len())
                && digits.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            format!("{digits:0<9}").parse::<u32>().ok()?
        }
        Some(_) => return None,
        None => 0,
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day < 1 || day > days_in_month || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    Some((seconds, nanos))
}

/// The days from 1970-01-01 to a date, by Howard Hinnant's `days_from_civil`.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The end of a dispatch whose RED did not prove meaningful RED.
#[must_use]
pub fn not_proven(plan: &Plan, entry: &Value) -> Conclusion {
    let mut blockers: Vec<Value> = entry["problems"].as_array().cloned().unwrap_or_default();
    if blockers.is_empty() {
        blockers.push(json!("red_not_proven: RED did not prove meaningful RED"));
    }
    Conclusion {
        verdict: json!({
            "task": plan.inputs.task.id,
            "outcome": "RED_NOT_PROVEN",
            "blockers": blockers,
            "checks": [],
        }),
        diff: String::new(),
    }
}

/// `workflow/contract.json`: the dispatched contract, frozen over the RED record.
#[must_use]
pub fn frozen_record(plan: &Plan, dispatch: &Dispatch, red_sha256: &str) -> Value {
    let task = &plan.inputs.task;
    json!({
        "stage": "freeze",
        "workflow_id": dispatch.id,
        "frozen": true,
        "contract_sha256": dispatch.contract_sha256,
        "protected_tests": dispatch.pinned(),
        "required_tests": task.required_tests,
        "authorized_files": task.authorized_files,
        "source_revision": dispatch.source_revision,
        "verification_revision": task.revision,
        "red_sha256": red_sha256,
    })
}

/// `workflow/approval.json`: the frozen contract approved at its boundary, by the fixture or by
/// the consent for exactly this contract.
#[must_use]
pub fn approval_record(
    dispatch: &Dispatch,
    frozen_sha256: &str,
    consent: Option<&Consent>,
) -> Value {
    let approved_by = match dispatch.approval_boundary {
        Boundary::Fixture => "fixture",
        Boundary::Human => "consent",
    };
    json!({
        "stage": "approve",
        "workflow_id": dispatch.id,
        "contract_sha256": dispatch.contract_sha256,
        "contract_frozen_sha256": frozen_sha256,
        "boundary": dispatch.approval_boundary.as_str(),
        "approved_by": approved_by,
        "approval_ref": consent.map(|consent| consent.approval_ref.clone()),
    })
}

/// The `approved` entry, with who granted the consent and when, beside the record.
#[must_use]
pub fn approved_entry(
    dispatch: &Dispatch,
    frozen_sha256: &str,
    consent: Option<&Consent>,
) -> Value {
    let mut entry = sealed(
        "approved",
        approval_record(dispatch, frozen_sha256, consent),
    );
    entry["consent"] = match consent {
        Some(consent) => json!({
            "approval_ref": consent.approval_ref,
            "granted_by": consent.granted_by,
            "granted_at": consent.granted_at,
            "file_sha256": consent.file_sha256,
        }),
        None => Value::Null,
    };
    entry
}

/// The entry of a run that stops at its human boundary: the contract is frozen, and nothing is
/// implemented until consent for it arrives.
#[must_use]
pub fn awaiting_entry(dispatch: &Dispatch, frozen_sha256: &str) -> Value {
    json!({
        "phase": "awaiting_approval",
        "boundary": dispatch.approval_boundary.as_str(),
        "contract_sha256": dispatch.contract_sha256,
        "contract_frozen_sha256": frozen_sha256,
    })
}

/// Whether the process of `epoch` already recorded that it waits.
#[must_use]
pub fn awaited_in(entries: &[Value], epoch: u64) -> bool {
    entries
        .iter()
        .any(|entry| entry["phase"] == "awaiting_approval" && entry["epoch"] == epoch)
}

/// `verdict.json` of a run that waits at its boundary.
#[must_use]
pub fn awaiting_verdict(plan: &Plan, dispatch: &Dispatch) -> Value {
    json!({
        "task": plan.inputs.task.id,
        "outcome": "AWAITING_APPROVAL",
        "blockers": [format!(
            "approval_required: the {} boundary approves contract {} only with consent for exactly this digest. Run again with --consent.",
            dispatch.approval_boundary.as_str(),
            dispatch.contract_sha256
        )],
        "checks": [],
    })
}

/// The id of one model request. A request sent again by a later process gets another id, so its
/// response never answers the request that was lost.
#[must_use]
pub fn request_id(command: &Command, epoch: u64) -> String {
    format!("{}-e{epoch}", command.receipt_name())
}

/// Written before the model is asked.
#[must_use]
pub fn model_request(request_id: &str, command: &Command) -> Value {
    json!({
        "phase": "model_request",
        "request_id": request_id,
        "stage": "implement",
        "inputs": command.inputs(),
    })
}

/// Written once the answer to the request is durable in the journal.
#[must_use]
pub fn model_response(request_id: &str) -> Value {
    json!({"phase": "model_response", "request_id": request_id})
}

/// The `model_response` that an earlier process owed: its request has a durable result in the
/// journal, and the process died before it said so. A request without a result stays open.
#[must_use]
pub fn owed_response(entries: &[Value]) -> Option<Value> {
    entries.iter().enumerate().find_map(|(index, entry)| {
        if entry["phase"] != "model_request" {
            return None;
        }
        let id = entry["request_id"].as_str()?;
        let later = entries.get(index + 1..).unwrap_or_default();
        let answered = later
            .iter()
            .any(|later| later["phase"] == "model_response" && later["request_id"] == id);
        let durable = later.iter().any(|later| {
            later["phase"] == "result"
                && later["epoch"] == entry["epoch"]
                && matches!(Command::parse(later), Some(Command::ModelRequest { .. }))
                && later["inputs"] == entry["inputs"]
        });
        (!answered && durable).then(|| model_response(id))
    })
}

/// `workflow/receipt.json` (`molly.workflow-receipt.v1`) of a dispatch that started its
/// implementation, made from the bytes of the other files of its bundle. `None` before that.
#[must_use]
pub fn receipt(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    files: &[(String, Vec<u8>)],
) -> Option<Value> {
    let dispatch = plan.inputs.task.workflow.as_ref()?;
    started(entries)?;
    let digest = |name: &str| {
        files
            .iter()
            .find(|(path, _)| path == name)
            .map(|(_, bytes)| sha256_hex(bytes))
    };
    let changed = diff_paths(&conclusion.diff);
    let changed_paths: Vec<&String> = plan
        .inputs
        .task
        .authorized_files
        .iter()
        .filter(|file| changed.contains(file))
        .collect();
    Some(json!({
        "schema": RECEIPT_SCHEMA,
        "workflow_id": dispatch.id,
        "molly_run_id": plan.run_id,
        "task": plan.inputs.task.id,
        "contract_sha256": dispatch.contract_sha256,
        "source_revision": dispatch.source_revision,
        "verification_revision": plan.inputs.task.revision,
        "diff_sha256": digest("candidate.diff").unwrap_or_else(|| sha256_hex(b"")),
        "changed_paths": changed_paths,
        "stages": {
            "red": digest("workflow/red.json"),
            "contract": digest("workflow/contract.json"),
            "approval": digest("workflow/approval.json"),
            "green": digest("verdict.json"),
        },
        "outcome": conclusion.verdict["outcome"],
    }))
}

/// The entries that close a dispatch before its conclusion, made from the bytes of its bundle:
/// GREEN (`green_verified` for a `PASS`, `green_failed` otherwise) and `receipt_written`. Only
/// what the journal does not have yet, and nothing before the implementation started.
#[must_use]
pub fn closing(
    entries: &[Value],
    conclusion: &Conclusion,
    files: &[(String, Vec<u8>)],
) -> Vec<Value> {
    if started(entries).is_none() {
        return Vec::new();
    }
    let digest = |name: &str| {
        files
            .iter()
            .find(|(path, _)| path == name)
            .map(|(_, bytes)| sha256_hex(bytes))
    };
    let mut closing = Vec::new();
    if first(entries, &["green_verified", "green_failed"]).is_none() {
        let outcome = &conclusion.verdict["outcome"];
        let phase = if outcome == "PASS" {
            "green_verified"
        } else {
            "green_failed"
        };
        closing.push(json!({
            "phase": phase,
            "outcome": outcome,
            "verdict_sha256": digest("verdict.json"),
        }));
    }
    if first(entries, &["receipt_written"]).is_none() {
        closing.push(json!({
            "phase": "receipt_written",
            "receipt_sha256": digest("workflow/receipt.json"),
        }));
    }
    closing
}
