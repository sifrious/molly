//! The published schemas accept what the Rust types read and print, and nothing beyond it.

use jsonschema::Validator;
use molly_loop::change::Source;
use molly_loop::entry::Entry;
use molly_loop::facilitator::{Texts, may_act, next};
use molly_loop::run::Run;
use molly_loop::step::Step;
use molly_loop::steps::Record;
use molly_loop::triage_form::{DeskGroup, TriageForm};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn read(path: &str) -> Value {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
}

fn schema(name: &str) -> Value {
    read(&format!(
        "../../resources/contracts/molly-loop/{name}.schema.json"
    ))
}

fn validator(name: &str) -> Validator {
    jsonschema::draft202012::new(&schema(name)).unwrap()
}

fn accepts(name: &str, document: &Value) {
    let errors: Vec<String> = validator(name)
        .iter_errors(document)
        .map(|error| format!("{}: {error}", error.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{name}: {errors:#?}");
}

fn example() -> Value {
    read("tests/fixtures/queue-reply.json")
}

/// The example run with other entries.
fn run_with(entries: &[Value]) -> Value {
    let mut run = example()["run"].take();
    run["entries"] = json!(entries);
    run
}

fn texts_of(values: &Value) -> BTreeSet<String> {
    let values = values.as_array().unwrap().iter();
    values.map(|v| v.as_str().unwrap().to_owned()).collect()
}

/// The value of the tag in each alternative of a tagged enum.
fn tags_of(definition: &Value, tag: &str) -> BTreeSet<String> {
    let alternatives = definition["oneOf"].as_array().unwrap().iter();
    alternatives
        .map(|a| {
            let name = a["properties"][tag]["const"].as_str();
            name.unwrap().to_owned()
        })
        .collect()
}

fn step_names() -> BTreeSet<String> {
    let names = Step::ALL.iter().map(|step| json!(step));
    names.map(|n| n.as_str().unwrap().to_owned()).collect()
}

#[test]
fn the_examples_are_valid() {
    let example = example();
    accepts("run", &example["run"]);
    accepts("texts", &example["texts"]);
    accepts("triage", &example["run"]["entries"][0]["record"]["triage"]);
    accepts("change", &read("tests/fixtures/change.json"));
}

#[test]
fn the_decision_for_every_part_of_the_run_is_valid() {
    let example = example();
    let texts: Texts = serde_json::from_value(example["texts"].clone()).unwrap();
    let entries = example["run"]["entries"].as_array().unwrap();
    for end in 0..=entries.len() {
        let run: Run = serde_json::from_value(run_with(&entries[..end])).unwrap();
        for texts in [&texts, &Texts::default()] {
            let decision = json!({
                "change": run.change().id(),
                "next": next(&run, texts),
                "may_act": may_act(&run, texts),
                "open_questions": run.open_questions(),
            });
            accepts("decision", &decision);
        }
    }
}

#[test]
fn what_check_prints_is_valid_for_every_record() {
    let example = example();
    let entries = example["run"]["entries"].as_array().unwrap();
    for (at, entry) in entries.iter().enumerate() {
        for texts in [&example["texts"], &json!({})] {
            let run = run_with(&entries[..at]);
            let input = json!({"run": run, "record": entry["record"], "texts": texts});
            let printed = molly_loop::command::answer("check", &input.to_string());
            accepts("check", &printed.unwrap().unwrap());
        }
    }
}

#[test]
fn the_desk_schema_and_the_desk_type_name_the_same_fields() {
    let desk = json!({
        "schema_version": "loop-desk-triage.v1", "change": "0".repeat(64), "answer": "Keep watching",
        "choice": null, "why": ["It was seen once."], "sources": ["docs/queue.md"],
        "next": "Look again after the release.", "group": "waiting"
    });
    let form: TriageForm = serde_json::from_value(desk).unwrap();
    assert!(matches!(form, TriageForm::Desk(_)));
    accepts("desk-triage", &json!(form));
    let schema = schema("desk-triage");
    let fields = schema["properties"].as_object().unwrap().keys();
    let printed = json!(form);
    assert!(fields.eq(printed.as_object().unwrap().keys()));
    for group in ["clear", "judgment", "stale", "waiting"] {
        serde_json::from_value::<DeskGroup>(json!(group)).unwrap();
    }
    assert_eq!(
        schema["properties"]["group"]["enum"],
        json!(["clear", "judgment", "stale", "waiting"])
    );
}

#[test]
fn a_change_with_a_wrong_value_is_invalid() {
    let good = read("tests/fixtures/change.json");
    for (field, value) in [
        ("source", json!("carrier_pigeon")),
        ("source", json!("follow_up")),
        ("schema_version", json!("loop-change.v2")),
        ("signal", json!(" ")),
        ("extra", json!(1)),
    ] {
        let mut bad = good.clone();
        bad[field] = value;
        assert!(!validator("change").is_valid(&bad), "{field}");
    }
}

#[test]
fn a_run_with_a_wrong_value_is_invalid() {
    for (place, field, value) in [
        ("", "schema_version", json!("loop-run.v2")),
        ("", "extra", json!(1)),
        ("/entries/0", "entry", json!("shrug")),
        ("/entries/0/record", "extra", json!(1)),
        ("/entries/0/record/triage/actor", "grade", json!("certain")),
    ] {
        let mut bad = example()["run"].take();
        bad.pointer_mut(place).unwrap()[field] = value;
        assert!(!validator("run").is_valid(&bad), "{place}/{field}");
    }
}

#[test]
fn the_schema_lists_every_source() {
    use Source::{FollowUp, MergeRequest, Mixpanel, Other, Prompt, Review, Sentry, Telegram};
    let all = [
        MergeRequest,
        Telegram,
        Sentry,
        Mixpanel,
        Prompt,
        Review,
        FollowUp,
        Other,
    ];
    // A new source does not compile until it is added here and to the list above.
    for source in all {
        match source {
            MergeRequest | Telegram | Sentry | Mixpanel | Prompt | Review | FollowUp | Other => {}
        }
    }
    let names = texts_of(&json!(all));
    for file in ["change", "run"] {
        assert_eq!(texts_of(&schema(file)["$defs"]["source"]["enum"]), names);
    }
}

#[test]
fn a_statement_with_seams_is_valid() {
    let absent = json!({"grade": "unknown", "reason": "The guide shows no example."});
    let seam = json!({"name": "MCP Tools", "documentation": [absent], "patterns": [], "advice": ["Return text."]});
    let statement = json!({"step": "statement", "seams": [seam]});
    let record: Record = serde_json::from_value(statement.clone()).unwrap();
    for record in [statement, json!(record)] {
        let entry = json!({"entry": "handoff", "record": record});
        accepts("run", &run_with(&[entry]));
    }
}

#[test]
fn the_schema_lists_every_step_and_the_fields_of_its_record() {
    let run = schema("run");
    assert_eq!(texts_of(&run["$defs"]["step"]["enum"]), step_names());
    let decision = schema("decision");
    assert_eq!(texts_of(&decision["$defs"]["step"]["enum"]), step_names());
    let records = &run["$defs"]["record"];
    assert_eq!(tags_of(records, "step"), step_names());
    for step in Step::ALL {
        // An empty record loads, and prints every field that it has.
        let empty = json!({"step": step});
        let record: Record = serde_json::from_value(empty.clone()).unwrap();
        for record in [empty, json!(record)] {
            let entry = json!({"entry": "handoff", "record": record});
            accepts("run", &run_with(&[entry]));
        }
    }
}

fn an_entry_of_each_kind() -> Vec<Value> {
    let by = json!({"kind": "person", "name": "maintainer"});
    let question =
        json!({"id": "q", "text": "Which?", "owner": "maintainer", "affects_plan": true});
    vec![
        json!({"entry": "handoff", "record": {"step": "drafts"}}),
        json!({"entry": "need_context", "from": "fix", "about": "a", "missing": ["plan"]}),
        json!({"entry": "challenge", "from": "fix", "about": "a", "reason": "r", "citations": []}),
        json!({"entry": "blocked", "from": "fix", "about": "a", "question": question}),
        json!({"entry": "not_needed", "from": "monitor", "about": "a", "reason": "r"}),
        json!({"entry": "stopped", "from": "fix", "cause": "crashed", "known": "k"}),
        json!({"entry": "answer", "question": "q", "text": "t", "by": by}),
        json!({"entry": "close", "reason": "r", "by": by}),
    ]
}

#[test]
fn the_schema_lists_every_entry_and_its_fields() {
    let mut names = BTreeSet::new();
    for value in an_entry_of_each_kind() {
        let entry: Entry = serde_json::from_value(value).unwrap();
        // A new entry does not compile until it is added here and to the list above.
        let name = match &entry {
            Entry::Handoff { .. } => "handoff",
            Entry::NeedContext { .. } => "need_context",
            Entry::Challenge { .. } => "challenge",
            Entry::Blocked { .. } => "blocked",
            Entry::NotNeeded { .. } => "not_needed",
            Entry::Stopped { .. } => "stopped",
            Entry::Answer { .. } => "answer",
            Entry::Close { .. } => "close",
        };
        names.insert(name.to_owned());
        accepts("run", &run_with(&[json!(entry)]));
    }
    assert_eq!(names.len(), 8);
    assert_eq!(tags_of(&schema("run")["$defs"]["entry"], "entry"), names);
}
