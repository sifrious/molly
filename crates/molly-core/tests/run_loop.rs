//! `molly-core run --loop`: the loop's records decide whether a run starts, and a finished run
//! leaves the entry that the loop needs next. The model is a fake on a loopback address.

mod support;

use std::path::{Path, PathBuf};

use molly_verify::sha256_hex;
use serde_json::{Value, json};
use support::{FIXED, FakeOllama, Reply, Run, WRONG, fake_ollama};

/// The loop document of the sample change up to its inventory, for the task of `fixtures/m1`.
fn ready() -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sample = root.join("../molly-loop/tests/fixtures/queue-reply.json");
    let mut document: Value =
        serde_json::from_slice(&std::fs::read(sample).expect("sample")).expect("JSON");
    let test = root.join("../molly-run/fixtures/m1/calc/tests/arith.rs");
    let sha256 = sha256_hex(&std::fs::read(test).expect("test"));
    let entries = document["run"]["entries"].as_array_mut().expect("entries");
    entries.truncate(4);
    entries[2]["record"]["plan"]["files"] = json!(["src/lib.rs"]);
    for item in entries[3]["record"]["items"].as_array_mut().expect("items") {
        item["test"]["path"] = json!("tests/arith.rs");
        item["test"]["sha256"] = json!(sha256);
    }
    document
}

fn assert_valid(schema: &str, document: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../resources/contracts/molly-loop")
        .join(schema);
    let schema: Value =
        serde_json::from_slice(&std::fs::read(path).expect("schema")).expect("JSON");
    let validator = jsonschema::draft202012::new(&schema).expect("the schema compiles");
    let errors = validator.iter_errors(document);
    let errors: Vec<String> = errors.map(|error| error.to_string()).collect();
    assert!(errors.is_empty(), "{errors:?}\n{document}");
}

struct Started {
    run: Run,
    model: FakeOllama,
    code: i32,
    printed: Value,
}

fn start(run_id: &'static str, document: &Value, replies: Vec<Reply>) -> Started {
    let model = fake_ollama(replies);
    let mut run = Run::new(run_id, &model.url);
    std::fs::create_dir_all(&run.root).expect("folder");
    let file = run.root.join("loop.json");
    std::fs::write(&file, document.to_string()).expect("loop file");
    run.extra = vec!["--loop".to_owned(), file.display().to_string()];
    let (code, printed) = run.once();
    Started {
        run,
        model,
        code,
        printed,
    }
}

impl Started {
    /// Nothing was asked and nothing was made. Gives the document that says why.
    fn refused(self, code: &str) -> Value {
        assert_eq!(self.code, 7, "{}", self.printed);
        assert_eq!(self.printed["error"], "loop_not_ready");
        assert_eq!(self.printed["code"], code, "{}", self.printed);
        assert_eq!(self.model.hits() + self.model.warmups(), 0);
        assert!(!self.run.root.join("state").exists());
        assert!(!self.run.root.join("evidence").exists());
        assert_valid("run-refusal.schema.json", &self.printed);
        let _ = std::fs::remove_dir_all(&self.run.root);
        self.printed
    }

    fn result(&self) -> Value {
        let evidence = PathBuf::from(self.printed["evidence"].as_str().expect("evidence"));
        let bytes = std::fs::read(evidence.join("loop-result.json")).expect("loop result");
        let result = serde_json::from_slice(&bytes).expect("JSON");
        assert_valid("run-result.schema.json", &result);
        result
    }
}

#[test]
fn a_run_that_the_loop_allows_hands_back_its_fix() {
    let started = start("loop-pass", &ready(), vec![Reply::Answer(FIXED)]);
    assert_eq!(started.code, 0, "{}", started.printed);
    let result = started.result();
    let record = &result["entry"]["record"];
    assert_eq!(result["entry"]["entry"], "handoff");
    assert_eq!(record["step"], "fix");
    assert_eq!(record["delivery"], "branch");
    assert_eq!(record["files"], json!(["src/lib.rs"]));
    assert_eq!(record["items"][0]["story"], "mcp-start");
    // Molly ran the tests once and made no capture, and says so instead of calling it complete.
    let missing = result["missing"].to_string();
    assert!(missing.contains("items[mcp-start].runs"), "{missing}");
    assert!(missing.contains("control"), "{missing}");
    assert!(!missing.contains("diff"), "{missing}");
    let _ = std::fs::remove_dir_all(&started.run.root);
}

#[test]
fn a_run_without_a_pass_hands_back_why_it_stopped() {
    let started = start("loop-fail", &ready(), vec![Reply::Answer(WRONG)]);
    assert_ne!(started.code, 0, "{}", started.printed);
    let result = started.result();
    assert_eq!(result["entry"]["entry"], "stopped");
    assert_eq!(result["entry"]["from"], "fix");
    let known = result["entry"]["known"].as_str().expect("known");
    let verdict = started.printed["verdict"].as_str().expect("verdict");
    assert!(known.starts_with(verdict), "{known}");
    assert_eq!(result["next"]["action"], "stopped");
    let _ = std::fs::remove_dir_all(&started.run.root);
}

#[test]
fn an_unfinished_early_step_keeps_the_run_from_starting() {
    for (count, step) in [
        (0, "hypothesis"),
        (1, "evidence"),
        (2, "statement"),
        (3, "inventory"),
    ] {
        let mut document = ready();
        let entries = document["run"]["entries"].as_array_mut().expect("entries");
        entries.truncate(count);
        let refused = start("loop-early", &document, Vec::new()).refused("step_unfinished");
        assert_eq!(refused["next"]["step"], step);
        assert_eq!(refused["needs_person"], false);
    }
}

#[test]
fn an_incomplete_statement_is_named_by_its_gap() {
    let mut document = ready();
    let statement = &mut document["run"]["entries"][2]["record"];
    statement
        .as_object_mut()
        .expect("record")
        .shift_remove("condition");
    let refused = start("loop-gap", &document, Vec::new()).refused("step_unfinished");
    assert_eq!(
        refused["message"],
        "Molly did not start: statement: condition: unknown: not given"
    );
}

#[test]
fn an_open_question_needs_a_person() {
    let mut document = ready();
    let change = document["run"]["change"]["id"].clone();
    let question = json!({"id": "which-reply", "text": "Which reply do agents expect?",
        "owner": "the owner of the tool", "affects_plan": true});
    let entries = document["run"]["entries"].as_array_mut().expect("entries");
    entries.push(json!({"entry": "blocked", "from": "fix", "about": change, "question": question}));
    let refused = start("loop-question", &document, Vec::new()).refused("needs_person");
    assert_eq!(refused["needs_person"], true);
    assert_eq!(
        refused["problems"],
        json!(["Which reply do agents expect?"])
    );
}

#[test]
fn a_changed_source_text_keeps_the_run_from_starting() {
    let mut document = ready();
    for text in document["texts"]["base"].as_array_mut().expect("texts") {
        text["sha256"] = json!("0".repeat(64));
    }
    start("loop-stale", &document, Vec::new()).refused("step_unfinished");
}

#[test]
fn a_task_outside_the_plan_does_not_start() {
    let mut document = ready();
    document["run"]["entries"][2]["record"]["plan"]["files"] = json!(["src/other.rs"]);
    let refused = start("loop-files", &document, Vec::new()).refused("task_outside_loop");
    let problem = "the task may change src/lib.rs, which is not in the plan";
    assert_eq!(refused["problems"], json!([problem]));
}

#[test]
fn a_test_that_changed_after_it_was_locked_does_not_start() {
    let mut document = ready();
    document["run"]["entries"][3]["record"]["items"][0]["test"]["sha256"] = json!("a".repeat(64));
    let refused = start("loop-lock", &document, Vec::new()).refused("task_outside_loop");
    let problem = "tests/arith.rs is not the test that the inventory locked for mcp-start";
    assert_eq!(refused["problems"], json!([problem]));
}

#[test]
fn a_file_that_is_no_loop_document_stops_the_run() {
    let started = start("loop-bad", &json!({"runs": []}), Vec::new());
    assert_eq!(started.code, 1, "{}", started.printed);
    assert_eq!(started.model.hits() + started.model.warmups(), 0);
    let _ = std::fs::remove_dir_all(&started.run.root);
}
