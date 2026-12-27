//! Offline golden fixture integration tests for `molly-core swarf-handoff` (MME-5114 / MME-10105 / MME-10107).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_molly-core")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/swarf")
        .join(name)
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "molly-swarf-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn build_eff_workspace(root: &Path) {
    let sources = fixture("sources");
    let map = [
        ("create.blade.php", "resources/views/notes/create.blade.php"),
        (
            "note-form.blade.php",
            "resources/views/components/eff/note-form.blade.php",
        ),
        ("NotePolicy.php", "app/Policies/NotePolicy.php"),
    ];
    for (src, dst) in map {
        let target = root.join(dst);
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        fs::copy(sources.join(src), target).expect("copy fixture source");
    }
}

fn run_cli(args: &[&str]) -> (i32, Value) {
    let out = Command::new(bin())
        .args(args)
        .output()
        .expect("run molly-core");
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let json: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("non-json stdout ({e}): stdout={stdout} stderr={stderr}"));
    (code, json)
}

#[test]
fn eff_new_note_spacing_intake_verify_and_neutral_outbox() {
    let tmp = temp_dir("eff-spacing");
    let ws = tmp.join("ws");
    let state = tmp.join("state");
    let outbox = tmp.join("outbox");
    build_eff_workspace(&ws);

    let handoff = fixture("eff_new_note_spacing_handoff.json");
    let (code, intake_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "--outbox",
        outbox.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{intake_json}");
    assert_eq!(intake_json["contract"], "sifrious.swarf-execution-return");
    assert_eq!(intake_json["status"], "not_run");
    assert_eq!(intake_json["correlation_id"], "corr-eff-spacing-001");
    assert_eq!(intake_json["origin_pins"][0]["pin_id"], "pin-eff-spacing-1");
    assert_eq!(intake_json["cost"]["paid_compute"], false);

    // Duplicate intake returns exact same canonical record (no duplicate run).
    let (dup_code, dup_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(dup_code, 0);
    assert_eq!(dup_json["run_id"], intake_json["run_id"]);

    // Submit bounded source patch with independent criterion evidence -> VERIFIED + neutral outbox.
    let patch_path = tmp.join("patch.json");
    let patch_doc = json!({
        "diff_text": "--- a/resources/views/notes/create.blade.php\n+++ b/resources/views/notes/create.blade.php\n-    <div class=\"eff-note-create space-y-6\">\n+    <div class=\"eff-note-create space-y-3\">\n",
        "touched_files": ["resources/views/notes/create.blade.php"],
        "criteria_results": [
            {"id": "crit-spacing", "status": "PASS", "evidence_digest": "a".repeat(64)},
            {"id": "crit-auth", "status": "PASS", "evidence_digest": "b".repeat(64)}
        ],
        "before_capture_digest": intake_json["verifier_receipt"]["before_capture_digest"],
        "after_capture_digest": "c".repeat(64),
        "repo_clean": true,
        "red_materialized": true,
        "latency_ms": 42
    });
    fs::write(&patch_path, patch_doc.to_string()).expect("write patch");

    let (v_code, v_json) = run_cli(&[
        "swarf-handoff",
        "verify-return",
        "--input",
        handoff.to_str().unwrap(),
        "--patch",
        patch_path.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "--outbox",
        outbox.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(v_code, 0, "{v_json}");
    assert_eq!(v_json["status"], "verified");
    assert_eq!(v_json["verifier_receipt"]["verdict"], "PASS");
    assert_eq!(v_json["loop_stages"]["green_verified"], true);
    assert_eq!(v_json["patch"]["within_allowed_scope"], true);
    assert_eq!(v_json["patch"]["protected_files_untouched"], true);
    assert_eq!(v_json["outbox_event"]["schema"], "molly.outbox_event.v1");

    let evt_file = outbox.join(format!(
        "{}.json",
        v_json["outbox_event"]["event_id"].as_str().unwrap()
    ));
    assert!(evt_file.is_file(), "neutral outbox event file should exist");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn refuses_unresolved_instance_vs_definition_scope_for_writes() {
    let tmp = temp_dir("ambig");
    let ws = tmp.join("ws");
    build_eff_workspace(&ws);

    let handoff = fixture("ambiguous_instance_vs_definition.json");
    let (code, json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 1, "{json}");
    assert_eq!(json["status"], "refused");
    assert_eq!(json["refusal_code"], "unresolved_write_scope");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn refuses_source_tampering_and_stale_revision_and_cross_project_and_paid_compute() {
    let tmp = temp_dir("negatives");
    let ws = tmp.join("ws");
    build_eff_workspace(&ws);

    // 1. Source tampering on disk -> source_digest_mismatch
    fs::write(
        ws.join("resources/views/notes/create.blade.php"),
        "tampered",
    )
    .expect("tamper");
    let handoff_path = fixture("eff_new_note_spacing_handoff.json");
    let (code, json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff_path.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 1);
    assert_eq!(json["refusal_code"], "source_digest_mismatch");

    // 2. Cross-project grant mismatch
    let base: Value = serde_json::from_str(&fs::read_to_string(&handoff_path).unwrap()).unwrap();
    let mut cross = base.clone();
    cross["grant"]["authorized_project_id"] = json!("proj-other");
    let cross_path = tmp.join("cross.json");
    fs::write(&cross_path, cross.to_string()).unwrap();
    let (c_code, c_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        cross_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(c_code, 1);
    assert_eq!(c_json["refusal_code"], "swarf_cross_project_grant");

    // 3. Paid compute forbidden
    let mut paid = base.clone();
    paid["grant"]["no_paid_compute"] = json!(false);
    let paid_path = tmp.join("paid.json");
    fs::write(&paid_path, paid.to_string()).unwrap();
    let (p_code, p_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        paid_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(p_code, 1);
    assert_eq!(p_json["refusal_code"], "swarf_paid_compute_forbidden");

    // 4. Explicit dispatch false -> attached_only, never executes
    let mut attach = base.clone();
    attach["explicit_dispatch"] = json!(false);
    let attach_path = tmp.join("attach.json");
    fs::write(&attach_path, attach.to_string()).unwrap();
    let (a_code, a_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        attach_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(a_code, 0);
    assert_eq!(a_json["status"], "attached_only");

    // 5. Unknown field fails closed
    let mut extra = base;
    extra["unknown_extra_key"] = json!(true);
    let extra_path = tmp.join("extra.json");
    fs::write(&extra_path, extra.to_string()).unwrap();
    let (e_code, e_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        extra_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(e_code, 1);
    assert_eq!(e_json["refusal_code"], "swarf_invalid_schema");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn protects_test_oracle_enforces_scope_and_marks_missing_evidence_not_run() {
    let tmp = temp_dir("oracle");
    let ws = tmp.join("ws");
    build_eff_workspace(&ws);
    let handoff = fixture("eff_new_note_spacing_handoff.json");

    // Protected file edit refused
    let protected_patch = tmp.join("protected.json");
    fs::write(
        &protected_patch,
        json!({
            "diff_text": "diff",
            "touched_files": ["app/Policies/NotePolicy.php"],
            "criteria_results": [
                {"id": "crit-spacing", "status": "PASS", "evidence_digest": "a".repeat(64)},
                {"id": "crit-auth", "status": "PASS", "evidence_digest": "b".repeat(64)}
            ],
            "before_capture_digest": "1".repeat(64),
            "after_capture_digest": null,
            "repo_clean": true,
            "red_materialized": true,
            "latency_ms": 10
        })
        .to_string(),
    )
    .unwrap();
    let (code, json) = run_cli(&[
        "swarf-handoff",
        "verify-return",
        "--input",
        handoff.to_str().unwrap(),
        "--patch",
        protected_patch.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 1);
    assert_eq!(json["refusal_code"], "protected_file_edit");
    assert_eq!(json["loop_stages"]["oracle_protected"], false);

    // Missing criterion evidence -> NOT_RUN (execution completion is not acceptance)
    let missing_ev = tmp.join("missing_ev.json");
    fs::write(
        &missing_ev,
        json!({
            "diff_text": "diff",
            "touched_files": ["resources/views/notes/create.blade.php"],
            "criteria_results": [
                {"id": "crit-spacing", "status": "PASS", "evidence_digest": "a".repeat(64)}
            ],
            "before_capture_digest": "1".repeat(64),
            "after_capture_digest": null,
            "repo_clean": true,
            "red_materialized": true,
            "latency_ms": 10
        })
        .to_string(),
    )
    .unwrap();
    let (m_code, m_json) = run_cli(&[
        "swarf-handoff",
        "verify-return",
        "--input",
        handoff.to_str().unwrap(),
        "--patch",
        missing_ev.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(m_code, 1);
    assert_eq!(m_json["status"], "not_run");
    assert_eq!(m_json["verifier_receipt"]["verdict"], "NOT_RUN");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn lifecycle_interrupt_resume_retry_budget_and_cancel() {
    let tmp = temp_dir("lifecycle");
    let ws = tmp.join("ws");
    let state = tmp.join("state");
    build_eff_workspace(&ws);
    let handoff = fixture("eff_new_note_spacing_handoff.json");

    let (code, init) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0);
    let run_id = init["run_id"].as_str().unwrap().to_owned();

    // Interrupt & resume keep exact same run_id & correlation_id
    let (ic, ij) = run_cli(&[
        "swarf-handoff",
        "interrupt",
        "--state",
        state.to_str().unwrap(),
        "--key",
        "idem-eff-spacing-001",
        "--json",
    ]);
    assert_eq!(ic, 0);
    assert_eq!(ij["status"], "interrupted");

    let (rc, rj) = run_cli(&[
        "swarf-handoff",
        "resume",
        "--state",
        state.to_str().unwrap(),
        "--key",
        "idem-eff-spacing-001",
        "--json",
    ]);
    assert_eq!(rc, 0);
    assert_eq!(rj["run_id"], run_id);
    assert_eq!(rj["status"], "not_run");

    // Retry within max_repairs=2 succeeds twice (attempts 2, 3), then refuses budget_exhausted
    let (t1, j1) = run_cli(&[
        "swarf-handoff",
        "retry",
        "--state",
        state.to_str().unwrap(),
        "--key",
        "idem-eff-spacing-001",
        "--json",
    ]);
    assert_eq!(t1, 0);
    assert_eq!(j1["attempt"], 2);
    let (t2, j2) = run_cli(&[
        "swarf-handoff",
        "retry",
        "--state",
        state.to_str().unwrap(),
        "--key",
        "idem-eff-spacing-001",
        "--json",
    ]);
    assert_eq!(t2, 0);
    assert_eq!(j2["attempt"], 3);
    let (t3, j3) = run_cli(&[
        "swarf-handoff",
        "retry",
        "--state",
        state.to_str().unwrap(),
        "--key",
        "idem-eff-spacing-001",
        "--json",
    ]);
    assert_eq!(t3, 1);
    assert_eq!(j3["refusal_code"], "budget_exhausted");

    // Cancel preserves origin_pins
    let (cc, cj) = run_cli(&[
        "swarf-handoff",
        "cancel",
        "--state",
        state.to_str().unwrap(),
        "--key",
        "idem-eff-spacing-001",
        "--json",
    ]);
    assert_eq!(cc, 0);
    assert_eq!(cj["status"], "cancelled");
    assert_eq!(cj["origin_pins"][0]["pin_id"], "pin-eff-spacing-1");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn emits_full_run_transcript_and_verifies_real_before_after_png_bundle() {
    let tmp = temp_dir("bundle-png");
    let ws = tmp.join("ws");
    let state = tmp.join("state");
    let outbox = tmp.join("outbox");
    let bundle = tmp.join("bundle");
    build_eff_workspace(&ws);

    let handoff = fixture("eff_new_note_spacing_handoff.json");
    let before_png = fixture("captures/eff-new-note-390-before.png");
    let after_png = fixture("captures/eff-new-note-390-after.png");

    let (code, intake_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--before-screenshot",
        before_png.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "--outbox",
        outbox.to_str().unwrap(),
        "--bundle",
        bundle.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{intake_json}");
    assert_eq!(
        intake_json["screenshot_artifacts"]["before"]["verified"],
        true
    );
    assert_eq!(
        intake_json["screenshot_artifacts"]["before"]["mime_type"],
        "image/png"
    );
    assert!(intake_json["run_transcript"].as_array().unwrap().len() >= 3);

    let after_sha = "bd1d84b95ba6a101460932228327d386006f249df3df48d8c99e6fe9f08b7a80";
    let patch_path = tmp.join("patch.json");
    fs::write(
        &patch_path,
        json!({
            "diff_text": "--- a/resources/views/notes/create.blade.php\n+++ b/resources/views/notes/create.blade.php\n-    <div class=\"eff-note-create space-y-6\">\n+    <div class=\"eff-note-create space-y-3\">\n",
            "touched_files": ["resources/views/notes/create.blade.php"],
            "criteria_results": [
                {"id": "crit-spacing", "status": "PASS", "evidence_digest": "a".repeat(64)},
                {"id": "crit-auth", "status": "PASS", "evidence_digest": "b".repeat(64)}
            ],
            "before_capture_digest": intake_json["verifier_receipt"]["before_capture_digest"],
            "after_capture_digest": after_sha,
            "repo_clean": true,
            "red_materialized": true,
            "latency_ms": 55
        })
        .to_string(),
    )
    .unwrap();

    let (v_code, v_json) = run_cli(&[
        "swarf-handoff",
        "verify-return",
        "--input",
        handoff.to_str().unwrap(),
        "--patch",
        patch_path.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--before-screenshot",
        before_png.to_str().unwrap(),
        "--after-screenshot",
        after_png.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "--outbox",
        outbox.to_str().unwrap(),
        "--bundle",
        bundle.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(v_code, 0, "{v_json}");
    assert_eq!(v_json["status"], "verified");
    assert_eq!(v_json["screenshot_artifacts"]["before"]["verified"], true);
    assert_eq!(v_json["screenshot_artifacts"]["after"]["verified"], true);
    assert_eq!(v_json["screenshot_artifacts"]["after"]["sha256"], after_sha);

    // Verify full bundle files on disk: result.json, transcript.jsonl, outbox-event.json, screenshots/before.png, screenshots/after.png
    assert!(bundle.join("result.json").is_file());
    assert!(bundle.join("transcript.jsonl").is_file());
    assert!(bundle.join("outbox-event.json").is_file());
    assert!(bundle.join("screenshots/before.png").is_file());
    assert!(bundle.join("screenshots/after.png").is_file());

    let transcript_count = fs::read_to_string(bundle.join("transcript.jsonl"))
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    assert!(transcript_count >= 6);

    // Tampered/non-PNG screenshot refused fail-closed
    let bad_png = tmp.join("bad.png");
    fs::write(&bad_png, b"not-a-png").unwrap();
    let (bad_code, bad_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        ws.to_str().unwrap(),
        "--before-screenshot",
        bad_png.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(bad_code, 1);
    assert_eq!(bad_json["refusal_code"], "invalid_screenshot_artifact");

    let _ = fs::remove_dir_all(&tmp);
}
