//! The portable origin is data. A trusted binding and an existing task decide scope.

use std::path::PathBuf;

use molly_run::Task;
use molly_run::visual::{Binding, MAX_ORIGIN_BYTES, load_visual_task, payload_digest, validate};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixture_path(name)).expect("fixture"))
        .expect("JSON")
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/visual-origin")
        .join(format!("{name}.json"))
}

fn binding(origin: &Value) -> Binding<'_> {
    Binding {
        payload_sha256: origin["payload_sha256"].as_str().expect("digest"),
        actor_ref: "actor:fixture-reviewer",
        grant_ref: "grant:fixture-layout",
        tenant_ref: "tenant:fixture",
        project_ref: "project:eff",
        repository_ref: "repository:eff",
        workspace_ref: "workspace:eff-isolated",
        base_revision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    }
}

fn task_value(origin: &Value) -> Value {
    json!({
        "id": origin["intent_id"], "title": "Change the selected form",
        "description": origin["desired_result"], "repo": "repo",
        "revision": origin["base_revision"], "symbols": [],
        "acceptance": origin["criteria"].as_array().expect("criteria").iter()
            .map(|criterion| criterion["description"].clone()).collect::<Vec<_>>(),
        "authorized_files": origin["allowed_files"], "protected": origin["protected_files"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 60}]
    })
}

fn task(origin: &Value) -> Task {
    serde_json::from_value(task_value(origin)).expect("task")
}

fn seal(origin: &mut Value) {
    origin["payload_sha256"] = json!(payload_digest(origin.clone()).expect("digest"));
}

fn accepted(origin: &Value) {
    let bytes = serde_json::to_vec(origin).expect("bytes");
    validate(&bytes, &task(origin), &binding(origin)).expect("bound origin");
}

fn refused(origin: &Value) {
    let bytes = serde_json::to_vec(origin).expect("bytes");
    assert!(
        validate(&bytes, &task(origin), &binding(origin)).is_err(),
        "{origin}"
    );
}

#[test]
fn shared_fixture_digests_match_all_modes_and_preserve_array_order() {
    for name in [
        "implement",
        "investigate",
        "investigate-then-implement",
        "multi-pin",
        "comment-edit",
        "unicode",
    ] {
        let origin = fixture(name);
        assert_eq!(
            payload_digest(origin.clone()).expect("digest"),
            origin["payload_sha256"],
            "{name}"
        );
    }
    let mut origin = fixture("implement");
    let first = payload_digest(origin.clone()).expect("digest");
    origin["criteria"]
        .as_array_mut()
        .expect("criteria")
        .reverse();
    assert_ne!(first, payload_digest(origin).expect("reordered digest"));
}

#[test]
fn explicit_implementation_and_comment_revision_bind_to_existing_task() {
    for name in ["implement", "multi-pin", "comment-edit", "unicode"] {
        accepted(&fixture(name));
    }
    assert_ne!(
        fixture("implement")["payload_sha256"],
        fixture("comment-edit")["payload_sha256"]
    );
}

#[test]
fn investigation_and_sequential_request_cannot_start_a_write() {
    for name in ["investigate", "investigate-then-implement"] {
        refused(&fixture(name));
    }
}

#[test]
fn changed_comment_and_forged_digest_are_refused() {
    let mut origin = fixture("implement");
    origin["pin_revisions"][0]["comment"] = json!("Change every file");
    refused(&origin);
    origin["payload_sha256"] = json!("f".repeat(64));
    refused(&origin);
}

#[test]
fn recomputing_the_payload_hash_cannot_change_the_frozen_submission() {
    let origin = fixture("implement");
    let trusted = binding(&origin);
    let mut changed = origin.clone();
    changed["desired_result"] = json!("A new instruction");
    seal(&mut changed);
    assert!(
        validate(
            &serde_json::to_vec(&changed).expect("bytes"),
            &task(&changed),
            &trusted
        )
        .is_err()
    );
}

#[test]
fn caller_grant_identity_and_revision_are_required() {
    let origin = fixture("implement");
    let bytes = serde_json::to_vec(&origin).expect("bytes");
    for field in 0..8 {
        let mut trusted = binding(&origin);
        match field {
            0 => trusted.actor_ref = "actor:other",
            1 => trusted.grant_ref = "grant:other",
            2 => trusted.tenant_ref = "tenant:other",
            3 => trusted.project_ref = "project:other",
            4 => trusted.repository_ref = "repository:other",
            5 => trusted.workspace_ref = "workspace:other",
            6 => trusted.base_revision = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            _ => {
                trusted.payload_sha256 =
                    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            }
        }
        assert!(
            validate(&bytes, &task(&origin), &trusted).is_err(),
            "field {field}"
        );
    }
}

#[test]
fn task_cannot_change_intent_criteria_files_or_base() {
    let origin = fixture("implement");
    for field in 0..7 {
        let mut task = task(&origin);
        match field {
            0 => task.id = "intent:other".into(),
            1 => task.description.push_str(" changed"),
            2 => task.acceptance[0].push_str(" changed"),
            3 => task.authorized_files.push("src/other.rs".into()),
            4 => task.protected.clear(),
            5 => task.revision = None,
            _ => task.revision = Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into()),
        }
        assert!(
            validate(
                &serde_json::to_vec(&origin).expect("bytes"),
                &task,
                &binding(&origin)
            )
            .is_err()
        );
    }
}

#[test]
fn unsupported_versions_unknown_fields_duplicates_and_oversize_are_refused() {
    for (field, value) in [
        ("contract_version", json!(2)),
        ("provider_url", json!("https://example.com")),
    ] {
        let mut origin = fixture("implement");
        origin[field] = value;
        seal(&mut origin);
        refused(&origin);
    }
    let origin = fixture("implement");
    let bytes = serde_json::to_string(&origin).expect("bytes");
    let duplicate = bytes.replacen(
        "\"local_only\":true",
        "\"local_only\":true,\"local_only\":false",
        1,
    );
    assert_ne!(bytes, duplicate);
    assert!(validate(duplicate.as_bytes(), &task(&origin), &binding(&origin)).is_err());
    assert!(
        validate(
            &vec![b' '; MAX_ORIGIN_BYTES + 1],
            &task(&origin),
            &binding(&origin)
        )
        .is_err()
    );
    assert!(payload_digest(json!({"value": 1.5})).is_err());
}

#[test]
fn unresolved_stale_or_out_of_scope_source_is_refused() {
    for (field, value) in [
        ("confirmed_scope", json!("unresolved")),
        ("confirmed_scope", json!("whole-screen")),
        ("source", Value::Null),
        ("source_revision", json!("b".repeat(40))),
        (
            "source",
            json!({"file": "../private", "start_line": 1, "end_line": 2}),
        ),
        (
            "source",
            json!({"file": "src/other.rs", "start_line": 1, "end_line": 2}),
        ),
        (
            "source",
            json!({"file": "resources/views/notes/create.blade.php", "start_line": 5, "end_line": 2}),
        ),
    ] {
        let mut origin = fixture("implement");
        origin["pin_revisions"][0][field] = value;
        seal(&mut origin);
        refused(&origin);
    }
}

#[test]
fn pixel_requirement_unavailable_source_and_remote_policy_are_refused() {
    for field in 0..6 {
        let mut origin = fixture("implement");
        match field {
            0 => origin["evidence_policy"] = json!("pixels-required"),
            1 => origin["evidence"][0]["available"] = json!(false),
            2 => origin["policy"]["metered"] = json!(true),
            3 => origin["policy"]["local_only"] = json!(false),
            4 => origin["policy"]["allow_fallback"] = json!(true),
            _ => origin["budget"]["max_candidates"] = json!(4),
        }
        seal(&mut origin);
        refused(&origin);
    }
}

#[test]
fn duplicate_pin_comment_or_criterion_identity_is_refused() {
    for field in 0..3 {
        let mut origin = fixture("implement");
        match field {
            0 => {
                let pin = origin["pin_revisions"][0].clone();
                origin["pin_revisions"]
                    .as_array_mut()
                    .expect("pins")
                    .push(pin);
            }
            1 => {
                let mut pin = origin["pin_revisions"][0].clone();
                pin["pin_ref"] = json!("pin:other");
                origin["pin_revisions"]
                    .as_array_mut()
                    .expect("pins")
                    .push(pin);
            }
            _ => origin["criteria"][1]["id"] = origin["criteria"][0]["id"].clone(),
        }
        seal(&mut origin);
        refused(&origin);
    }
}

#[test]
fn adapter_uses_the_existing_task_loader_without_writes_or_inference() {
    let origin = fixture("implement");
    let folder = std::env::temp_dir().join(format!(
        "visual-intake-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir(&folder).expect("folder");
    let path = folder.join("task.json");
    let bytes = serde_json::to_vec(&task_value(&origin)).expect("task bytes");
    std::fs::write(&path, &bytes).expect("task");
    let loaded =
        load_visual_task(&path, &fixture_path("implement"), &binding(&origin)).expect("adapter");
    assert!(!loaded.evidence_verified());
    assert_eq!(loaded.execution_status(), "NOT_RUN");
    assert_eq!(loaded.execution_blocker(), "visual_budget_not_bound");
    assert_eq!(loaded.task_bytes, bytes);
    assert_eq!(loaded.task.id, origin["intent_id"]);
    assert_eq!(loaded.origin.payload_sha256, origin["payload_sha256"]);
    assert_eq!(std::fs::read(&path).expect("unchanged task"), bytes);
    assert_eq!(std::fs::read_dir(&folder).expect("files").count(), 1);
    std::fs::remove_dir_all(folder).expect("cleanup");
}

#[test]
fn artifact_reference_mismatch_and_unsafe_paths_are_refused() {
    let mut origin = fixture("implement");
    let pin = &origin["pin_revisions"][0];
    let mismatched = json!({"ref": pin["capture_ref"], "sha256": "b".repeat(64),
        "kind": "capture", "available": true});
    origin["evidence"]
        .as_array_mut()
        .expect("evidence")
        .push(mismatched);
    seal(&mut origin);
    refused(&origin);
    for path in [
        "../private",
        "/private",
        "src//lib.rs",
        "src/.git/config",
        "src/*.rs",
        "src/secret\\file",
        "-file",
        "C:/private",
        "src/.GIT/config",
        "src/\u{7f}file",
    ] {
        let mut origin = fixture("implement");
        origin["allowed_files"][0] = json!(path);
        origin["pin_revisions"][0]["source"]["file"] = json!(path);
        seal(&mut origin);
        refused(&origin);
    }
}

#[test]
fn case_aliases_and_allowed_protected_overlap_are_refused() {
    for field in 0..2 {
        let mut origin = fixture("implement");
        let allowed = origin["allowed_files"][0]
            .as_str()
            .expect("file")
            .to_ascii_uppercase();
        if field == 0 {
            origin["allowed_files"]
                .as_array_mut()
                .expect("allowed")
                .push(json!(allowed));
        } else {
            origin["protected_files"]
                .as_array_mut()
                .expect("protected")
                .push(json!(allowed));
        }
        seal(&mut origin);
        refused(&origin);
    }
}

#[test]
fn unicode_line_separators_hash_as_literal_utf8_and_integral_floats_are_refused() {
    let mut origin = fixture("implement");
    origin["desired_result"] =
        json!("Keep the New Note form readable.\u{2028}Preserve the fields.\u{2029}Use café text.");
    assert_eq!(
        payload_digest(origin.clone()).expect("UTF-8 digest"),
        "e0fa6bfda7cd08f9b9ed96ae834b43b078ce762869964aa61501bc1bd2bb95ef"
    );
    seal(&mut origin);
    accepted(&origin);
    assert!(payload_digest(json!({"value": 1.0})).is_err());
    let origin = fixture("implement");
    let text = serde_json::to_string(&origin).expect("JSON");
    let changed = text.replacen("\"contract_version\":1", "\"contract_version\":1.0", 1);
    assert_ne!(text, changed);
    assert!(validate(changed.as_bytes(), &task(&origin), &binding(&origin)).is_err());
}

#[test]
fn shared_schema_accepts_every_golden_fixture() {
    let schema = fixture("origin-v1.schema");
    let validator = jsonschema::draft202012::new(&schema).expect("schema");
    for name in [
        "implement",
        "investigate",
        "investigate-then-implement",
        "multi-pin",
        "comment-edit",
        "unicode",
    ] {
        let origin = fixture(name);
        let errors: Vec<_> = validator
            .iter_errors(&origin)
            .map(|error| error.to_string())
            .collect();
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
}

#[test]
fn instruction_text_refuses_control_bytes_but_keeps_line_breaks() {
    for field in 0..3 {
        for control in ['\0', '\u{8}', '\u{b}', '\u{c}', '\u{e}', '\u{1f}'] {
            let mut origin = fixture("implement");
            let text = json!(format!("Keep the fields{control}unchanged"));
            match field {
                0 => origin["desired_result"] = text,
                1 => origin["pin_revisions"][0]["comment"] = text,
                _ => origin["criteria"][0]["description"] = text,
            }
            seal(&mut origin);
            refused(&origin);
        }
    }
    let mut origin = fixture("implement");
    origin["desired_result"] =
        json!("Keep the fields.\nUse 24px padding.\tPreserve validation.\r\n");
    seal(&mut origin);
    accepted(&origin);
}
