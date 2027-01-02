//! `molly-core run --loop`: the loop's records decide whether a run starts, and a finished run
//! leaves the entry that the loop needs next. The model is a fake on a loopback address.

mod support;

use std::path::{Path, PathBuf};

use molly_verify::sha256_hex;
use serde_json::{Value, json};
use support::{FIXED, FakeOllama, Reply, Run, WRONG, fake_ollama, kill_9, wait_until};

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

/// The task of `fixtures/m1` in a folder of its own, with its test named in `required_tests`.
fn copy_task(root: &Path) -> PathBuf {
    let m1 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1");
    for folder in ["src", "tests"] {
        std::fs::create_dir_all(root.join("calc").join(folder)).expect("folder");
    }
    for file in ["Cargo.toml", "src/lib.rs", "tests/arith.rs"] {
        let to = root.join("calc").join(file);
        std::fs::copy(m1.join("calc").join(file), to).expect("copy");
    }
    let task = std::fs::read(m1.join("task.json")).expect("task");
    let mut task: Value = serde_json::from_slice(&task).expect("JSON");
    task["required_tests"] = json!(["tests/arith.rs"]);
    let file = root.join("task.json");
    std::fs::write(&file, task.to_string()).expect("task");
    file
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
    run.task = copy_task(&run.root);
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

    /// Runs the same id again, with another loop document when one is given.
    fn again(&mut self, document: Option<&Value>) {
        if let Some(document) = document {
            let file = self.run.root.join("loop.json");
            std::fs::write(file, document.to_string()).expect("loop file");
        }
        (self.code, self.printed) = self.run.once();
    }

    fn result(&self) -> Value {
        let evidence = self.run.root.join("evidence").join(self.run.run_id);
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

/// Gives the story that already works a test file of its own, which the task does not require.
fn with_a_working_test(document: &mut Value) -> &'static str {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1/calc");
    let sha256 = sha256_hex(&std::fs::read(manifest.join("Cargo.toml")).expect("manifest"));
    let test = &mut document["run"]["entries"][3]["record"]["items"][1]["test"];
    test["path"] = json!("Cargo.toml");
    test["sha256"] = json!(sha256);
    "terminal-queue"
}

#[test]
fn a_test_that_already_passes_is_protected_and_not_required() {
    let mut document = ready();
    let story = with_a_working_test(&mut document);
    let started = start("loop-working", &document, vec![Reply::Answer(FIXED)]);
    assert_eq!(started.code, 0, "{}", started.printed);
    let result = started.result();
    let items = &result["entry"]["record"]["items"];
    assert_eq!(items[0]["runs"]["passed"], 1);
    assert_eq!(items[1]["story"], story);
    assert_eq!(items[1]["runs"]["passed"], 0);
    let missing = result["missing"].to_string();
    assert!(missing.contains("items[terminal-queue].runs"), "{missing}");
    let _ = std::fs::remove_dir_all(&started.run.root);
}

#[test]
fn a_test_that_already_passes_has_to_be_protected() {
    let mut document = ready();
    let test = &mut document["run"]["entries"][3]["record"]["items"][1]["test"];
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1/calc/src/lib.rs");
    test["path"] = json!("src/lib.rs");
    test["sha256"] = json!(sha256_hex(&std::fs::read(source).expect("source")));
    let refused = start("loop-open", &document, Vec::new()).refused("task_outside_loop");
    let problem = "protected of the task does not name src/lib.rs";
    assert_eq!(refused["problems"], json!([problem]));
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

/// Changes the test in the task's repository, and locks the new one in the loop.
fn relock(started: &Started, document: &mut Value) {
    let test = started.run.root.join("calc/tests/arith.rs");
    let mut text = std::fs::read_to_string(&test).expect("test");
    text.push_str("\n#[test]\nfn impossible() {\n    assert_eq!(calc::sub(1, 1), 99);\n}\n");
    std::fs::write(&test, &text).expect("test");
    let items = &mut document["run"]["entries"][3]["record"]["items"];
    for item in items.as_array_mut().expect("items") {
        item["test"]["sha256"] = json!(sha256_hex(text.as_bytes()));
    }
}

#[test]
fn a_finished_run_repeats_its_answer_for_the_same_records_only() {
    let mut document = ready();
    let mut started = start("loop-replay", &document, vec![Reply::Answer(FIXED)]);
    let first = started.result();
    started.again(None);
    assert_eq!(started.code, 0, "{}", started.printed);
    assert_eq!(started.printed["replayed"], true);
    assert_eq!(started.result(), first);

    relock(&started, &mut document);
    started.again(Some(&document));
    assert_eq!(started.code, 7, "{}", started.printed);
    assert_eq!(started.printed["code"], "other_run");
    assert_valid("run-refusal.schema.json", &started.printed);
    assert_eq!(started.result(), first);
    assert_eq!(started.model.hits(), 1);
    let _ = std::fs::remove_dir_all(&started.run.root);
}

#[test]
fn a_run_that_was_killed_does_not_go_on_with_another_test() {
    let mut document = ready();
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(FIXED)]);
    let mut run = Run::new("loop-resume", &model.url);
    run.task = copy_task(&run.root);
    // Only the run that is killed has a shorter lease, and the test waits it out. With less
    // than this a loaded machine makes a live run lose its lease.
    let normal = std::mem::replace(&mut run.lease_ttl_ms, 10_000);
    let file = run.root.join("loop.json");
    std::fs::write(&file, document.to_string()).expect("loop file");
    run.extra = vec!["--loop".to_owned(), file.display().to_string()];
    let mut child = run.spawn();
    wait_until("the model request", || model.hits() > 0);
    kill_9(&mut child);
    run.wait_for_lease_expiry();
    run.lease_ttl_ms = normal;
    let printed = Value::Null;
    let mut started = Started {
        run,
        model,
        code: 0,
        printed,
    };
    let locked = document.clone();
    relock(&started, &mut document);
    started.again(Some(&document));
    assert_eq!(started.code, 7, "{}", started.printed);
    assert_eq!(started.printed["code"], "other_run");
    assert_eq!(started.model.hits(), 1);

    let test =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/fixtures/m1/calc/tests/arith.rs");
    let to = started.run.root.join("calc/tests/arith.rs");
    std::fs::copy(test, to).expect("copy");
    started.again(Some(&locked));
    assert_eq!(started.code, 0, "{}", started.printed);
    assert_eq!(started.result()["entry"]["entry"], "handoff");
    let _ = std::fs::remove_dir_all(&started.run.root);
}

#[test]
fn a_verdict_stands_when_the_evidence_is_gone() {
    let mut started = start("loop-moved", &ready(), vec![Reply::Answer(FIXED)]);
    let evidence = started.run.root.join("evidence");
    std::fs::rename(&evidence, started.run.root.join("moved")).expect("move");
    started.again(None);
    assert_eq!(started.code, 0, "{}", started.printed);
    assert_eq!(started.printed["verdict"], "PASS");
    assert!(!Path::new("loop-result.json").exists());
    let _ = std::fs::remove_dir_all(&started.run.root);
}

#[test]
fn a_masked_patch_is_not_handed_over() {
    let mut started = start("loop-masked", &ready(), vec![Reply::Answer(FIXED)]);
    let evidence = PathBuf::from(started.printed["evidence"].as_str().expect("evidence"));
    let diff = evidence.join("candidate.diff");
    let text = std::fs::read_to_string(&diff).expect("diff");
    std::fs::write(&diff, text.replace("a + b", "[redacted:token]")).expect("diff");
    started.again(None);
    let entry = &started.result()["entry"];
    assert_eq!(entry["entry"], "stopped");
    let known = entry["known"].as_str().expect("known");
    assert!(known.contains("Do not apply it"), "{known}");
    let _ = std::fs::remove_dir_all(&started.run.root);
}

/// After a PASS, only the caller can add what is missing. A second run would repeat the first.
#[test]
fn a_change_that_only_lacks_evidence_is_not_made_twice() {
    let mut document = ready();
    let started = start("loop-twice", &document, vec![Reply::Answer(FIXED)]);
    let mut entry = started.result()["entry"].take();
    let _ = std::fs::remove_dir_all(&started.run.root);
    let entries = &mut document["run"]["entries"];
    entries.as_array_mut().expect("entries").push(entry.clone());
    let refused = start("loop-twice", &document, Vec::new()).refused("fix_needs_evidence");
    assert_eq!(refused["needs_person"], false);

    // A case that worked before and fails now is a wrong change, so Molly may try again.
    entry["record"]["control"] = json!({"passed": 0, "failed": 1});
    document["run"]["entries"][4] = entry;
    let started = start("loop-wrong", &document, vec![Reply::Answer(FIXED)]);
    assert_eq!(started.code, 0, "{}", started.printed);
    let _ = std::fs::remove_dir_all(&started.run.root);
}

#[test]
fn a_finished_fix_and_a_closed_loop_say_so() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sample = root.join("../molly-loop/tests/fixtures/queue-reply.json");
    let mut done: Value =
        serde_json::from_slice(&std::fs::read(sample).expect("sample")).expect("JSON");
    let entries = done["run"]["entries"].as_array_mut().expect("entries");
    entries.truncate(5);
    let refused = start("loop-done", &done, Vec::new()).refused("fix_done");
    assert_eq!(
        refused["problems"],
        json!(["the fix is done. system_check comes next"])
    );

    let mut closed = ready();
    let entries = closed["run"]["entries"].as_array_mut().expect("entries");
    entries.push(json!({"entry": "close", "reason": "Not worth it",
        "by": {"kind": "person", "name": "Ada"}}));
    start("loop-closed", &closed, Vec::new()).refused("loop_finished");
}

#[test]
fn a_locked_test_that_the_task_does_not_name_does_not_start() {
    let model = fake_ollama(Vec::new());
    let mut run = Run::new("loop-unnamed", &model.url);
    std::fs::create_dir_all(&run.root).expect("folder");
    let file = run.root.join("loop.json");
    std::fs::write(&file, ready().to_string()).expect("loop file");
    run.extra = vec!["--loop".to_owned(), file.display().to_string()];
    let (code, printed) = run.once();
    let started = Started {
        run,
        model,
        code,
        printed,
    };
    let refused = started.refused("task_outside_loop");
    let problem = "required_tests of the task does not name tests/arith.rs";
    assert_eq!(refused["problems"][0], problem);
}

#[test]
fn private_checkpoint_refuses_skipped_stages_before_model_or_workspace() {
    let mut run = Run::new("private-skip", "http://127.0.0.1:1");
    run.task = copy_task(&run.root);
    let bytes = std::fs::read(&run.task).unwrap();
    let mut task = serde_json::from_slice::<Value>(&bytes).unwrap();
    let base = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    task["revision"] = json!(base);
    let task = serde_json::to_vec(&task).unwrap();
    std::fs::write(&run.task, &task).unwrap();
    let mut document = ready();
    document["private_protocol"] = json!({
        "run_stage": 4,
        "checkpoint": {
            "schema": "molly.private-protocol/1",
            "profile": {
                "id": "generic-probe",
                "revision": "1",
                "stages": (1..=4).map(|i| json!({"id": i.to_string(), "required_outputs": ["receipt"]})).collect::<Vec<_>>()
            },
            "task_sha256": sha256_hex(&task),
            "base_revision": base,
            "receipts": []
        }
    });
    let file = run.root.join("loop.json");
    std::fs::write(&file, document.to_string()).unwrap();
    run.extra = vec!["--loop".into(), file.display().to_string()];
    let (exit, response) = run.once();
    assert_eq!(exit, 7, "{response}");
    assert_eq!(response["error"], "private_protocol_not_ready");
    assert_eq!(response["code"], "private_protocol_stage_not_next");
    assert!(!run.root.join("state").exists());
    assert!(!run.root.join("evidence").exists());
}

#[test]
fn private_writer_refuses_a_sealed_but_invalid_stage_three_output() {
    let mut run = Run::new("private-malformed-context", "http://127.0.0.1:1");
    run.task = copy_task(&run.root);
    let base = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let mut task: Value = serde_json::from_slice(&std::fs::read(&run.task).unwrap()).unwrap();
    task["revision"] = json!(base);
    let task = serde_json::to_vec(&task).unwrap();
    std::fs::write(&run.task, &task).unwrap();

    let mut checkpoint: molly_run::loop_gate::PrivateProtocol = serde_json::from_value(json!({
        "schema": "molly.private-protocol/1",
        "profile": {"id": "generic-probe", "revision": "1", "stages": [
            {"id": "a", "required_outputs": ["proof"]},
            {"id": "b", "required_outputs": ["proof"]},
            {"id": "c", "required_outputs": ["grounded_context"]},
            {"id": "writer", "required_outputs": ["patch"]},
        ]},
        "task_sha256": sha256_hex(&task), "base_revision": base, "receipts": []
    }))
    .unwrap();
    for (stage, name) in [(1, "proof"), (2, "proof"), (3, "grounded_context")] {
        checkpoint
            .record_next(
                stage,
                &task,
                base,
                [(name.to_owned(), json!({"not_a_pack": true}))].into(),
            )
            .unwrap();
    }

    let mut document = ready();
    document["private_protocol"] = json!({"run_stage": 4, "checkpoint": checkpoint});
    let file = run.root.join("loop.json");
    std::fs::write(&file, document.to_string()).unwrap();
    run.extra = vec!["--loop".into(), file.display().to_string()];
    let (exit, response) = run.once();
    assert_eq!(exit, 7, "{response}");
    assert_eq!(response["error"], "private_protocol_not_ready");
    assert_eq!(response["code"], "private_step3_malformed_output");
    assert!(!run.root.join("state").exists());
    assert!(!run.root.join("evidence").exists());
}

#[test]
fn a_misspelled_field_in_the_loop_file_stops_the_run_and_names_the_field() {
    let mut run = Run::new("loop-misspelled", "http://127.0.0.1:1");
    run.task = copy_task(&run.root);
    let mut document = ready();
    let plan = document["run"]["entries"][2]["record"]["plan"].as_object_mut();
    let plan = plan.expect("plan");
    let files = plan.remove("files").expect("files");
    plan.insert("fils".to_owned(), files);
    let file = run.root.join("loop.json");
    std::fs::write(&file, document.to_string()).expect("loop file");
    run.extra = vec!["--loop".to_owned(), file.display().to_string()];
    let (exit, response) = run.once();
    assert_ne!(exit, 0, "{response}");
    let line = "run.entries[2].record.plan.fils: unknown field `fils`, did you mean `files`?";
    assert!(response.to_string().contains(line), "{response}");
    assert!(!run.root.join("state").exists());
    assert!(!run.root.join("evidence").exists());
}
