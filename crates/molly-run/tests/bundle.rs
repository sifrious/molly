//! The evidence bundle, compared byte for byte with the files that recorded runs wrote.

mod recorded;

use std::collections::BTreeMap;

use molly_redaction::{Redactor, WorkspaceEnv};
use molly_run::PackItem;
use molly_run::bundle::bundle;
use molly_run::next::Conclusion;
use molly_run::plan::Plan;
use molly_verify::sha256_hex;
use serde_json::{Value, json};

/// A redactor that knows one password, which is in none of the runs.
fn redactor() -> Redactor {
    let environment = [("PROBE_PASSWORD".to_owned(), b"value-value-value".to_vec())];
    Redactor::new(&environment, &WorkspaceEnv::Absent)
}

/// The bundle of a recorded run, made from the journal as it was when the process
/// concluded: everything but the last entry.
fn files(run: &str) -> Vec<(String, Vec<u8>)> {
    let mut entries = recorded::journal(run);
    let concluded = entries.pop().expect("entry");
    let wall_ms = concluded["result"]["wall_ms"].as_u64().expect("wall_ms");
    let events = String::from_utf8(recorded::evidence(run)["events.jsonl"].clone()).expect("utf-8");
    let last: Value =
        serde_json::from_str(events.lines().last().expect("event")).expect("json line");
    bundle(
        &recorded::last_plan(run),
        &entries,
        &recorded::conclusion(run),
        wall_ms,
        last["at_ms"].as_u64().expect("at_ms"),
        &redactor(),
    )
}

#[test]
fn a_bundle_holds_the_files_that_the_run_wrote() {
    for run in recorded::with_evidence() {
        let actual: Vec<String> = files(run).into_iter().map(|(path, _)| path).collect();
        let mut sorted = actual.clone();
        sorted.sort();
        let expected: Vec<String> = recorded::evidence(run).into_keys().collect();
        assert_eq!(sorted, expected, "{run}");
        assert_eq!(
            actual.last().map(String::as_str),
            Some("bundle.sha256"),
            "{run}, the list of digests is written last"
        );
    }
}

#[test]
fn every_file_has_the_bytes_that_the_run_wrote() {
    for run in recorded::with_evidence() {
        let actual: BTreeMap<String, Vec<u8>> = files(run).into_iter().collect();
        let recorded = recorded::evidence(run);
        // The digests come last: they differ as soon as one file does.
        let paths = recorded.keys().filter(|path| *path != "bundle.sha256");
        for path in paths.chain([&"bundle.sha256".to_owned()]) {
            assert_eq!(
                String::from_utf8_lossy(actual.get(path).map_or(&[], Vec::as_slice)),
                String::from_utf8_lossy(&recorded[path]),
                "{run}, {path}"
            );
        }
    }
}

#[test]
fn a_file_that_did_not_fit_the_pack_is_named_in_it() {
    let mut plan = recorded::last_plan("no-code");
    plan.dropped = vec![json!({"path": "src/big.rs", "reason": "context_budget"})];
    let conclusion = recorded::conclusion("no-code");
    let entries = recorded::journal("no-code");
    let files = bundle(&plan, &entries, &conclusion, 1, 2, &redactor());
    let (_, pack) = files
        .iter()
        .find(|(path, _)| path == "pack.json")
        .expect("pack.json");
    let pack: Value = serde_json::from_slice(pack).expect("json");
    assert_eq!(pack["dropped"], json!(plan.dropped));
    assert_eq!(pack["items"][0]["revision"], json!(plan.base));
    assert_eq!(
        pack["items"][0]["sha256"],
        json!(sha256_hex(plan.pack[0].content.as_bytes()))
    );
}

#[test]
fn a_run_without_a_verified_diff_has_no_candidate() {
    let names: Vec<String> = files("no-code").into_iter().map(|(path, _)| path).collect();
    assert!(!names.iter().any(|name| name.contains("candidate.diff")));
}

/// The digest is the one of the lines, so a person can compare it: `sed -n 2,3p` gives them.
#[test]
fn the_lines_of_a_reference_are_named_and_their_text_is_not_there() {
    let mut plan = recorded::last_plan("no-code");
    let content = "fn only_in_the_reference() {}\n";
    plan.pack.push(PackItem {
        path: "src/run.rs".to_owned(),
        lines: serde_json::from_value(json!("2-3")).expect("lines"),
        reason: "reference: the task names it".to_owned(),
        content: content.to_owned(),
    });
    let conclusion = recorded::conclusion("no-code");
    let entries = recorded::journal("no-code");
    let files = bundle(&plan, &entries, &conclusion, 1, 2, &redactor());
    for (path, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains("only_in_the_reference"), "{path}");
    }
    let (_, pack) = files
        .iter()
        .find(|(path, _)| path == "pack.json")
        .expect("pack.json");
    let pack: Value = serde_json::from_slice(pack).expect("json");
    assert_eq!(
        pack["items"][2],
        json!({
            "path": "src/run.rs",
            "reason": "reference: the task names it",
            "revision": plan.base,
            "sha256": sha256_hex(content.as_bytes()),
            "bytes": content.len(),
            "lines": "2-3",
        })
    );
    assert!(pack["items"][0].get("lines").is_none());
}

/// `frozen_base` is a commit that only the run has, so this is how a reader finds the real one.
#[test]
fn a_verdict_about_a_commit_names_the_commit() {
    let run = "repaired";
    let mut plan = recorded::last_plan(run);
    let id = "0123456789012345678901234567890123456789";
    plan.inputs.task.revision = Some(id.to_owned());
    let (entries, conclusion) = (recorded::journal(run), recorded::conclusion(run));
    let with = bundle(&plan, &entries, &conclusion, 1, 2, &redactor());
    plan.inputs.task.revision = None;
    let without = bundle(&plan, &entries, &conclusion, 1, 2, &redactor());

    let named: Vec<&str> = with
        .iter()
        .filter(|file| !without.contains(file))
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(named, ["verdict.json", "bundle.sha256"], "no other file");
    let verdict = |files: &[(String, Vec<u8>)]| -> Value {
        let (_, bytes) = files
            .iter()
            .find(|(path, _)| path == "verdict.json")
            .expect("verdict.json");
        serde_json::from_slice(bytes).expect("json")
    };
    let mut expected = verdict(&without);
    expected["source_revision"] = json!(id);
    assert_eq!(verdict(&with), expected);
}

/// `source_revision` would say too much alone, because that commit does not have the packages.
#[test]
fn a_verdict_says_that_the_packages_are_not_from_the_commit() {
    let run = "repaired";
    let line = "packages: vendor/ is not from source_revision. It was copied from the folder of repo, where each package has the version and reference that composer.lock of source_revision names. Nobody compared the files in it.";
    let (entries, mut conclusion) = (recorded::journal(run), recorded::conclusion(run));
    let mut plan = recorded::last_plan(run);
    plan.inputs.task.revision = Some("0123456789012345678901234567890123456789".to_owned());
    let verdict = |plan: &Plan, conclusion: &Conclusion| -> Value {
        let files = bundle(plan, &entries, conclusion, 1, 2, &redactor());
        let file = files.iter().find(|(path, _)| path == "verdict.json");
        serde_json::from_slice(&file.expect("verdict.json").1).expect("json")
    };
    let without = verdict(&plan, &conclusion);
    plan.vendor_from_folder = true;
    let mut expected = without.clone();
    let lines = expected["uncertainty"].as_array_mut().expect("a list");
    assert!(!lines.is_empty(), "the lines of the verifier stay");
    lines.push(json!(line));
    assert_eq!(verdict(&plan, &conclusion), expected);

    // A run that ends before the verifier is asked has no such list.
    let object = conclusion.verdict.as_object_mut().expect("an object");
    object.shift_remove("uncertainty");
    let made = verdict(&plan, &conclusion);
    assert_eq!(made["uncertainty"], json!([line]));
    let mut keys = made.as_object().expect("an object").keys();
    assert_eq!(
        keys.next_back().map(String::as_str),
        Some("source_revision")
    );
}
