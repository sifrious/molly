//! The evidence bundle of a concluded run: every file and what is in it.

use std::fmt::Write as _;

use molly_knowledge::compiler::ESTIMATOR_VERSION_V3;
use molly_knowledge::reuse::reusable_structures;
use molly_redaction::Redactor;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

use crate::accounting::{accounting, attempts, summary, warmups};
use crate::atomic::{self, workflow};
use crate::command::Command;
use crate::entry::{result, seal};
use crate::events;
use crate::knowledge::per_source_stats;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::view;

/// The files of the bundle by their path inside it, `bundle.sha256` last. `wall_ms` is how
/// long this process worked on the run, and `at_ms` is when it concluded.
/// Every file goes through `redactor` before its digest is made. The receipt of a single dispatch,
/// `workflow/receipt.json`, binds the digests of the other files as they are written.
#[must_use]
pub fn bundle(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    wall_ms: u64,
    at_ms: u64,
    redactor: &Redactor,
) -> Vec<(String, Vec<u8>)> {
    bundle_with(
        plan,
        entries,
        conclusion,
        wall_ms,
        at_ms,
        redactor,
        Vec::new(),
    )
}

/// [`bundle`] with the files the route and Tarpit steps wrote (`route-<n>.json`,
/// `tarpit-baseline.json`, `tarpit-delta-<n>.json`), each as written, before `bundle.sha256`.
#[must_use]
pub fn bundle_with(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    wall_ms: u64,
    at_ms: u64,
    redactor: &Redactor,
    stage_files: Vec<(String, Vec<u8>)>,
) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = contents(plan, entries, conclusion, wall_ms, at_ms)
        .into_iter()
        .chain(
            stage_files
                .into_iter()
                .map(|(path, bytes)| (path, Content::Given(bytes))),
        )
        .map(|(path, content)| (path, content.bytes(redactor)))
        .collect();
    if let Some(receipt) = workflow::receipt(plan, entries, conclusion, &files) {
        files.push((
            "workflow/receipt.json".to_owned(),
            document(redactor, &receipt),
        ));
    }
    files.push(("bundle.sha256".to_string(), manifest(&files)));
    files
}

/// The bundle of a single dispatch that waits at its human boundary: the task, the workflow, the
/// RED record, the frozen contract and a verdict of `AWAITING_APPROVAL`. The run is not concluded,
/// and its bundle is written again when it is.
#[must_use]
pub fn paused(plan: &Plan, entries: &[Value], redactor: &Redactor) -> Vec<(String, Vec<u8>)> {
    use Content::{Document, Given};

    let since = view::since_base(entries);
    let mut contents = vec![
        file("task.json", Given(plan.inputs.task_file.clone())),
        file("workflow.yaml", Given(plan.inputs.workflow_file.clone())),
    ];
    contents.extend(
        workflow::records(since)
            .into_iter()
            .map(|(path, record)| (path, Document(record))),
    );
    if let Some(dispatch) = &plan.inputs.task.workflow {
        let verdict = workflow::awaiting_verdict(plan, dispatch);
        contents.push(file("verdict.json", Document(with_revision(plan, verdict))));
    }
    let mut files: Vec<(String, Vec<u8>)> = contents
        .into_iter()
        .map(|(path, content)| (path, content.bytes(redactor)))
        .collect();
    files.push(("bundle.sha256".to_string(), manifest(&files)));
    files
}

/// What every file of the bundle holds, by its path inside it. `bundle.sha256` is not
/// among them, because it is made from the others.
fn contents(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    wall_ms: u64,
    at_ms: u64,
) -> Vec<(String, Content)> {
    use Content::{Document, Given, Lines};

    let requests = attempts(plan, entries, conclusion);
    let summary = summary(&requests, conclusion, wall_ms);
    let pack = pack(plan);
    let accounting = accounting(&requests, &warmups(plan, entries), &summary, plan.epoch);
    let events = timeline(plan, entries, &pack, &summary, at_ms);
    let state = view::run_state(&plan.run_id, entries);

    let mut files: Vec<(String, Content)> = vec![
        file("task.json", Given(plan.inputs.task_file.clone())),
        file("workflow.yaml", Given(plan.inputs.workflow_file.clone())),
        file("pack.json", Document(pack)),
        file("model-requests.jsonl", Lines(requests)),
    ];
    if !conclusion.diff.is_empty() {
        files.push(file(
            "candidate.diff",
            Given(conclusion.diff.clone().into()),
        ));
    }
    files.extend(verifications(entries));
    files.extend(
        atomic::receipt::files(plan, entries, conclusion)
            .into_iter()
            .map(|(path, value)| (path, Document(value))),
    );
    files.extend(
        workflow::records(view::since_base(entries))
            .into_iter()
            .map(|(path, record)| (path, Document(record))),
    );
    // A workflow.v1 run records every attempt as attempt.v1, with what each tier spent. Older
    // workflows keep the bundle they always had.
    if plan.inputs.workflow.schema_version.is_some() {
        files.push(file(
            "attempts.json",
            Document(attempt_records(plan, entries, conclusion)),
        ));
    }
    files.extend([
        file("verdict.json", Document(verdict(plan, conclusion))),
        file("accounting.json", Document(accounting)),
        file("events.jsonl", Lines(events)),
        file("run-state.json", Document(state)),
    ]);
    files
}

/// `attempts.json`: every attempt as an `attempt.v1` record (R7's `try_with_usage`, else the
/// legacy record with the reason in `note`), the totals per tier, and every usage the journal
/// holds that failed its check.
fn attempt_records(plan: &Plan, entries: &[Value], conclusion: &Conclusion) -> Value {
    let (usages, problems) = crate::accounting::usages_and_problems(entries);
    let records = crate::accounting::attempts_with_usage(plan, entries, conclusion, &usages);
    let totals = crate::accounting::totals_by_tier(&records);
    json!({
        "attempts": records,
        "totals_by_tier": totals,
        "usage_problems": problems,
    })
}

/// What a reader of `source_revision` has to know when the packages are not from that commit.
const FROM_FOLDER: &str = "packages: vendor/ is not from source_revision. It was copied from the folder of repo, where each package has the version and reference that composer.lock of source_revision names. Nobody compared the files in it.";

/// The verdict about the candidate, and the commit of the real repository that it was made for, if
/// the task names one. `frozen_base` is a commit that only the run has.
fn verdict(plan: &Plan, conclusion: &Conclusion) -> Value {
    let mut value = conclusion.verdict.clone();
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    if plan.vendor_from_folder {
        let lines = object.entry("uncertainty").or_insert_with(|| json!([]));
        if let Some(lines) = lines.as_array_mut() {
            lines.push(json!(FROM_FOLDER));
        }
    }
    // A run whose preflight failed has the whole report in its verdict. Otherwise each warning,
    // such as a linked package that nothing loads, is a line of `uncertainty`.
    if !object.contains_key("preflight") {
        let warnings: Vec<Value> = plan
            .preflight
            .warnings()
            .map(|warning| json!(format!("preflight: {}", warning.blocker())))
            .collect();
        if !warnings.is_empty() {
            let lines = object.entry("uncertainty").or_insert_with(|| json!([]));
            if let Some(lines) = lines.as_array_mut() {
                lines.extend(warnings);
            }
        }
    }
    // The run the verdict belongs to: `molly-gate approve` requires it to match --run-id.
    object.insert("run_id".to_string(), json!(plan.run_id));
    with_revision(plan, value)
}

/// A verdict with the commit of the real repository that it was made for, if the task names one.
fn with_revision(plan: &Plan, mut verdict: Value) -> Value {
    if let (Some(object), Some(revision)) = (verdict.as_object_mut(), &plan.inputs.task.revision) {
        object.insert("source_revision".to_string(), json!(revision));
    }
    verdict
}

/// What a file holds before it is written. Only `Content::bytes` makes the bytes of a file,
/// and it leaves the secrets out, so a file cannot get past the redactor.
enum Content {
    /// One JSON value for a person to read.
    Document(Value),
    /// JSON values, each on a line of its own.
    Lines(Vec<Value>),
    /// Bytes that were written somewhere else: the task, the workflow and the diffs.
    Given(Vec<u8>),
}

impl Content {
    fn bytes(&self, redactor: &Redactor) -> Vec<u8> {
        match self {
            Content::Document(value) => document(redactor, value),
            Content::Lines(values) => lines(redactor, values),
            Content::Given(bytes) => given(redactor, bytes),
        }
    }
}

/// A file of the bundle: its path inside it, and its content before it is written.
fn file(path: &str, content: Content) -> (String, Content) {
    (path.to_string(), content)
}

/// A JSON document as a person reads it, without a newline at the end.
pub(crate) fn document(redactor: &Redactor, value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(&redactor.value(value)).unwrap_or_default()
}

/// Each value on a line of its own.
fn lines(redactor: &Redactor, values: &[Value]) -> Vec<u8> {
    let mut out = String::new();
    for value in values {
        let _ = writeln!(out, "{}", redactor.value(value));
    }
    out.into_bytes()
}

/// Bytes that were written somewhere else, cleaned of secrets.
fn given(redactor: &Redactor, bytes: &[u8]) -> Vec<u8> {
    let cleaned = redactor.text(bytes);
    match serde_json::from_slice::<Value>(bytes) {
        Ok(value) => {
            let redacted = redactor.value(&value);
            if cleaned == bytes && redacted == value {
                bytes.to_vec()
            } else {
                document(redactor, &value)
            }
        }
        Err(_) => cleaned,
    }
}

/// What the model got to see, by path and digest, and what the limit left out.
fn pack(plan: &Plan) -> Value {
    let items: Vec<Value> = plan
        .pack
        .iter()
        .map(|item| {
            let content = item.content.as_bytes();
            let mut entry = json!({
                "path": item.path,
                "reason": item.reason,
                "revision": plan.base,
                "sha256": sha256_hex(content),
                "bytes": content.len(),
            });
            if let Some(lines) = item.lines {
                entry["lines"] = json!(lines.to_string());
            }
            entry
        })
        .collect();
    let Some(frozen) = &plan.evidence_pack else {
        return json!({"strategy": "lexical", "items": items, "dropped": plan.dropped});
    };
    let evidence_items: Vec<Value> = frozen
        .pack
        .items
        .iter()
        .map(|item| {
            json!({
                "id": item.id,
                "namespace": item.namespace.as_str(),
                "kind": item.kind,
                "mandatory": item.mandatory,
                "selection_reason": item.selection_reason,
                "source": {
                    "id": item.source.id,
                    "revision": item.source.revision,
                    "span": item.source.span,
                    "sha256": item.source.sha256,
                },
                "bytes": item.content.len(),
            })
        })
        .collect();
    let mut document = json!({
        "strategy": "three_graph",
        "schema": frozen.pack.schema,
        "canonical_pack_sha256": frozen.pack.pack_sha256,
        "canonical_bytes_sha256": frozen.canonical_bytes_sha256,
        "policy_sha256": frozen.policy_sha256,
        "reused_from_freeze": frozen.reused_from_freeze,
        "scope": frozen.pack.scope,
        "sources": frozen.pack.sources,
        "manifest_digests": frozen.manifest_digests,
        "budget": frozen.pack.budget,
        "per_source_stats": per_source_stats(&frozen.pack),
        "items": items,
        "evidence_items": evidence_items,
        "omissions": frozen.pack.omissions,
        "blockers": frozen.pack.blockers,
        "dropped": plan.dropped,
    });
    // A pack that lists reusable candidates in the prompt names them here too.
    if frozen.pack.budget.estimator == ESTIMATOR_VERSION_V3 {
        let reusable: Vec<Value> = reusable_structures(&frozen.pack)
            .into_iter()
            .map(|structure| {
                json!({
                    "evidence_id": structure.evidence_id,
                    "graph": structure.graph,
                    "kind": structure.kind,
                    "source_id": structure.source_id,
                    "span": structure.span,
                    "why": structure.why,
                })
            })
            .collect();
        document["reusable"] = Value::Array(reusable);
    }
    document
}

/// Every verified diff with its verdict.
fn verifications(entries: &[Value]) -> Vec<(String, Content)> {
    let mut files: Vec<(String, Content)> = Vec::new();
    for (name, receipt) in view::receipts(entries) {
        if name.starts_with("verify-") {
            let attempt = receipt["attempt"].as_u64().unwrap_or(0);
            let diff_path = format!("verify/attempt-{attempt}/candidate.diff");
            let diff = receipt["diff"].as_str().unwrap_or("").as_bytes().to_vec();
            files.push((diff_path, Content::Given(diff)));
            let verdict_path = format!("verify/attempt-{attempt}/verdict.json");
            files.push((verdict_path, Content::Document(receipt["verdict"].clone())));
        }
    }
    files
}

/// The events of the run, its conclusion last.
fn timeline(
    plan: &Plan,
    entries: &[Value],
    pack: &Value,
    summary: &Value,
    at_ms: u64,
) -> Vec<Value> {
    // The journal does not say that the run is concluded before the bundle is complete,
    // so that entry is made here.
    let mut copied = entries.to_vec();
    copied.push(seal(
        result(&Command::Conclude, summary),
        copied.len(),
        plan.epoch,
        at_ms,
        "",
    ));
    events::timeline(
        &plan.run_id,
        &copied,
        Some(&plan.inputs.workflow),
        Some(pack),
    )
}

/// The digest of each file, sorted by path.
fn manifest(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::new();
    for (path, bytes) in sorted {
        let _ = writeln!(out, "{}  {path}", sha256_hex(bytes));
    }
    out.into_bytes()
}
