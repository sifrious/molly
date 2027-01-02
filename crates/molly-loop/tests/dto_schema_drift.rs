//! The checked-in step schemas, and the example documents beside them, are the ones that the
//! Rust types make now.
//!
//! After a change to a step record or a handoff document, write them again with
//! `MOLLY_WRITE_SCHEMAS=1 cargo test -p molly-loop --test dto_schema_drift`, and review the
//! diff with the PHP mirror in `src/Loop/Handoff/`.

use molly_loop::handoff::{StepInput, read_step_record, result_schema_files, schema_files};
use molly_loop::run::Run;
use molly_loop::step::Step;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every generated schema, by its folder in `resources/contracts/molly-loop`.
fn folders() -> [(PathBuf, Vec<(String, Value)>); 2] {
    let contracts = manifest().join("../../resources/contracts/molly-loop");
    [
        (contracts.join("steps"), schema_files()),
        (contracts.join("results"), result_schema_files()),
    ]
}

fn every_schema() -> impl Iterator<Item = (PathBuf, Value)> {
    let files = |(folder, files): (PathBuf, Vec<(String, Value)>)| {
        let path = move |(name, schema): (String, Value)| (folder.join(name), schema);
        files.into_iter().map(path)
    };
    folders().into_iter().flat_map(files)
}

fn writing() -> bool {
    std::env::var_os("MOLLY_WRITE_SCHEMAS").is_some()
}

fn write(path: &Path, document: &Value) {
    let text = serde_json::to_string_pretty(document).unwrap();
    fs::write(path, text + "\n").unwrap();
}

/// What Rust prints for the example run: the output of each saved record after the upgrade,
/// and the input of each step. `tests/Unit/Loop/StepDtoParityTest.php` prints the same.
#[test]
fn the_example_documents_are_the_ones_that_rust_prints() {
    let example: Value = read(&manifest().join("tests/fixtures/queue-reply.json"));
    let run: Run = serde_json::from_value(example["run"].clone()).unwrap();
    let entries = example["run"]["entries"].as_array().unwrap().iter();
    let saved = entries.map(|entry| entry["record"].clone());
    let outputs: Vec<Value> = saved
        .map(|record| json!(read_step_record(record).unwrap()))
        .collect();
    let inputs = Step::ALL.map(|step| json!(StepInput::from_run(&run, step).unwrap()));
    let printed = json!({"outputs": outputs, "inputs": inputs});
    let path = manifest().join("tests/fixtures/handoff-example.json");
    if writing() {
        write(&path, &printed);
        return;
    }
    let found: Value = read(&path);
    assert!(
        found == printed,
        "tests/fixtures/handoff-example.json differs from what Rust prints. Write it again \
         with MOLLY_WRITE_SCHEMAS=1 cargo test -p molly-loop --test dto_schema_drift"
    );
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn the_checked_in_schemas_match_the_rust_types() {
    let mut drifted = Vec::new();
    for (path, schema) in every_schema() {
        if writing() {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            write(&path, &schema);
            continue;
        }
        let found = fs::read_to_string(&path).ok();
        let found: Option<Value> = found.and_then(|text| serde_json::from_str(&text).ok());
        if found.as_ref() != Some(&schema) {
            drifted.push(path);
        }
    }
    assert!(
        drifted.is_empty(),
        "these schemas differ from the Rust types: {drifted:?}. Write them again with \
         MOLLY_WRITE_SCHEMAS=1 cargo test -p molly-loop --test dto_schema_drift"
    );
}

#[test]
fn the_folders_hold_no_other_schema() {
    if writing() {
        return;
    }
    for (folder, files) in folders() {
        let expected: BTreeSet<String> = files.into_iter().map(|(name, _)| name).collect();
        let entries = fs::read_dir(folder).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let found: BTreeSet<String> = names.filter(|name| name.ends_with(".json")).collect();
        assert_eq!(found, expected);
    }
}

#[test]
fn every_schema_is_a_valid_draft_2020_12_schema() {
    for (path, schema) in every_schema() {
        let name = path.display();
        assert_eq!(
            schema["$schema"], "https://json-schema.org/draft/2020-12/schema",
            "{name}"
        );
        let built = jsonschema::draft202012::new(&schema);
        assert!(built.is_ok(), "{name}: {:?}", built.err());
    }
}
