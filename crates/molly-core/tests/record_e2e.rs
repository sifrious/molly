//! MME-9688: `journal.jsonl` is the only record of a run. Its status, result and receipts
//! follow from it, the evidence bundle keeps its file names and shapes, and runs from
//! before that can still be read.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use molly_verify::sha256_hex;
use serde_json::{Value, json};
use support::{
    FIXED, FIXED_WHOLE, Reply, Run, WRONG, WRONG_WHOLE, edit_to, fake_linear,
    fake_linear_holding_the_conclusion, fake_ollama, kill_9, reworded, wait_until,
};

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

fn names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .expect("dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn a_run_directory_holds_the_inputs_the_journal_and_the_lease() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = Run::new("record-files", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_eq!(
        names(&run.state()),
        [
            "journal.jsonl",
            "lease.json",
            "prompts.jsonl",
            "task.json",
            "work",
            "workflow.yaml"
        ]
        .map(str::to_owned)
        .into()
    );
    // The conclusion holds the result and nothing that follows from the entry around it.
    let last = run.journal().pop().expect("entry");
    assert_eq!(last["command"], "conclude");
    let fields: Vec<&String> = last["result"].as_object().expect("result").keys().collect();
    assert_eq!(
        fields,
        [
            "verdict",
            "attempts",
            "failed_attempts",
            "model_requests",
            "prompt_tokens",
            "completion_tokens",
            "wall_ms",
            "accounting"
        ]
    );
}

#[test]
fn a_finished_run_replays_from_the_journal_alone() {
    let model = fake_ollama(vec![Reply::Answer(WRONG), Reply::Answer(FIXED)]);
    let run = Run::new("record-alone", &model.url);
    let (code, mut first) = run.once();
    assert_eq!(code, 0, "{first}");
    let view = run.view();

    let kept = [
        "journal.jsonl",
        "lease.json",
        "prompts.jsonl",
        "task.json",
        "workflow.yaml",
    ];
    for name in names(&run.state()) {
        if !kept.contains(&name.as_str()) {
            std::fs::remove_dir_all(run.state().join(name)).expect("remove");
        }
    }
    let before = contents(&run.state());

    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(first["replayed"], false);
    first["replayed"] = json!(true);
    assert_eq!(replay, first);
    assert_eq!(run.view(), view);
    assert_eq!(contents(&run.state()), before, "replaying changes nothing");
    assert_eq!(model.hits(), 2);
}

/// The process has journaled its conclusion and dies before it exits. This used to leave
/// `run.json` saying that the run was still going.
#[test]
fn kill_9_after_the_conclusion_leaves_a_concluded_run() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let linear = fake_linear_holding_the_conclusion();
    let run = Run::new("record-kill-at-the-end", &model.url).with_tracker(&linear.url, TOKEN);
    let mut child = run.spawn();
    wait_until("the conclusion to be posted", || linear.bodies().len() == 3);
    kill_9(&mut child);
    let conclusion = run.journal().pop().expect("entry");
    assert_eq!(conclusion["phase"], "result");
    assert_eq!(conclusion["command"], "conclude");
    let view = run.view();
    assert_eq!(view["status"], "succeeded");
    assert_eq!(view["concluded"], true);

    let mut later = Run::new("record-kill-at-the-end", &model.url);
    later.root = run.root.clone();
    let (code, replay) = later.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["replayed"], true);
    for (field, value) in conclusion["result"].as_object().expect("result") {
        assert_eq!(&replay[field], value, "{field}");
    }
    assert_eq!(replay["epoch"], 1);
    assert_eq!(replay["resumed"], false);
    assert_eq!(model.hits(), 1, "nothing ran again");
}

#[test]
fn an_edited_conclusion_is_caught() {
    let model = fake_ollama(vec![Reply::Answer(WRONG), Reply::Answer(WRONG)]);
    let run = Run::new("record-edited", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 1, "{summary}");
    let path = run.state().join("journal.jsonl");
    let text = std::fs::read_to_string(&path).expect("journal");
    let (rest, last) = text.trim_end().rsplit_once('\n').expect("lines");
    let edited = last.replace("\"verdict\":\"FAIL\"", "\"verdict\":\"PASS\"");
    assert_ne!(edited, last);
    std::fs::write(&path, format!("{rest}\n{edited}\n")).expect("edit");

    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert!(
        document
            .to_string()
            .contains("result digest does not match"),
        "{document}"
    );
    assert_eq!(run.view()["status"], "journal_corrupt");
}

/// What kind of value sits where: field names and types, without the values. An earlier version
/// did not say which program held the lease, and which files a `PASS` confirmed. These two fields
/// came later, and so did the `isolation` of a verdict and the `sweep` after a command in the
/// sandbox of macOS (MME-7375).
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
            let mut sorted: BTreeMap<&String, Value> =
                map.iter().map(|(key, item)| (key, shape(item))).collect();
            sorted.remove(&"program_sha256".to_owned());
            if map.contains_key("verifier") {
                sorted.remove(&"isolation".to_owned());
            }
            if map.contains_key("stdout_sha256") {
                sorted.remove(&"sweep".to_owned());
            }
            if map.contains_key("protected_tests_confirmed") {
                sorted.remove(&"files".to_owned());
            }
            json!(sorted)
        }
    }
}

/// `new` has every field of `old`, with the same shape, and can have more. Accounting schema 2
/// (MME-9587) added fields to `accounting.json` and to each line of `model-requests.jsonl`.
fn holds(new: &Value, old: &Value) -> bool {
    match (new, old) {
        (Value::Object(new), Value::Object(old)) => old
            .iter()
            .all(|(key, old)| new.get(key).is_some_and(|new| holds(new, old))),
        (Value::Array(new), Value::Array(old)) => {
            new.len() == old.len() && new.iter().zip(old).all(|(new, old)| holds(new, old))
        }
        _ => shape(new) == shape(old),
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
/// `tracker.status` is left out altogether: the old layout predates status changes
/// (MME-10103).
fn event_shapes(bytes: &[u8]) -> (Vec<String>, BTreeMap<String, Value>) {
    let mut order = Vec::new();
    let mut shapes = BTreeMap::new();
    for mut line in lines(bytes) {
        let name = line["event"].as_str().expect("event").to_owned();
        if name == "tracker.status" {
            continue;
        }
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
        } else if name == "model-requests.jsonl" {
            let (new, old) = (lines(new), lines(bytes));
            assert_eq!(new.len(), old.len(), "{name}");
            for (new, old) in new.iter().zip(&old) {
                assert!(holds(new, old), "{name}: {new} does not hold {old}");
            }
        } else if name == "accounting.json" {
            let parsed = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).expect("json");
            let (new, old) = (parsed(new), parsed(bytes));
            assert!(holds(&new, &old), "{name}: {new} does not hold {old}");
        } else if name.ends_with(".jsonl") {
            let shapes = |bytes: &[u8]| lines(bytes).iter().map(shape).collect::<Vec<_>>();
            assert_eq!(shapes(new), shapes(bytes), "{name}");
        } else if name.ends_with(".json") {
            let parsed = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).expect("json");
            let mut now = parsed(new);
            // A verdict names its run since the old layout was recorded (decision 53): the one
            // key it adds, with the run's id.
            if name == "verdict.json" {
                let object = now.as_object_mut().expect("an object");
                assert!(
                    object
                        .shift_remove("run_id")
                        .is_some_and(|id| id.is_string())
                );
            }
            assert_eq!(shape(&now), shape(&parsed(bytes)), "{name}");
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
    // Exact edits that leave the file as the whole-file replies of the old run left it.
    let model = fake_ollama(vec![
        Reply::Answer(edit_to(WRONG_WHOLE)),
        Reply::Answer(edit_to(FIXED_WHOLE)),
    ]);
    let run = Run::new("record-bundle", &model.url);
    let (code, summary) = run.once();
    assert_eq!(code, 0, "{summary}");
    assert_same_bundle(&run.root.join("evidence/record-bundle"), "old-repaired");
}

#[test]
fn the_evidence_bundle_of_a_recovered_run_keeps_its_file_names_and_shapes() {
    // An exact edit that leaves the file as the whole-file reply of the old run left it.
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(edit_to(FIXED_WHOLE))]);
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

/// A copy of one old run, with its evidence, for a test to run `molly-core` on.
fn old_run(run_id: &'static str, ollama: &str) -> Run {
    let run = Run::new(run_id, ollama);
    for root in ["state", "evidence"] {
        let from = old_layout().join(root).join(run_id);
        for (name, bytes) in contents(&from) {
            let to = run.root.join(root).join(run_id).join(name);
            std::fs::create_dir_all(to.parent().expect("parent")).expect("dir");
            std::fs::write(to, bytes).expect("copy");
        }
    }
    run
}

/// `output/*.json` is what `molly-core` printed for these runs when it wrote them.
fn recorded(run: &Run, name: &str) -> Value {
    let path = old_layout().join(format!("output/{}.{name}.json", run.run_id));
    let root = run.root.canonicalize().expect("root");
    let text = std::fs::read_to_string(path)
        .expect("recorded")
        .replace("<evidence>/", &format!("{}/evidence/", root.display()))
        .replace("<state>/", &format!("{}/state/", run.root.display()));
    serde_json::from_str(&text).expect("json")
}

#[test]
fn a_concluded_old_run_replays_and_shows_as_before() {
    for run_id in ["old-repaired", "old-interrupted"] {
        let model = fake_ollama(vec![Reply::Answer(WRONG)]);
        let run = old_run(run_id, &model.url);
        let before = contents(&run.root);
        let (code, replay) = run.once();
        assert_eq!(code, 0, "{replay}");
        assert_eq!(replay, recorded(&run, "replay"));
        let path = old_layout().join(format!("output/{run_id}.show.json"));
        let mut shown = std::fs::read_to_string(path).expect("recorded");
        if run_id == "old-interrupted" {
            shown = reworded::note(&shown);
        }
        let mut shown: Value = serde_json::from_str(&shown).expect("json");
        // This key came later. Every file of these runs can be read.
        shown["unreadable"] = json!([]);
        assert_eq!(run.view(), shown);
        assert_eq!(contents(&run.root), before, "{run_id}: nothing was changed");
        assert_eq!(model.hits(), 0);
    }
}

#[test]
fn an_old_run_json_that_says_running_does_not_overrule_the_journal() {
    let model = fake_ollama(vec![Reply::Answer(WRONG)]);
    let run = old_run("old-repaired", &model.url);
    let path = run.state().join("run.json");
    let mut state: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("run.json")).expect("json");
    state["status"] = json!("running");
    state["concluded"] = json!(false);
    state.as_object_mut().expect("object").remove("result");
    std::fs::write(&path, state.to_string()).expect("edit");

    let view = run.view();
    assert_eq!(view["status"], "succeeded");
    assert_eq!(view["concluded"], true);
    let (code, replay) = run.once();
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay, recorded(&run, "replay"));
    assert_eq!(model.hits(), 0);
}

#[test]
fn an_old_run_that_did_not_finish_is_not_resumed() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = old_run("old-interrupted", &model.url);
    let path = run.state().join("journal.jsonl");
    let text = std::fs::read_to_string(&path).expect("journal");
    let sent: String = text.split_inclusive('\n').take(2).collect();
    std::fs::write(&path, sent).expect("cut");
    let before = contents(&run.root);

    assert_eq!(run.view()["status"], "running");
    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    assert!(
        document.to_string().contains("start a new run"),
        "{document}"
    );
    assert_eq!(contents(&run.root), before);
    assert_eq!(model.hits(), 0);
}

/// No release wrote such a directory. The dashboard leaves it out, resuming it is refused
/// with what is missing, and neither changes a byte of it.
#[test]
fn an_old_directory_without_a_journal_holds_no_run() {
    let model = fake_ollama(vec![Reply::Answer(FIXED)]);
    let run = old_run("old-repaired", &model.url);
    std::fs::remove_file(run.state().join("journal.jsonl")).expect("remove");
    assert!(run.state().join("run.json").is_file());
    let before = contents(&run.root);

    let shown = run.show();
    assert!(!shown.status.success());
    assert!(
        String::from_utf8_lossy(&shown.stderr).contains("old-repaired"),
        "{shown:?}"
    );

    let (code, document) = run.once();
    assert_eq!(code, 1, "{document}");
    let text = document["stderr"].as_str().expect("stderr");
    assert!(text.contains("has no journal.jsonl"), "{text}");
    assert!(text.contains(&*run.state().to_string_lossy()), "{text}");
    assert_eq!(model.hits(), 0);

    assert_eq!(contents(&run.root), before);
}
