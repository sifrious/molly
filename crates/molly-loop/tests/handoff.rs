//! The step documents: reading them, refusing them field by field, upgrading saved records,
//! and the input that each step receives.

use molly_loop::entry::Entry;
use molly_loop::facilitator::{Texts, missing};
use molly_loop::handoff::{
    CopiedField, ErrorKind, EvidenceOutput, FieldError, GroupContext, InventoryOutput,
    SCHEMA_VERSION, StatementOutput, StepInput, StepOutput, SystemCheckOutput, check_against,
    format_repair_prompt, read, read_step_record, schema_files, upgrade_step_record,
};
use molly_loop::run::Run;
use molly_loop::step::Step;
use molly_loop::steps::Record;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

fn read_file(path: &str) -> Value {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
}

fn example() -> Value {
    read_file("tests/fixtures/queue-reply.json")
}

/// The step records of the example run, as version 0 keeps them: tagged, with no version.
fn saved_records() -> Vec<Value> {
    let example = example();
    let entries = example["run"]["entries"].as_array().unwrap().iter();
    entries.map(|entry| entry["record"].clone()).collect()
}

/// The output document of a step, version 1, made from the example's record.
fn output_document(step: &str) -> Value {
    let records = saved_records().into_iter();
    let mut record = records.into_iter().find(|r| r["step"] == step).unwrap();
    record.as_object_mut().unwrap().remove("step");
    json!({"schema_version": SCHEMA_VERSION, "record": record})
}

fn schema(name: &str) -> Value {
    let files = schema_files().into_iter();
    files.into_iter().find(|(file, _)| file == name).unwrap().1
}

/// Sets the value at a JSON pointer. An index one past the end of a list adds to it.
fn set(document: &mut Value, pointer: &str, value: Value) {
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    match document.pointer_mut(parent).unwrap() {
        Value::Object(fields) => {
            fields.insert(key.to_owned(), value);
        }
        Value::Array(items) => {
            let index: usize = key.parse().unwrap();
            if index == items.len() {
                items.push(value);
            } else {
                items[index] = value;
            }
        }
        other => panic!("{pointer}: {other} holds no field"),
    }
}

fn kinds(errors: &[FieldError]) -> Vec<(&str, ErrorKind)> {
    let pairs = errors.iter().map(|error| (error.path.as_str(), error.kind));
    pairs.collect()
}

#[test]
fn every_saved_record_of_version_0_upgrades_to_version_1() {
    for saved in saved_records() {
        let step = saved["step"].clone();
        let record: Record = serde_json::from_value(saved.clone()).unwrap();
        let upgraded = upgrade_step_record(saved.clone()).unwrap();
        assert_eq!(upgraded["step"], step);
        assert_eq!(upgraded["schema_version"], json!(SCHEMA_VERSION));
        let mut fields = saved.as_object().unwrap().clone();
        fields.remove("step");
        assert_eq!(upgraded["record"], Value::Object(fields), "{step}");
        let output = read_step_record(saved).unwrap();
        assert_eq!(output, StepOutput::new(record.clone()), "{step}");
        assert_eq!(output.into_record(), record, "{step}");
    }
}

/// A saved record may leave out fields that have a default. The current version prints
/// every field, and reads back the same.
#[test]
fn a_record_of_the_current_version_reads_unchanged() {
    for saved in saved_records() {
        let printed = json!(read_step_record(saved).unwrap());
        assert_eq!(upgrade_step_record(printed.clone()).unwrap(), printed);
        let output: StepOutput = read(&printed).unwrap();
        assert_eq!(json!(output), printed);
    }
}

#[test]
fn a_record_from_a_newer_build_is_refused_by_its_version() {
    let newer = json!({"step": "fix", "schema_version": 2, "record": {"future": true}});
    let errors = read_step_record(newer).unwrap_err();
    assert_eq!(
        kinds(&errors),
        [("schema_version", ErrorKind::UnsupportedVersion)]
    );
    assert_eq!(errors[0].message, "schema_version 2 is not supported");
    assert_eq!(errors[0].allowed_values, ["1"]);
    let text = json!({"step": "fix", "schema_version": "1", "record": {}});
    let errors = read_step_record(text).unwrap_err();
    assert_eq!(kinds(&errors), [("schema_version", ErrorKind::InvalidType)]);
    assert_eq!(
        errors[0].message,
        "invalid type: a string, expected an integer"
    );
    let errors = read_step_record(json!(["fix"])).unwrap_err();
    assert_eq!(
        errors[0].message,
        "invalid type: a list, expected an object"
    );
}

#[test]
fn a_saved_record_without_a_step_is_refused_after_the_upgrade() {
    let errors = read_step_record(json!({"items": []})).unwrap_err();
    assert_eq!(kinds(&errors), [("step", ErrorKind::MissingField)]);
    assert_eq!(errors[0].allowed_values.len(), Step::ALL.len());
}

#[test]
fn the_envelopes_tag_every_step_by_its_name() {
    let names: Vec<Value> = Step::ALL.iter().map(|step| json!(step)).collect();
    for file in ["input.schema.json", "output.schema.json"] {
        let alternatives = schema(file)["oneOf"].as_array().unwrap().clone();
        let tags: Vec<Value> = alternatives
            .iter()
            .map(|a| a["properties"]["step"]["const"].clone())
            .collect();
        assert_eq!(tags, names, "{file}");
    }
}

#[test]
fn every_output_prints_the_document_that_reads_it_back() {
    for saved in saved_records() {
        let record: Record = serde_json::from_value(saved).unwrap();
        let step = record.step();
        let output = StepOutput::new(record);
        assert_eq!(output.step(), step);
        let printed = json!(output);
        assert!(check_against(&schema("output.schema.json"), &printed).is_empty());
        let mut alone = printed.clone();
        alone.as_object_mut().unwrap().remove("step");
        let file = format!("{step}.output.schema.json");
        assert!(check_against(&schema(&file), &alone).is_empty(), "{file}");
        assert_eq!(read::<StepOutput>(&printed).unwrap(), output);
    }
}

/// The cases in `tests/fixtures/handoff-refusals.json` are shared with
/// `tests/Unit/Loop/StepDtoParityTest.php`, so both languages refuse them the same way.
#[test]
fn the_shared_refusal_cases_give_the_listed_errors() {
    let cases = read_file("tests/fixtures/handoff-refusals.json");
    for case in cases.as_array().unwrap() {
        let name = case["case"].as_str().unwrap();
        let step = case["step"].as_str().unwrap();
        let mut document = output_document(step);
        for (pointer, value) in case["set"].as_object().unwrap() {
            set(&mut document, pointer, value.clone());
        }
        for pointer in case["remove"].as_array().into_iter().flatten() {
            let key = pointer.as_str().unwrap().trim_start_matches('/');
            document.as_object_mut().unwrap().remove(key);
        }
        let schema = schema(&format!("{step}.output.schema.json"));
        let errors = check_against(&schema, &document);
        assert_eq!(json!(errors), case["errors"], "{name}");
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        assert!(
            !validator.is_valid(&document),
            "{name}: a JSON Schema validator took it"
        );
    }
}

#[test]
fn regression_null_for_a_field_that_is_not_optional() {
    let mut document = output_document("statement");
    set(&mut document, "/record/plan/id", Value::Null);
    let errors = read::<StatementOutput>(&document).unwrap_err();
    assert_eq!(kinds(&errors), [("record.plan.id", ErrorKind::InvalidType)]);
    assert_eq!(errors[0].message, "invalid type: null, expected a string");
    let serde = serde_json::from_value::<StatementOutput>(document).unwrap_err();
    assert!(
        serde.to_string().starts_with("invalid type: null"),
        "{serde}"
    );
}

#[test]
fn regression_unknown_field_exit_code() {
    let mut document = output_document("evidence");
    set(&mut document, "/record/reproduction/exit_code", json!(1));
    let errors = read::<EvidenceOutput>(&document).unwrap_err();
    let path = "record.reproduction.exit_code";
    assert_eq!(kinds(&errors), [(path, ErrorKind::UnknownField)]);
    assert_eq!(errors[0].suggestion, None);
    let fields = [
        "path",
        "sha256",
        "command",
        "stated_reason",
        "output",
        "runs",
    ];
    assert_eq!(errors[0].allowed_values, fields);
}

#[test]
fn regression_unknown_field_grade() {
    let mut document = output_document("system_check");
    set(&mut document, "/record/results/0/grade", json!("observed"));
    let errors = read::<SystemCheckOutput>(&document).unwrap_err();
    let path = "record.results[0].grade";
    assert_eq!(kinds(&errors), [(path, ErrorKind::UnknownField)]);
    assert_eq!(errors[0].suggestion, None);
    assert_eq!(errors[0].allowed_values, ["system", "outcome", "because"]);
}

#[test]
fn regression_unknown_field_lock_command() {
    let mut document = output_document("inventory");
    set(
        &mut document,
        "/record/items/0/test/lock_command",
        json!("pest"),
    );
    let errors = read::<InventoryOutput>(&document).unwrap_err();
    let path = "record.items[0].test.lock_command";
    assert_eq!(kinds(&errors), [(path, ErrorKind::UnknownField)]);
    assert_eq!(errors[0].suggestion.as_deref(), Some("command"));
    assert!(errors[0].allowed_values.contains(&"command".to_owned()));
}

#[test]
fn regression_unknown_variant_h() {
    let mut document = output_document("statement");
    set(
        &mut document,
        "/record/plan/review/checks_run/0",
        json!("H"),
    );
    let errors = read::<StatementOutput>(&document).unwrap_err();
    let path = "record.plan.review.checks_run[0]";
    assert_eq!(kinds(&errors), [(path, ErrorKind::InvalidVariant)]);
    assert_eq!(errors[0].message, "unknown variant `H`");
    assert_eq!(
        errors[0].allowed_values,
        ["A", "B", "C", "D", "E", "F", "G"]
    );
}

#[test]
fn the_repair_prompt_names_each_field_and_what_to_do() {
    let mut document = output_document("statement");
    set(&mut document, "/record/plan/id", Value::Null);
    set(
        &mut document,
        "/record/plan/review/checks_run/0",
        json!("H"),
    );
    set(&mut document, "/record/plan/undo/lock_command", json!("x"));
    set(&mut document, "/record/stories/0/grade", json!("observed"));
    let errors = read::<StatementOutput>(&document).unwrap_err();
    let prompt = format_repair_prompt("statement output", &errors);
    let expected = "The statement output was refused. Fix 4 fields and send the whole document again:
- `record.stories[0].grade`: unknown field `grade`. Remove it. Valid fields: `id`, `expectation`, `text`, `on_screen`.
- `record.plan.id`: invalid type: null, expected a string.
- `record.plan.undo.lock_command`: unknown field `lock_command`. Remove it. Valid fields: `how`, `permanent`, `agreed_by`.
- `record.plan.review.checks_run[0]`: unknown variant `H`. Use one of: `A`, `B`, `C`, `D`, `E`, `F`, `G`.
Keep every other field as it is.";
    assert_eq!(prompt, expected);
    let mut document = output_document("inventory");
    set(
        &mut document,
        "/record/items/0/test/lock_command",
        json!("x"),
    );
    let errors = read::<InventoryOutput>(&document).unwrap_err();
    let prompt = format_repair_prompt("inventory output", &errors);
    assert!(prompt.contains(
        "`record.items[0].test.lock_command`: unknown field `lock_command`. Rename it to `command`."
    ));
    let errors = read_step_record(json!({"step": "fix", "schema_version": 3})).unwrap_err();
    let prompt = format_repair_prompt("fix output", &errors);
    assert!(prompt.contains(
        "`schema_version`: schema_version 3 is not supported. Write the document in version `1`."
    ));
}

/// The prompt goes to a model, so it follows the writing rules of the project: no em dash,
/// no filler and no apology.
#[test]
fn the_repair_prompt_has_no_stock_phrasing() {
    let mut document = output_document("hypothesis");
    set(&mut document, "/record/motive", json!({"text": "x"}));
    set(&mut document, "/record/environment", Value::Null);
    let errors = read_step_record(document.clone());
    assert!(errors.is_err());
    let errors = check_against(&schema("hypothesis.output.schema.json"), &document);
    let prompt = format_repair_prompt("hypothesis output", &errors).to_lowercase();
    for banned in [
        "\u{2014}",
        "please",
        "sorry",
        "apolog",
        "kindly",
        "note that",
        "ensure",
    ] {
        assert!(!prompt.contains(banned), "{banned:?} in {prompt}");
    }
    assert!(prompt.contains("add it with one of") || prompt.contains("use one of"));
}

fn example_run() -> (Run, Texts) {
    let example = example();
    let run: Run = serde_json::from_value(example["run"].clone()).unwrap();
    let texts: Texts = serde_json::from_value(example["texts"].clone()).unwrap();
    (run, texts)
}

/// A run with the change of the example and these records, in this order.
fn run_of(run: &Run, records: impl IntoIterator<Item = Record>) -> Run {
    let mut small = Run::new(run.change().clone());
    for record in records {
        small.add(Entry::Handoff { record }).unwrap();
    }
    small
}

#[test]
fn the_input_of_every_step_of_the_example_is_a_valid_document() {
    let (run, _) = example_run();
    for step in Step::ALL {
        let input = StepInput::from_run(&run, step).unwrap();
        assert_eq!(input.step(), step);
        assert_eq!(input.change(), run.change());
        let printed = json!(input);
        assert!(check_against(&schema("input.schema.json"), &printed).is_empty());
        let mut alone = printed.clone();
        alone.as_object_mut().unwrap().remove("step");
        let file = format!("{step}.input.schema.json");
        assert!(check_against(&schema(&file), &alone).is_empty(), "{file}");
        assert_eq!(StepInput::read(&printed).unwrap(), input);
        assert_eq!(read::<StepInput>(&printed).unwrap(), input);
    }
}

/// Checking a step's record against only its input finds the same gaps as checking it
/// against the whole run. An earlier record whose absence changes those gaps is one the
/// check reads, so the input has to carry it.
#[test]
fn the_input_carries_every_record_that_the_check_reads() {
    let (run, texts) = example_run();
    for step in Step::ALL {
        let input = StepInput::from_run(&run, step).unwrap();
        let carried: Vec<Step> = input.records().iter().map(Record::step).collect();
        let own = run.record(step).cloned().unwrap();
        let alone = run_of(&run, input.records().into_iter().chain([own.clone()]));
        assert_eq!(
            missing(&alone, &texts, step),
            missing(&run, &texts, step),
            "{step}"
        );
        for before in Step::ALL.into_iter().filter(|before| *before < step) {
            let others = Step::ALL.into_iter().filter(|s| *s < step && *s != before);
            let records = others.filter_map(|s| run.record(s).cloned());
            let without = run_of(&run, records.chain([own.clone()]));
            let reads = missing(&without, &texts, step) != missing(&run, &texts, step);
            assert!(!reads || carried.contains(&before), "{step} reads {before}");
        }
    }
}

/// A step that writes about the change or watches it needs the fix, not only the records that
/// its check reads.
#[test]
fn the_later_steps_receive_the_fix_and_what_they_write_about() {
    use Step::{Fix, Inventory, Monitor, PlanComparison, Publish, Statement, SystemCheck};
    let (run, _) = example_run();
    let before_follow_up: Vec<Step> = Step::ALL
        .into_iter()
        .filter(|s| *s < Step::FollowUp)
        .collect();
    for (step, expected) in [
        (PlanComparison, vec![Statement, Inventory, Fix, SystemCheck]),
        (Step::Drafts, vec![Statement, Fix, PlanComparison]),
        (Monitor, vec![Fix, Publish]),
        (Step::Compare, vec![Statement, Fix, Monitor]),
        (Step::FollowUp, before_follow_up),
    ] {
        let input = StepInput::from_run(&run, step).unwrap();
        let carried: Vec<Step> = input.records().iter().map(Record::step).collect();
        assert_eq!(carried, expected, "{step}");
    }
}

/// The gaps of the example's statement with these seams.
fn gaps_with_seams(seams: Option<Value>) -> Vec<String> {
    let (run, texts) = example_run();
    let mut document = saved_records()
        .into_iter()
        .find(|r| r["step"] == "statement")
        .unwrap();
    if let Some(seams) = seams {
        document["seams"] = seams;
    }
    let statement: Record = serde_json::from_value(document).unwrap();
    let hypothesis = run.record(Step::Hypothesis).cloned().unwrap();
    let evidence = run.record(Step::Evidence).cloned().unwrap();
    let small = run_of(&run, [hypothesis, evidence, statement]);
    let gaps = json!(missing(&small, &texts, Step::Statement));
    let gaps = gaps.as_array().unwrap().iter();
    gaps.map(|gap| gap["field"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_statement_may_leave_out_its_seams_and_keeps_its_digest() {
    assert!(gaps_with_seams(None).is_empty());
    let (run, _) = example_run();
    let printed = json!(run.record(Step::Statement).unwrap());
    assert!(printed.get("seams").is_none());
}

#[test]
fn each_listed_seam_needs_a_name_and_documentation_that_is_cited_or_marked_as_not_found() {
    let statement = saved_records()
        .into_iter()
        .find(|r| r["step"] == "statement")
        .unwrap();
    let cited = statement["location"].clone();
    let absent = json!({"grade": "unknown", "reason": "The MCP Tools guide shows no example."});
    let seam =
        |documentation: Value| json!([{"name": "MCP Tools", "documentation": documentation}]);
    assert!(gaps_with_seams(Some(seam(json!([cited])))).is_empty());
    assert!(gaps_with_seams(Some(seam(json!([absent])))).is_empty());
    assert_eq!(gaps_with_seams(Some(json!([]))), ["seams"]);
    assert_eq!(
        gaps_with_seams(Some(seam(json!([])))),
        ["seams[0].documentation"]
    );
    let unnamed = json!([{"documentation": [absent]}]);
    assert_eq!(gaps_with_seams(Some(unnamed)), ["seams[0].name"]);
    let uncited = json!([{"grade": "assumed", "text": "Tools return text."}]);
    assert_eq!(
        gaps_with_seams(Some(seam(uncited))),
        ["seams[0].documentation[0]"]
    );
}

#[test]
fn an_input_without_a_record_that_the_step_needs_is_refused() {
    let (run, _) = example_run();
    let hypothesis = run.record(Step::Hypothesis).cloned();
    let early = run_of(&run, hypothesis);
    let refused = StepInput::from_run(&early, Step::Fix).unwrap_err();
    assert_eq!(refused.0, "the fix input needs a current statement record");
    let publish = StepInput::from_run(&early, Step::Publish).unwrap();
    assert_eq!(json!(publish)["drafts"], Value::Null);
}

#[test]
fn an_input_refuses_a_missing_change_and_a_change_that_does_not_add_up() {
    let (run, _) = example_run();
    let mut input = json!(StepInput::from_run(&run, Step::Evidence).unwrap());
    input.as_object_mut().unwrap().remove("change");
    let errors = StepInput::read(&input).unwrap_err();
    assert_eq!(kinds(&errors), [("change", ErrorKind::MissingField)]);
    let mut input = json!(StepInput::from_run(&run, Step::Evidence).unwrap());
    input["change"]["signal"] = json!("Another signal.");
    let errors = StepInput::read(&input).unwrap_err();
    assert_eq!(kinds(&errors), [("change", ErrorKind::InvalidValue)]);
    assert_eq!(
        errors[0].message,
        "signal_sha256 is not the digest of the signal"
    );
    input["change"]["schema_version"] = json!("loop-change.v2");
    let errors = StepInput::read(&input).unwrap_err();
    let path = "change.schema_version";
    assert_eq!(kinds(&errors), [(path, ErrorKind::UnsupportedVersion)]);
    assert_eq!(errors[0].allowed_values, ["loop-change.v1"]);
}

#[test]
fn an_input_takes_a_group_context_and_refuses_an_unknown_field_in_it() {
    let (run, _) = example_run();
    for step in Step::ALL {
        let input = StepInput::from_run(&run, step).unwrap();
        assert_eq!(input.group_context(), None);
        assert!(json!(input).get("group_context").is_none(), "{step}");
        let context = GroupContext {
            guidance: Some("Keep the change in one file.".to_owned()),
            copied: vec![CopiedField {
                from: Step::Statement,
                sha256: run.record(Step::Statement).unwrap().sha256(),
                field: "plan.files".to_owned(),
                value: json!(["src/Mcp/MollyTask.php"]),
            }],
        };
        let input = input.with_group_context(context.clone());
        assert_eq!(input.group_context(), Some(&context));
        let mut printed = json!(input);
        assert_eq!(StepInput::read(&printed).unwrap(), input);

        printed["group_context"]["guidence"] = json!("Typo.");
        let errors = StepInput::read(&printed).unwrap_err();
        assert_eq!(
            kinds(&errors),
            [("group_context.guidence", ErrorKind::UnknownField)]
        );
        assert_eq!(errors[0].suggestion.as_deref(), Some("guidance"));
    }
}
