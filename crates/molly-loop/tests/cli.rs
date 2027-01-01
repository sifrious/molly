//! The `molly-loop` command: one JSON document in, one out, and an exit code.

mod support;

use molly_loop::step::Step;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Output, Stdio};
use support::example;

fn call(arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_molly-loop"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A usage error exits before it reads, so a closed pipe is fine here.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn answer(command: &str, input: &Value) -> Value {
    let output = call(&[command], &input.to_string());
    assert_eq!(output.status.code(), Some(0), "{command}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn refusal(command: &str, input: &str) -> String {
    let output = call(&[command], input);
    assert_eq!(output.status.code(), Some(1), "{command}: {output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["status"], "refused");
    value["error"].as_str().unwrap().to_owned()
}

fn arrival() -> Value {
    let mut arrival = example().run["change"].clone();
    for derived in ["schema_version", "id", "signal_sha256"] {
        arrival.as_object_mut().unwrap().remove(derived);
    }
    arrival
}

#[test]
fn a_run_can_be_built_from_an_arrival_one_entry_at_a_time() {
    let example = example();
    let change = answer("change", &arrival());
    assert_eq!(change, example.run["change"]);
    let mut run = answer("start", &change);
    let texts = json!(example.texts);
    let first = answer("next", &json!({"run": run, "texts": texts}));
    assert_eq!(first["change"], change["id"]);
    assert_eq!(first["next"]["step"], "hypothesis");
    assert_eq!(first["may_act"], false);
    for entry in &example.run["entries"].as_array().unwrap()[..=Step::Statement as usize] {
        run = answer("add", &json!({"run": run, "entry": entry}));
    }
    let next = answer("next", &json!({"run": run, "texts": texts}));
    assert_eq!(next["next"]["step"], "inventory");
    assert_eq!(next["may_act"], true);
    assert_eq!(next["open_questions"][0]["id"], "web-pages");
    // Without the current texts no citation is trusted.
    assert_eq!(answer("next", &json!({"run": run}))["may_act"], false);
}

#[test]
fn triage_prints_every_gap_and_digest_prints_what_messages_cite() {
    let mut example = example();
    let mut triage = example.record(Step::Hypothesis)["triage"].clone();
    let mut input =
        json!({"change": example.run["change"], "triage": triage, "texts": example.texts});
    assert_eq!(answer("triage", &input), json!({"missing": []}));
    triage["observed"]["citations"] = json!([]);
    triage["open_questions"][0]["owner"] = json!("");
    input["triage"] = triage;
    let missing = answer("triage", &input)["missing"].clone();
    let names: Vec<&Value> = missing
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["field"])
        .collect();
    assert_eq!(names, ["triage.observed", "triage.open_questions[0].owner"]);

    let digest = answer("digest", example.record(Step::Fix));
    assert_eq!(digest, json!({"sha256": example.sha256(Step::Fix)}));
}

#[test]
fn check_says_whether_a_record_is_complete_and_what_comes_next() {
    let mut example = example();
    let texts = json!(example.texts);
    let mut run = answer("start", &example.run["change"]);
    let mut record = example.record(Step::Hypothesis).clone();
    let checked = answer(
        "check",
        &json!({"run": run, "record": record, "texts": texts}),
    );
    assert_eq!(checked["step"], "hypothesis");
    assert_eq!(checked["accepted"], true);
    assert_eq!(checked["missing"], json!([]));
    assert_eq!(checked["sha256"], example.sha256(Step::Hypothesis));
    assert_eq!(checked["next"]["step"], "evidence");

    record["motive"] = json!({"grade": "unknown", "reason": "nobody said"});
    let refused = answer(
        "check",
        &json!({"run": run, "record": record, "texts": texts}),
    );
    assert_eq!(refused["accepted"], false);
    assert_eq!(refused["missing"][0]["field"], "motive");
    assert_eq!(refused["next"]["step"], "hypothesis");
    assert_eq!(refused["next"]["reason"]["why"], "refused");

    // A complete record does not hide that an earlier step is unfinished.
    let early = example.record(Step::Evidence).clone();
    let early = answer(
        "check",
        &json!({"run": run, "record": early, "texts": texts}),
    );
    assert_eq!(early["accepted"], true);
    assert_eq!(early["next"]["step"], "hypothesis");
    assert_eq!(early["may_act"], false);

    // It agrees with add and next, and stores nothing.
    let entry = json!({"entry": "handoff", "record": example.record(Step::Hypothesis).clone()});
    run = answer("add", &json!({"run": run, "entry": entry}));
    let next = answer("next", &json!({"run": run, "texts": texts}));
    for field in ["change", "next", "may_act", "open_questions"] {
        assert_eq!(next[field], checked[field], "{field}");
    }
}

#[test]
fn triage_takes_the_desk_form_too() {
    let example = example();
    let change = example.run["change"].clone();
    let mut desk = json!({
        "schema_version": "loop-desk-triage.v1",
        "change": change["id"],
        "answer": "Needs a ticket",
        "choice": "Needs a ticket",
        "why": ["The reply says queued: true and no job was added."],
        "sources": ["src/Mcp/MollyTask.php"],
        "next": "Draft one ticket.",
        "group": "judgment"
    });
    let input = |desk: &Value| json!({"change": change, "triage": desk, "texts": example.texts});
    assert_eq!(answer("triage", &input(&desk)), json!({"missing": []}));
    desk["choice"] = Value::Null;
    assert_eq!(answer("triage", &input(&desk)), json!({"missing": []}));
    desk["change"] = json!("0".repeat(64));
    desk["why"] = json!([]);
    desk["sources"] = json!([" "]);
    desk["group"] = Value::Null;
    let missing = answer("triage", &input(&desk))["missing"].clone();
    let names: Vec<&Value> = missing
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["field"])
        .collect();
    assert_eq!(
        names,
        [
            "triage.change",
            "triage.why",
            "triage.sources[0]",
            "triage.group"
        ]
    );
    desk["actor"] = json!("an agent");
    assert!(refusal("triage", &input(&desk).to_string()).contains("actor"));
}

#[test]
fn flags_prints_what_the_newest_crawl_found() {
    let mut example = example();
    let monitor = example.record(Step::Monitor);
    monitor.as_object_mut().unwrap().remove("step");
    let flags = answer("flags", monitor)["flags"].clone();
    let kinds: Vec<&Value> = flags
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["kind"])
        .collect();
    assert_eq!(kinds, ["changed", "parity", "tracking"]);
}

#[test]
fn open_prints_a_change_that_starts_the_next_run() {
    let mut example = example();
    let mut follow_up = example.record(Step::FollowUp).clone();
    follow_up.as_object_mut().unwrap().remove("step");
    let parent = example.run["change"].clone();
    follow_up["work"].as_array_mut().unwrap().truncate(1);
    let mut input = json!({
        "parent": parent, "follow_up": follow_up,
        "provenance": {"recorded_by": "example", "recorded_at": "2026-01-06T10:00:00Z"}
    });
    let runs = answer("open", &input)["runs"].clone();
    assert_eq!(runs[0]["result"], "opened");
    let child = runs[0]["change"].clone();
    assert_eq!(child["parent"], json!({"change": parent["id"], "depth": 1}));
    assert_eq!(answer("start", &child)["change"], child);

    input["open"] = json!([child]);
    let again = json!([{"result": "already_open", "change": child["id"]}]);
    assert_eq!(answer("open", &input)["runs"], again);
    input["open"] = json!([]);
    input["limits"] = json!({"depth": 0, "count": 1});
    assert_eq!(
        answer("open", &input)["runs"][0]["result"],
        "held_for_person"
    );
}

#[test]
fn a_refused_document_exits_with_1_and_says_why_in_json() {
    let mut empty = arrival();
    empty["signal"] = json!("");
    assert_eq!(refusal("change", &empty.to_string()), "signal is empty");
    let mut edited = example().run["change"].clone();
    edited["signal"] = json!("Something else.");
    assert!(refusal("start", &edited.to_string()).contains("signal_sha256"));
    let skip = json!({"entry": "not_needed", "from": "hypothesis", "about": edited["id"], "reason": "in a hurry"});
    let run = answer("start", &example().run["change"]);
    let add = json!({"run": run, "entry": skip}).to_string();
    assert!(refusal("add", &add).contains("may not be skipped"));
    for command in [
        "change", "start", "add", "check", "next", "triage", "digest", "flags", "open",
    ] {
        assert!(!refusal(command, "not json").is_empty());
        let unknown = r#"{"surprise": 1}"#;
        assert!(!refusal(command, unknown).is_empty(), "{command}");
    }
}

#[test]
fn a_usage_error_exits_with_2_and_prints_nothing_on_standard_output() {
    for arguments in [&[][..], &["unknown"], &["next", "extra"]] {
        let output = call(arguments, "{}");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("Usage: molly-loop"));
    }
}

/// One misspelled field in the record of each step: where its object is, the name it should have
/// and the name it gets.
const MISSPELLED: [(Step, &str, &str, &str); 12] = [
    (Step::Hypothesis, "/triage", "condition", "conditon"),
    (
        Step::Evidence,
        "/reproduction",
        "stated_reason",
        "stated_reasn",
    ),
    (Step::Statement, "/plan", "files", "fils"),
    (Step::Inventory, "/items/0/test", "command", "comand"),
    (Step::Fix, "/items/0", "test_sha256", "test_sha265"),
    (Step::SystemCheck, "/results/0", "outcome", "outcom"),
    (Step::PlanComparison, "/resolutions/0", "planned", "planed"),
    (Step::Drafts, "/items/0", "purpose", "purpse"),
    (Step::Publish, "/items/0", "receipt", "reciept"),
    (Step::Monitor, "/crawls/0/visits/0", "parity", "partiy"),
    (Step::Compare, "/review", "checks_run", "check_run"),
    (Step::FollowUp, "", "receipts", "reciepts"),
];

/// The record with the field at `pointer` renamed from `name` to `typo`.
fn misspell(record: &Value, (pointer, name, typo): (&str, &str, &str)) -> Value {
    let mut record = record.clone();
    let object = record
        .pointer_mut(pointer)
        .unwrap()
        .as_object_mut()
        .unwrap();
    let value = object.remove(name).unwrap();
    object.insert(typo.to_owned(), value);
    record
}

fn versioned(record: &Value) -> Value {
    let mut fields = record.clone();
    let step = fields.as_object_mut().unwrap().remove("step").unwrap();
    json!({"step": step, "schema_version": 1, "record": fields})
}

/// What a command prints when it refuses the fields of a record.
fn refused_fields(command: &str, input: &Value) -> Value {
    let output = call(&[command], &input.to_string());
    assert_eq!(output.status.code(), Some(1), "{command}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_misspelled_field_of_any_step_is_refused_with_its_path_and_the_right_name() {
    let mut example = example();
    let change = example.run["change"].clone();
    let empty = answer("start", &change);
    for (step, pointer, name, typo) in MISSPELLED {
        let good = example.record(step).clone();
        let object = pointer.split('/').skip(1).fold(String::new(), |path, key| {
            match key.parse::<usize>() {
                Ok(index) => format!("{path}[{index}]"),
                Err(_) => format!("{path}.{key}"),
            }
        });
        let bad = misspell(&good, (pointer, name, typo));
        for (record, inside) in [(bad.clone(), ""), (versioned(&bad), ".record")] {
            let entry = json!({"entry": "handoff", "record": record});
            let mut saved = empty.clone();
            saved["entries"] = json!([entry]);
            for (command, input, path) in [
                ("add", json!({"run": empty, "entry": entry}), "entry.record"),
                ("check", json!({"run": empty, "record": record}), "record"),
                ("next", json!({"run": saved}), "run.entries[0].record"),
            ] {
                let printed = refused_fields(command, &input);
                let path = format!("{path}{inside}{object}.{typo}");
                let fields = printed["fields"].as_array().unwrap();
                let field = fields.iter().find(|field| field["path"] == json!(path));
                let field = field.unwrap_or_else(|| panic!("{command} {path}: {printed}"));
                assert_eq!(field["kind"], "unknown_field", "{command} {path}");
                assert_eq!(field["suggestion"], name, "{command} {path}");
                let line = format!("{path}: unknown field `{typo}`, did you mean `{name}`?");
                let error = printed["error"].as_str().unwrap();
                assert!(error.contains(&line), "{error}");
            }
            let printed = refused_fields("digest", &record);
            let path = format!("{inside}{object}.{typo}");
            let path = path.trim_start_matches('.');
            let fields = printed["fields"].as_array().unwrap();
            assert!(
                fields.iter().any(|field| field["path"] == path),
                "{printed}"
            );
        }
    }
}

#[test]
fn a_record_gets_the_same_answers_with_and_without_its_version() {
    let mut example = example();
    let mut run = answer("start", &example.run["change"]);
    let mut saved = run.clone();
    for (step, ..) in MISSPELLED {
        let record = example.record(step).clone();
        let with_version = versioned(&record);
        assert_eq!(answer("digest", &record), answer("digest", &with_version));
        let check = |record: &Value| {
            answer(
                "check",
                &json!({"run": run, "record": record, "texts": example.texts}),
            )
        };
        assert_eq!(check(&record), check(&with_version));
        let add = |record: &Value| {
            let entry = json!({"entry": "handoff", "record": record});
            answer("add", &json!({"run": run, "entry": entry}))
        };
        let added = add(&record);
        assert_eq!(added, add(&with_version));
        run = added;
        let entry = json!({"entry": "handoff", "record": with_version});
        saved["entries"].as_array_mut().unwrap().push(entry);
        let next = |run: &Value| answer("next", &json!({"run": run, "texts": example.texts}));
        assert_eq!(next(&run), next(&saved));
    }
}

#[test]
fn an_unfinished_record_is_still_an_answer_and_a_newer_version_is_refused() {
    let mut example = example();
    let run = answer("start", &example.run["change"]);
    let record = json!({"step": "statement"});
    let checked = answer("check", &json!({"run": run, "record": record}));
    assert_eq!(checked["accepted"], false);

    let mut newer = versioned(example.record(Step::Fix));
    newer["schema_version"] = json!(2);
    let printed = refused_fields("check", &json!({"run": run, "record": newer}));
    assert_eq!(printed["fields"][0]["path"], "record.schema_version");
    assert_eq!(printed["fields"][0]["kind"], "unsupported_version");
}

#[test]
fn a_field_that_is_there_twice_is_still_refused() {
    let input = r#"{"step": "fix", "files": [], "files": []}"#;
    assert!(refusal("digest", input).contains("duplicate field"));
}
