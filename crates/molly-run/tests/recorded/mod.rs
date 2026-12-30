//! The runs in `fixtures/recorded`, and the plan that they were made from.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use molly_run::next::Conclusion;
use molly_run::plan::{Inputs, Plan};
use molly_run::{PackItem, load_task, load_workflow, view};
use serde_json::Value;

pub const RUNS: [&str; 13] = [
    "passed",
    "repaired",
    "repaired-after-no-code",
    "no-code",
    "no-progress",
    "out-of-attempts",
    "unavailable",
    "unavailable-for-the-repair",
    "failed-warm-up",
    "lost-request",
    "lost-request-and-failed-warm-up",
    "lost-repair-on-a-new-base",
    "tracked",
];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn lines(text: &str) -> Vec<Value> {
    text.lines()
        .map(|line| serde_json::from_str(line).expect("json line"))
        .collect()
}

pub fn journal(run: &str) -> Vec<Value> {
    let path = fixtures().join("recorded").join(run).join("journal.jsonl");
    lines(&std::fs::read_to_string(path).expect("journal"))
}

/// The files of a run's evidence bundle by their path inside it. Empty when the run has none.
pub fn evidence(run: &str) -> BTreeMap<String, Vec<u8>> {
    fn collect(dir: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                collect(&entry.path(), &format!("{name}/"), files);
            } else {
                files.insert(name, std::fs::read(entry.path()).expect("bytes"));
            }
        }
    }
    let mut files = BTreeMap::new();
    let dir = fixtures().join("recorded").join(run).join("evidence");
    collect(&dir, "", &mut files);
    files
}

/// The inputs of `fixtures/m1`, with `from` replaced by `to` in the workflow.
pub fn inputs(from: &str, to: &str) -> Inputs {
    let (task, task_file) = load_task(&fixtures().join("m1/task.json")).expect("task");
    let shipped =
        std::fs::read_to_string(fixtures().join("m1/workflow.yaml")).expect("workflow.yaml");
    assert!(shipped.contains(from), "{from}");
    let workflow_file = shipped.replace(from, to).into_bytes();
    Inputs {
        task,
        task_file,
        workflow: load_workflow(&workflow_file).expect("workflow"),
        workflow_file,
        consent: None,
    }
}

/// The plan of the process with this epoch.
pub fn plan(run: &str, epoch: u64) -> Plan {
    let item = |path: &str, reason: &str| PackItem {
        path: path.to_owned(),
        lines: None,
        reason: reason.to_owned(),
        content: std::fs::read_to_string(fixtures().join("m1/calc").join(path)).expect("file"),
    };
    let entries = journal(run);
    // These runs were recorded before exact edits were the default, and go on as a process
    // that takes one over does: in the reply format of their `started` entry.
    let mut inputs = inputs("", "");
    inputs.task.bounded_edit.keep_recorded(&entries);
    Plan {
        run_id: run.to_owned(),
        epoch,
        inputs,
        base: view::base(&entries).expect("base").0.to_owned(),
        pack: vec![
            item(
                "src/lib.rs",
                "authorized file: the only file the patch may change",
            ),
            item("tests/arith.rs", "protected test that references `add`"),
        ],
        dropped: Vec::new(),
        missing_tests: Vec::new(),
        vendor_from_folder: false,
        evidence_pack: None,
        custom_steps: Vec::new(),
        preflight: Default::default(),
    }
}

/// The plan of the process that concluded the run.
pub fn last_plan(run: &str) -> Plan {
    let last = journal(run).pop().expect("entry");
    plan(run, last["epoch"].as_u64().expect("epoch"))
}

/// The runs that were recorded with their evidence.
pub fn with_evidence() -> Vec<&'static str> {
    RUNS.into_iter()
        .filter(|run| !evidence(run).is_empty())
        .collect()
}

/// How a recorded run ended, from its evidence.
pub fn conclusion(run: &str) -> Conclusion {
    let files = evidence(run);
    // The bundle adds `run_id` to the verdict the run concluded with; the conclusion has none.
    let mut verdict: serde_json::Value =
        serde_json::from_slice(&files["verdict.json"]).expect("verdict.json");
    if let Some(object) = verdict.as_object_mut() {
        object.shift_remove("run_id");
    }
    Conclusion {
        verdict,
        diff: files
            .get("candidate.diff")
            .map_or_else(String::new, |diff| {
                String::from_utf8_lossy(diff).into_owned()
            }),
    }
}

/// `actual`, a summary of accounting schema 2, holds the summary that a recorded run wrote with
/// schema 1: the same fields first, in the same order and with the same values. Schema 1 wrote 0
/// for a token total that no request reported; schema 2 writes `null` and says that the total is
/// unknown.
pub fn assert_extends_schema_1(run: &str, actual: &Value, written: &Value) {
    let written = written.as_object().expect("summary");
    let fields: Vec<&String> = actual.as_object().expect("summary").keys().collect();
    assert_eq!(
        fields[..written.len()],
        written.keys().collect::<Vec<_>>()[..],
        "{run}, the fields of schema 1 come first"
    );
    for (field, value) in written {
        let unknown = actual["accounting"]["completeness"] == "unknown" && actual[field].is_null();
        if field.ends_with("_tokens") && *value == 0 && unknown {
            continue;
        }
        assert_eq!(&actual[field], value, "{run}.{field}");
    }
    assert_eq!(fields[written.len()..], ["accounting"], "{run}");
    assert_eq!(actual["accounting"]["schema_version"], 2, "{run}");
}
