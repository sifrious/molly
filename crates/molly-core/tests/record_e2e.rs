//! MME-9688: a run keeps no event log beside its journal. The evidence bundle's events
//! are worked out from the journal, and the bundle keeps its file names and shapes.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use molly_verify::sha256_hex;
use serde_json::{Value, json};
use support::{FIXED, Reply, Run, WRONG, fake_linear, fake_ollama, kill_9, wait_until};

const TOKEN: &str = "lin_api_TESTTOKEN0123456789abcdef";

fn old_layout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/old-layout")
}

/// Every file under `dir` by its path inside it, with its bytes.
fn contents(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            for (inner, bytes) in contents(&entry.path()) {
                found.insert(format!("{name}/{inner}"), bytes);
            }
        } else {
            found.insert(name, std::fs::read(entry.path()).expect("bytes"));
        }
    }
    found
}

#[test]
fn a_run_keeps_no_event_log_beside_its_journal() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("record-no-log", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert!(!run.state().join("checkpoints.jsonl").exists());
    assert!(run.events().contains(&"run.concluded".to_owned()));
}

/// What kind of value sits where: field names and types, without the values.
fn shape(value: &Value) -> Value {
    match value {
        Value::Null => json!("null"),
        Value::Bool(_) => json!("bool"),
        Value::Number(_) => json!("number"),
        Value::String(_) => json!("string"),
        Value::Array(items) => {
            let mut kinds: Vec<Value> = items.iter().map(shape).collect();
            kinds.sort_by_key(Value::to_string);
            kinds.dedup();
            json!(kinds)
        }
        Value::Object(map) => {
            let sorted: BTreeMap<&String, Value> =
                map.iter().map(|(key, item)| (key, shape(item))).collect();
            json!(sorted)
        }
    }
}

fn lines(bytes: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| serde_json::from_str(line).expect("json line"))
        .collect()
}

/// The names of the events in order, and the shape of each event's line. The tracker's
/// events are left out of the order: the start is now journaled before it is posted.
fn event_shapes(bytes: &[u8]) -> (Vec<String>, BTreeMap<String, Value>) {
    let mut order = Vec::new();
    let mut shapes = BTreeMap::new();
    for mut line in lines(bytes) {
        let name = line["event"].as_str().expect("event").to_owned();
        if let Some(data) = line["data"].as_object_mut() {
            data.remove("php_on_path");
        }
        shapes.insert(name.clone(), shape(&line));
        if !name.starts_with("tracker.") {
            order.push(name);
        }
    }
    (order, shapes)
}

fn assert_same_bundle(evidence: &Path, fixture: &str) {
    let written = contents(evidence);
    let expected = contents(&old_layout().join("evidence").join(fixture));
    assert_eq!(
        written.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>(),
        "file names"
    );
    for (name, bytes) in &expected {
        let new = &written[name];
        if name == "events.jsonl" {
            assert_eq!(event_shapes(new), event_shapes(bytes), "{name}");
        } else if name.ends_with(".jsonl") {
            let shapes = |bytes: &[u8]| lines(bytes).iter().map(shape).collect::<Vec<_>>();
            assert_eq!(shapes(new), shapes(bytes), "{name}");
        } else if name.ends_with(".json") {
            let parsed = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).expect("json");
            assert_eq!(shape(&parsed(new)), shape(&parsed(bytes)), "{name}");
        } else if name == "bundle.sha256" {
            let mut manifest = String::new();
            for (file, content) in written.iter().filter(|(file, _)| *file != name) {
                manifest.push_str(&format!("{}  {file}\n", sha256_hex(content)));
            }
            assert_eq!(String::from_utf8_lossy(new), manifest);
        } else {
            // The same task, workflow and replies give the same patches.
            assert_eq!(new, bytes, "{name}");
        }
    }
}

#[test]
fn the_evidence_bundle_keeps_its_file_names_and_shapes() {
    let model = fake_ollama(vec![Reply::Answer(WRONG), Reply::Answer(FIXED)]);
    let run = Run::new("record-bundle", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_same_bundle(&run.root.join("evidence/record-bundle"), "old-repaired");
}

#[test]
fn the_evidence_bundle_of_a_recovered_run_keeps_its_file_names_and_shapes() {
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let linear = fake_linear(false);
    let run = Run::new("record-recovered", &model.url).with_tracker(&linear.url, TOKEN);
    let mut child = run.spawn();
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut child);
    run.expire_lease();
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    let evidence = run.root.join("evidence/record-recovered");
    assert_same_bundle(&evidence, "old-interrupted");
    let state: Value = serde_json::from_slice(
        &std::fs::read(evidence.join("run-state.json")).expect("run-state.json"),
    )
    .expect("json");
    assert_eq!(state["run"], "run:record-recovered");
    assert_eq!(state["epochs"], 2);
    assert_eq!(state["lease"]["lease_id"], "lease:record-recovered:2");
}
