//! Offline golden fixture integration tests for `molly-core swarf-handoff` (MME-5114 / MME-10105 / MME-10107).
//!
//! Every test drives the built binary. The workspace is a real Git checkout made in a temporary
//! directory, and each handoff is the golden fixture with `base_revision` set to that checkout's
//! `HEAD`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const KEY: &str = "idem-eff-spacing-001";
const FIXTURE_REVISION: &str = "1111111111111111111111111111111111111111";
const BEFORE_SHA: &str = "41707e95a699ef2cfabe1145a29635161a51ad841f94681ad05ae5b0849fe76c";
const AFTER_SHA: &str = "bd1d84b95ba6a101460932228327d386006f249df3df48d8c99e6fe9f08b7a80";
const ALLOWED: &str = "resources/views/notes/create.blade.php";
const POLICY: &str = "app/Policies/NotePolicy.php";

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

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Git in `dir`, isolated from the developer's configuration.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Molly Tests",
            "-c",
            "user.email=molly@example.test",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn build_eff_workspace(root: &Path) {
    let sources = fixture("sources");
    let map = [
        ("create.blade.php", ALLOWED),
        (
            "note-form.blade.php",
            "resources/views/components/eff/note-form.blade.php",
        ),
        ("NotePolicy.php", POLICY),
    ];
    for (src, dst) in map {
        let target = root.join(dst);
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        fs::copy(sources.join(src), target).expect("copy fixture source");
    }
}

/// One test's directories: a committed checkout, and the state, outbox and bundle sinks.
struct Bench {
    tmp: PathBuf,
    ws: PathBuf,
    state: PathBuf,
    outbox: PathBuf,
    bundle: PathBuf,
    head: String,
}

impl Bench {
    fn new(label: &str) -> Self {
        let tmp = temp_dir(label);
        let ws = tmp.join("ws");
        build_eff_workspace(&ws);
        git(&ws, &["init", "-q"]);
        git(&ws, &["add", "-A"]);
        git(&ws, &["commit", "-q", "-m", "Base"]);
        let head = git(&ws, &["rev-parse", "HEAD"]);
        Self {
            state: tmp.join("state"),
            outbox: tmp.join("outbox"),
            bundle: tmp.join("bundle"),
            tmp,
            ws,
            head,
        }
    }

    /// The golden fixture `name` at this checkout's `HEAD`, after `change`, saved as `file`.
    fn handoff_from(&self, name: &str, file: &str, change: impl FnOnce(&mut Value)) -> PathBuf {
        let text = fs::read_to_string(fixture(name))
            .expect("read fixture")
            .replace(FIXTURE_REVISION, &self.head);
        let mut doc: Value = serde_json::from_str(&text).expect("fixture json");
        change(&mut doc);
        let path = self.tmp.join(file);
        fs::write(&path, doc.to_string()).expect("write handoff");
        path
    }

    /// The EFF spacing handoff at this checkout's `HEAD`, after `change`.
    fn handoff_with(&self, file: &str, change: impl FnOnce(&mut Value)) -> PathBuf {
        self.handoff_from("eff_new_note_spacing_handoff.json", file, change)
    }

    fn handoff(&self) -> PathBuf {
        self.handoff_with("handoff.json", |_| {})
    }

    /// A patch document that verifies, after `change`.
    fn patch_with(&self, file: &str, change: impl FnOnce(&mut Value)) -> PathBuf {
        let mut doc = json!({
            "diff_text": good_diff(),
            "touched_files": [ALLOWED],
            "criteria_results": [
                {"id": "crit-spacing", "status": "PASS", "evidence_digest": "a".repeat(64)},
                {"id": "crit-auth", "status": "PASS", "evidence_digest": "b".repeat(64)}
            ],
            "before_capture_digest": BEFORE_SHA,
            "after_capture_digest": AFTER_SHA,
            "repo_clean": true,
            "red_materialized": true,
            "latency_ms": 42
        });
        change(&mut doc);
        let path = self.tmp.join(file);
        fs::write(&path, doc.to_string()).expect("write patch");
        path
    }

    fn patch(&self) -> PathBuf {
        self.patch_with("patch.json", |_| {})
    }

    /// The options `flags` selects: `w` workspace, `s` state, `o` outbox, `b` bundle,
    /// `B` the before PNG, `A` the after PNG.
    fn options(&self, flags: &str) -> Vec<String> {
        let mut out = Vec::new();
        for flag in flags.chars() {
            let (name, value) = match flag {
                'w' => ("--workspace", self.ws.clone()),
                's' => ("--state", self.state.clone()),
                'o' => ("--outbox", self.outbox.clone()),
                'b' => ("--bundle", self.bundle.clone()),
                'B' => ("--before-screenshot", before_png()),
                'A' => ("--after-screenshot", after_png()),
                other => panic!("unknown flag {other}"),
            };
            out.push(name.to_owned());
            out.push(value.to_str().expect("utf-8 path").to_owned());
        }
        out
    }

    fn intake(&self, handoff: &Path, flags: &str) -> (i32, Value) {
        let mut args = vec![
            "swarf-handoff".to_owned(),
            "intake".to_owned(),
            "--input".to_owned(),
            handoff.to_str().unwrap().to_owned(),
            "--json".to_owned(),
        ];
        args.extend(self.options(flags));
        run_cli(&args)
    }

    fn verify(&self, handoff: &Path, patch: &Path, flags: &str) -> (i32, Value) {
        let mut args = vec![
            "swarf-handoff".to_owned(),
            "verify-return".to_owned(),
            "--input".to_owned(),
            handoff.to_str().unwrap().to_owned(),
            "--patch".to_owned(),
            patch.to_str().unwrap().to_owned(),
            "--json".to_owned(),
        ];
        args.extend(self.options(flags));
        run_cli(&args)
    }

    fn lifecycle(&self, action: &str, key: &str, flags: &str) -> (i32, Value) {
        let mut args = vec![
            "swarf-handoff".to_owned(),
            action.to_owned(),
            "--key".to_owned(),
            key.to_owned(),
            "--json".to_owned(),
        ];
        args.extend(self.options(flags));
        run_cli(&args)
    }

    fn verify_bundle(&self, flags: &str) -> (i32, Value) {
        let mut args = vec!["swarf-handoff".to_owned(), "verify-bundle".to_owned()];
        args.extend(self.options(flags));
        run_cli(&args)
    }

    fn state_file(&self, key: &str) -> PathBuf {
        self.state.join("swarf-handoff").join(format!("{key}.json"))
    }

    fn stored(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.state_file(KEY)).expect("state file"))
            .expect("state json")
    }

    /// Intake with the before PNG, then a verified return: a `verified` / `PASS` run.
    fn verified_run(&self, flags: &str) -> (PathBuf, Value) {
        let handoff = self.handoff();
        let (code, json) = self.intake(&handoff, &format!("wB{flags}"));
        assert_eq!(code, 0, "{json}");
        let (code, json) = self.verify(&handoff, &self.patch(), &format!("wBA{flags}"));
        assert_eq!(code, 0, "{json}");
        assert_eq!(json["status"], "verified");
        (handoff, json)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.tmp);
    }
}

fn before_png() -> PathBuf {
    fixture("captures/eff-new-note-390-before.png")
}

fn after_png() -> PathBuf {
    fixture("captures/eff-new-note-390-after.png")
}

fn file_diff(path: &str) -> String {
    format!(
        "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -2,1 +2,1 @@\n-    <div class=\"eff-note-create space-y-6\">\n+    <div class=\"eff-note-create space-y-3\">\n"
    )
}

fn good_diff() -> String {
    file_diff(ALLOWED)
}

fn run_cli<S: AsRef<str>>(args: &[S]) -> (i32, Value) {
    let out = Command::new(bin())
        .args(args.iter().map(AsRef::as_ref))
        .output()
        .expect("run molly-core");
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let json: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("non-json stdout ({e}): stdout={stdout} stderr={stderr}"));
    (code, json)
}

fn assert_refused(outcome: &(i32, Value), code: &str) {
    let (exit, json) = outcome;
    assert_eq!(*exit, 1, "{json}");
    assert_eq!(json["status"], "refused", "{json}");
    assert_eq!(json["refusal_code"], code, "{json}");
    assert_ne!(json["verifier_receipt"]["verdict"], "PASS", "{json}");
}

fn check<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} check in {report}"))
}

// ---------------------------------------------------------------------------------------------
// The golden path and the refusals the first review confirmed.
// ---------------------------------------------------------------------------------------------

#[test]
fn eff_new_note_spacing_intake_verify_and_neutral_outbox() {
    let bench = Bench::new("eff-spacing");
    let handoff = bench.handoff();

    let (code, intake_json) = bench.intake(&handoff, "wBso");
    assert_eq!(code, 0, "{intake_json}");
    assert_eq!(intake_json["contract"], "sifrious.swarf-execution-return");
    assert_eq!(intake_json["status"], "not_run");
    assert_eq!(intake_json["correlation_id"], "corr-eff-spacing-001");
    assert_eq!(intake_json["origin_pins"][0]["pin_id"], "pin-eff-spacing-1");
    assert_eq!(intake_json["cost"]["paid_compute"], false);

    // Duplicate intake returns exact same canonical record (no duplicate run).
    let (dup_code, dup_json) = bench.intake(&handoff, "wBs");
    assert_eq!(dup_code, 0);
    assert_eq!(dup_json["run_id"], intake_json["run_id"]);
    assert_eq!(dup_json, intake_json);

    // Submit bounded source patch with independent criterion evidence -> VERIFIED + neutral outbox.
    let (v_code, v_json) = bench.verify(&handoff, &bench.patch(), "wBAso");
    assert_eq!(v_code, 0, "{v_json}");
    assert_eq!(v_json["status"], "verified");
    assert_eq!(v_json["verifier_receipt"]["verdict"], "PASS");
    assert_eq!(v_json["loop_stages"]["green_verified"], true);
    assert_eq!(v_json["patch"]["within_allowed_scope"], true);
    assert_eq!(v_json["patch"]["protected_files_untouched"], true);
    assert_eq!(v_json["patch"]["touched_files"], json!([ALLOWED]));
    assert_eq!(v_json["outbox_event"]["schema"], "molly.outbox_event.v1");

    let evt_file = bench.outbox.join(format!(
        "{}.json",
        v_json["outbox_event"]["event_id"].as_str().unwrap()
    ));
    assert!(evt_file.is_file(), "neutral outbox event file should exist");
}

#[test]
fn refuses_unresolved_instance_vs_definition_scope_for_writes() {
    let bench = Bench::new("ambig");
    let handoff = bench.handoff_from(
        "ambiguous_instance_vs_definition.json",
        "ambiguous.json",
        |_| {},
    );
    let (code, json) = bench.intake(&handoff, "w");
    assert_eq!(code, 1, "{json}");
    assert_eq!(json["status"], "refused");
    assert_eq!(json["refusal_code"], "unresolved_write_scope");
}

#[test]
fn refuses_source_tampering_and_stale_revision_and_cross_project_and_paid_compute() {
    let bench = Bench::new("negatives");

    // 1. Source tampering on disk -> source_digest_mismatch
    fs::write(bench.ws.join(ALLOWED), "tampered").expect("tamper");
    let outcome = bench.intake(&bench.handoff(), "wB");
    assert_refused(&outcome, "source_digest_mismatch");

    // 2. Cross-project grant mismatch
    let cross = bench.handoff_with("cross.json", |doc| {
        doc["grant"]["authorized_project_id"] = json!("proj-other");
    });
    let (c_code, c_json) = bench.intake(&cross, "");
    assert_eq!(c_code, 1);
    assert_eq!(c_json["refusal_code"], "swarf_cross_project_grant");

    // 3. Paid compute forbidden
    let paid = bench.handoff_with("paid.json", |doc| {
        doc["grant"]["no_paid_compute"] = json!(false);
    });
    let (p_code, p_json) = bench.intake(&paid, "");
    assert_eq!(p_code, 1);
    assert_eq!(p_json["refusal_code"], "swarf_paid_compute_forbidden");

    // 4. Explicit dispatch false -> attached_only, never executes
    let attach = bench.handoff_with("attach.json", |doc| {
        doc["explicit_dispatch"] = json!(false);
    });
    let (a_code, a_json) = bench.intake(&attach, "");
    assert_eq!(a_code, 0);
    assert_eq!(a_json["status"], "attached_only");

    // 5. Unknown field fails closed
    let extra = bench.handoff_with("extra.json", |doc| {
        doc["unknown_extra_key"] = json!(true);
    });
    let (e_code, e_json) = bench.intake(&extra, "");
    assert_eq!(e_code, 1);
    assert_eq!(e_json["refusal_code"], "swarf_invalid_schema");

    // 6. Stale pin revision
    let stale = bench.handoff_with("stale.json", |doc| {
        doc["pins"][0]["source_revision"] = json!("2".repeat(40));
    });
    assert_refused(&bench.intake(&stale, "wB"), "stale_pin_revision");
}

#[test]
fn keeps_the_grant_and_screenshot_refusals_the_first_review_confirmed() {
    let bench = Bench::new("confirmed");

    // These hold with or without a workspace and a before PNG.
    let merry = bench.handoff_with("merry.json", |doc| {
        doc["grant"]["authorized_executor"] = json!("merry");
    });
    assert_refused(&bench.intake(&merry, ""), "executor_not_authorized");
    assert_refused(&bench.intake(&merry, "wB"), "executor_not_authorized");

    let read_only = bench.handoff_with("read-only.json", |doc| {
        doc["grant"]["write_authorized"] = json!(false);
    });
    assert_refused(&bench.intake(&read_only, ""), "write_not_authorized");
    assert_refused(&bench.intake(&read_only, "wB"), "write_not_authorized");

    // The after PNG does not have the first pin's capture digest.
    let handoff = bench.handoff();
    let wrong = after_png();
    let mut args = vec![
        "swarf-handoff".to_owned(),
        "intake".to_owned(),
        "--input".to_owned(),
        handoff.to_str().unwrap().to_owned(),
        "--before-screenshot".to_owned(),
        wrong.to_str().unwrap().to_owned(),
    ];
    assert_refused(&run_cli(&args), "screenshot_digest_mismatch");
    args.extend(bench.options("w"));
    assert_refused(&run_cli(&args), "screenshot_digest_mismatch");
}

#[test]
fn protects_test_oracle_enforces_scope_and_marks_missing_evidence_not_run() {
    let bench = Bench::new("oracle");
    let handoff = bench.handoff();

    // Protected file edit refused
    let protected_patch = bench.patch_with("protected.json", |doc| {
        doc["diff_text"] = json!("diff");
        doc["touched_files"] = json!([POLICY]);
        doc["before_capture_digest"] = json!("1".repeat(64));
        doc["after_capture_digest"] = Value::Null;
    });
    let (code, json) = bench.verify(&handoff, &protected_patch, "w");
    assert_eq!(code, 1);
    assert_eq!(json["refusal_code"], "protected_file_edit");
    assert_eq!(json["loop_stages"]["oracle_protected"], false);

    // Missing criterion evidence -> NOT_RUN (execution completion is not acceptance)
    let missing_ev = bench.patch_with("missing_ev.json", |doc| {
        doc["criteria_results"] = json!([
            {"id": "crit-spacing", "status": "PASS", "evidence_digest": "a".repeat(64)}
        ]);
    });
    let (m_code, m_json) = bench.verify(&handoff, &missing_ev, "wBA");
    assert_eq!(m_code, 1);
    assert_eq!(m_json["status"], "not_run");
    assert_eq!(m_json["verifier_receipt"]["verdict"], "NOT_RUN");
}

#[test]
fn lifecycle_interrupt_resume_retry_budget_and_cancel() {
    let bench = Bench::new("lifecycle");
    let (code, init) = bench.intake(&bench.handoff(), "wBs");
    assert_eq!(code, 0);
    let run_id = init["run_id"].as_str().unwrap().to_owned();

    // Interrupt & resume keep exact same run_id & correlation_id
    let (ic, ij) = bench.lifecycle("interrupt", KEY, "s");
    assert_eq!(ic, 0);
    assert_eq!(ij["status"], "interrupted");

    let (rc, rj) = bench.lifecycle("resume", KEY, "s");
    assert_eq!(rc, 0);
    assert_eq!(rj["run_id"], run_id);
    assert_eq!(rj["status"], "not_run");

    // Retry within max_repairs=2 succeeds twice (attempts 2, 3), then refuses budget_exhausted
    let (t1, j1) = bench.lifecycle("retry", KEY, "s");
    assert_eq!(t1, 0);
    assert_eq!(j1["attempt"], 2);
    let (t2, j2) = bench.lifecycle("retry", KEY, "s");
    assert_eq!(t2, 0);
    assert_eq!(j2["attempt"], 3);
    let (t3, j3) = bench.lifecycle("retry", KEY, "s");
    assert_eq!(t3, 1);
    assert_eq!(j3["refusal_code"], "budget_exhausted");

    // Cancel preserves origin_pins
    let (cc, cj) = bench.lifecycle("cancel", KEY, "s");
    assert_eq!(cc, 0);
    assert_eq!(cj["status"], "cancelled");
    assert_eq!(cj["origin_pins"][0]["pin_id"], "pin-eff-spacing-1");
}

#[test]
fn emits_full_run_transcript_and_verifies_real_before_after_png_bundle() {
    let bench = Bench::new("bundle-png");
    let handoff = bench.handoff();

    let (code, intake_json) = bench.intake(&handoff, "wBsob");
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

    let (v_code, v_json) = bench.verify(&handoff, &bench.patch(), "wBAsob");
    assert_eq!(v_code, 0, "{v_json}");
    assert_eq!(v_json["status"], "verified");
    assert_eq!(v_json["screenshot_artifacts"]["before"]["verified"], true);
    assert_eq!(v_json["screenshot_artifacts"]["after"]["verified"], true);
    assert_eq!(v_json["screenshot_artifacts"]["after"]["sha256"], AFTER_SHA);
    assert_eq!(
        v_json["verifier_receipt"]["after_capture_digest"],
        AFTER_SHA
    );

    // Verify full bundle files on disk: result.json, transcript.jsonl, outbox-event.json, screenshots/before.png, screenshots/after.png
    assert!(bench.bundle.join("result.json").is_file());
    assert!(bench.bundle.join("transcript.jsonl").is_file());
    assert!(bench.bundle.join("outbox-event.json").is_file());
    assert!(bench.bundle.join("screenshots/before.png").is_file());
    assert!(bench.bundle.join("screenshots/after.png").is_file());

    let transcript_count = fs::read_to_string(bench.bundle.join("transcript.jsonl"))
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    assert!(transcript_count >= 6);

    // Tampered/non-PNG screenshot refused fail-closed
    let bad_png = bench.tmp.join("bad.png");
    fs::write(&bad_png, b"not-a-png").unwrap();
    let (bad_code, bad_json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        bench.ws.to_str().unwrap(),
        "--before-screenshot",
        bad_png.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(bad_code, 1);
    assert_eq!(bad_json["refusal_code"], "invalid_screenshot_artifact");
}

// ---------------------------------------------------------------------------------------------
// Finding 2: idempotency keys cannot leave the state directory.
// ---------------------------------------------------------------------------------------------

#[test]
fn lifecycle_key_cannot_read_a_record_outside_the_state_directory() {
    let bench = Bench::new("key-read");
    let (code, _) = bench.intake(&bench.handoff(), "wBs");
    assert_eq!(code, 0);

    // A well-formed record one level above <state>/swarf-handoff/..: the old cancel read it.
    let outside = bench.tmp.join("outside.json");
    fs::copy(bench.state_file(KEY), &outside).unwrap();
    let before = fs::read(&outside).unwrap();

    for action in ["interrupt", "resume", "cancel", "retry"] {
        for key in [
            "../../outside",
            "..",
            "a/b",
            "a\\b",
            "a..b",
            "",
            ".hidden",
            "trailing.",
            outside.with_extension("").to_str().unwrap(),
        ] {
            let outcome = bench.lifecycle(action, key, "s");
            assert_refused(&outcome, "invalid_idempotency_key");
        }
    }
    assert_eq!(fs::read(&outside).unwrap(), before);
    assert_eq!(bench.stored()["status"], "not_run");
}

#[test]
fn a_record_carrying_a_traversal_key_is_not_written_outside_the_state_directory() {
    let bench = Bench::new("key-write");
    let (code, _) = bench.intake(&bench.handoff(), "wBs");
    assert_eq!(code, 0);

    let mut planted = bench.stored();
    planted["idempotency_key"] = json!("../../escaped-write");
    planted["outbox_event"]["idempotency_key"] = json!("../../escaped-write");
    fs::write(bench.state_file("planted"), planted.to_string()).unwrap();

    for action in ["interrupt", "cancel", "retry"] {
        let outcome = bench.lifecycle(action, "planted", "s");
        assert_refused(&outcome, "state_record_invalid");
    }
    assert!(!bench.tmp.join("escaped-write.json").exists());
    assert!(!bench.state.join("escaped-write.json").exists());
}

#[test]
fn a_handoff_idempotency_key_must_be_an_opaque_id() {
    let bench = Bench::new("key-handoff");
    for (index, key) in [
        "../../escaped-write",
        "..",
        "a/b",
        "a\\b",
        "a..b",
        "",
        "/tmp/absolute",
        "nul\u{0}byte",
        ".hidden",
    ]
    .into_iter()
    .enumerate()
    {
        let handoff = bench.handoff_with(&format!("key-{index}.json"), |doc| {
            doc["idempotency_key"] = json!(key);
        });
        let (code, json) = bench.intake(&handoff, "wBs");
        assert_eq!(code, 1, "{key:?}: {json}");
        assert_eq!(json["refusal_code"], "swarf_invalid_id", "{key:?}");
    }
    assert!(
        !bench.state.exists(),
        "no state is written for a refused key"
    );
}

#[cfg(unix)]
#[test]
fn a_state_file_or_state_directory_that_is_a_link_is_refused() {
    let bench = Bench::new("key-link");
    let handoff = bench.handoff();

    // The state file is a link to a file outside the state directory.
    let outside = bench.tmp.join("outside-target.json");
    fs::write(&outside, "{}").unwrap();
    fs::create_dir_all(bench.state.join("swarf-handoff")).unwrap();
    std::os::unix::fs::symlink(&outside, bench.state_file(KEY)).unwrap();
    assert_refused(&bench.intake(&handoff, "wBs"), "state_path_escape");
    assert_refused(&bench.lifecycle("cancel", KEY, "s"), "state_path_escape");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "{}");

    // The swarf-handoff directory is a link out of the state directory.
    fs::remove_dir_all(&bench.state).unwrap();
    let elsewhere = bench.tmp.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::create_dir_all(&bench.state).unwrap();
    std::os::unix::fs::symlink(&elsewhere, bench.state.join("swarf-handoff")).unwrap();
    assert_refused(&bench.intake(&handoff, "wBs"), "state_path_escape");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

// ---------------------------------------------------------------------------------------------
// QA round 2: the state, outbox and bundle sinks are never written through a link.
// ---------------------------------------------------------------------------------------------

/// The names and bytes of the files directly inside `dir`, sorted by name.
#[cfg(unix)]
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            let entry = entry.expect("dir entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, fs::read(entry.path()).expect("read file"))
        })
        .collect();
    files.sort();
    files
}

/// The names of the entries directly inside `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// Remove `path` whether it is a directory, a file or a link, without following a link.
#[cfg(unix)]
fn remove_entry(path: &Path) {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path).expect("remove dir"),
        Ok(_) => fs::remove_file(path).expect("remove file"),
        Err(_) => {}
    }
}

#[cfg(unix)]
impl Bench {
    /// Empty the state, outbox and bundle sinks, so the next run starts from nothing.
    fn clear_sinks(&self) {
        for sink in [&self.state, &self.outbox, &self.bundle] {
            remove_entry(sink);
        }
    }

    /// The outbox event id of an accepted intake of `handoff`, from a run that writes no sink.
    fn intake_event_id(&self, handoff: &Path) -> String {
        let (code, json) = self.intake(handoff, "wB");
        assert_eq!(code, 0, "{json}");
        json["outbox_event"]["event_id"]
            .as_str()
            .expect("event id")
            .to_owned()
    }
}

#[cfg(unix)]
#[test]
fn a_bundle_file_that_is_a_link_is_refused_and_its_target_is_unchanged() {
    use std::os::unix::fs::symlink;

    let bench = Bench::new("bundle-file-link");
    let handoff = bench.handoff();
    let outside = bench.tmp.join("outside.txt");

    for name in [
        "result.json",
        "transcript.jsonl",
        "outbox-event.json",
        "screenshots/before.png",
    ] {
        fs::write(&outside, "outside\n").unwrap();
        let link = bench.bundle.join(name);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&outside, &link).unwrap();

        assert_refused(&bench.intake(&handoff, "wBsob"), "bundle_path_escape");
        assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n", "{name}");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink(), "{name}");
        // Every sink is checked before the first write, so the state and outbox stay empty.
        assert!(!bench.state_file(KEY).exists(), "{name}");
        assert!(!bench.outbox.exists(), "{name}");

        // Without the link the same intake writes the bundle, and the old target stays as it was.
        fs::remove_file(&link).unwrap();
        let (code, json) = bench.intake(&handoff, "wBsob");
        assert_eq!(code, 0, "{name}: {json}");
        assert!(fs::symlink_metadata(&link).unwrap().is_file(), "{name}");
        assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n", "{name}");
        bench.clear_sinks();
    }

    // A link where an earlier attempt's after.png was is refused, not removed or followed.
    fs::create_dir_all(bench.bundle.join("screenshots")).unwrap();
    symlink(&outside, bench.bundle.join("screenshots/after.png")).unwrap();
    assert_refused(&bench.intake(&handoff, "wBb"), "bundle_path_escape");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
    assert!(!bench.bundle.join("result.json").exists());
}

#[cfg(unix)]
#[test]
fn an_outbox_event_file_that_is_a_link_is_refused_and_its_target_is_unchanged() {
    let bench = Bench::new("outbox-file-link");
    let handoff = bench.handoff();
    let event = bench.intake_event_id(&handoff);
    let outside = bench.tmp.join("outside.json");
    fs::write(&outside, "outside\n").unwrap();
    fs::create_dir_all(&bench.outbox).unwrap();
    let link = bench.outbox.join(format!("{event}.json"));
    std::os::unix::fs::symlink(&outside, &link).unwrap();

    assert_refused(&bench.intake(&handoff, "wBsob"), "outbox_path_escape");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
    assert!(!bench.state_file(KEY).exists());
    assert!(!bench.bundle.exists());

    fs::remove_file(&link).unwrap();
    let (code, json) = bench.intake(&handoff, "wBsob");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["outbox_event"]["event_id"], event.as_str());
    assert!(fs::symlink_metadata(&link).unwrap().is_file());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside\n");
}

#[cfg(unix)]
#[test]
fn a_dangling_link_in_the_bundle_or_outbox_is_refused_and_its_target_is_not_created() {
    use std::os::unix::fs::symlink;

    let bench = Bench::new("dangling-link");
    let handoff = bench.handoff();
    let missing = bench.tmp.join("missing-target.json");

    fs::create_dir_all(bench.bundle.join("screenshots")).unwrap();
    for name in ["result.json", "screenshots/before.png"] {
        let link = bench.bundle.join(name);
        symlink(&missing, &link).unwrap();
        assert_refused(&bench.intake(&handoff, "wBb"), "bundle_path_escape");
        assert!(fs::symlink_metadata(&missing).is_err(), "{name}");
        fs::remove_file(&link).unwrap();
    }

    let event = bench.intake_event_id(&handoff);
    fs::create_dir_all(&bench.outbox).unwrap();
    symlink(&missing, bench.outbox.join(format!("{event}.json"))).unwrap();
    assert_refused(&bench.intake(&handoff, "wBo"), "outbox_path_escape");
    assert!(fs::symlink_metadata(&missing).is_err());

    // A dangling link as the sink root itself.
    for (flag, root, code) in [
        ("b", &bench.bundle, "bundle_path_escape"),
        ("o", &bench.outbox, "outbox_path_escape"),
        ("s", &bench.state, "state_path_escape"),
    ] {
        remove_entry(root);
        symlink(&missing, root).unwrap();
        assert_refused(&bench.intake(&handoff, &format!("wB{flag}")), code);
        assert!(fs::symlink_metadata(&missing).is_err(), "{flag}");
        remove_entry(root);
    }
}

#[cfg(unix)]
#[test]
fn a_sink_directory_that_is_a_link_is_refused_and_nothing_is_written_through_it() {
    use std::os::unix::fs::symlink;

    let bench = Bench::new("sink-dir-link");
    let handoff = bench.handoff();
    let outside = bench.tmp.join("outside");

    // <bundle>/screenshots links to a directory holding an after.png the record does not name: the
    // stale-screenshot sweep must not remove it, and before.png must not be written next to it.
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("after.png"), "outside\n").unwrap();
    fs::create_dir_all(&bench.bundle).unwrap();
    symlink(&outside, bench.bundle.join("screenshots")).unwrap();
    assert_refused(&bench.intake(&handoff, "wBsob"), "bundle_path_escape");
    assert_eq!(
        snapshot(&outside),
        vec![("after.png".to_owned(), b"outside\n".to_vec())]
    );
    assert!(!bench.state_file(KEY).exists());
    bench.clear_sinks();

    // --bundle, --outbox and --state each a link to an empty directory outside the sink.
    remove_entry(&outside);
    fs::create_dir_all(&outside).unwrap();
    for (flag, root, code) in [
        ("b", &bench.bundle, "bundle_path_escape"),
        ("o", &bench.outbox, "outbox_path_escape"),
        ("s", &bench.state, "state_path_escape"),
    ] {
        symlink(&outside, root).unwrap();
        assert_refused(&bench.intake(&handoff, &format!("wB{flag}")), code);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{flag}");
        // A trailing slash does not make the root a directory to follow.
        let mut args = vec![
            "swarf-handoff".to_owned(),
            "intake".to_owned(),
            "--input".to_owned(),
            handoff.to_str().unwrap().to_owned(),
        ];
        args.extend(bench.options("wB"));
        args.extend(bench.options(flag));
        let with_slash = args.last_mut().unwrap();
        with_slash.push('/');
        assert_refused(&run_cli(&args), code);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{flag}/");
        fs::remove_file(root).unwrap();
    }

    // A stored run whose --state directory is later swapped for a link: every command refuses it,
    // and the record behind the link keeps its status.
    let (code, json) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0, "{json}");
    let moved = bench.tmp.join("moved-state");
    fs::rename(&bench.state, &moved).unwrap();
    symlink(&moved, &bench.state).unwrap();
    let stored = fs::read(moved.join("swarf-handoff").join(format!("{KEY}.json"))).unwrap();
    for action in ["interrupt", "cancel"] {
        assert_refused(&bench.lifecycle(action, KEY, "s"), "state_path_escape");
    }
    assert_refused(
        &bench.verify(&handoff, &bench.patch(), "wBAs"),
        "state_path_escape",
    );
    assert_eq!(
        fs::read(moved.join("swarf-handoff").join(format!("{KEY}.json"))).unwrap(),
        stored
    );
}

#[test]
fn a_repeated_intake_rewrites_its_own_sink_files() {
    let bench = Bench::new("sink-rewrite");
    let handoff = bench.handoff();
    for _ in 0..2 {
        let (code, json) = bench.intake(&handoff, "wBob");
        assert_eq!(code, 0, "{json}");
    }
    let (code, report) = bench.verify_bundle("b");
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["status"], "valid", "{report}");

    // The writes went through temporary files, and none is left behind.
    for dir in [
        bench.bundle.clone(),
        bench.bundle.join("screenshots"),
        bench.outbox.clone(),
    ] {
        for name in names(&dir) {
            assert!(!name.ends_with(".tmp"), "{}/{name}", dir.display());
        }
    }
    assert_eq!(names(&bench.outbox).len(), 1);
}

// ---------------------------------------------------------------------------------------------
// Finding 3: scope comes from diff_text, not from touched_files.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_diff_that_edits_a_protected_file_is_refused_whatever_touched_files_says() {
    let bench = Bench::new("scope-protected");
    let handoff = bench.handoff();

    let cases = [
        // The review's repro: the diff edits the policy, touched_files names only the Blade file.
        ("policy", file_diff(POLICY)),
        // The protected file is the second file of the diff.
        ("second", format!("{}{}", good_diff(), file_diff(POLICY))),
        // Only the +++ header names it.
        (
            "plus",
            format!("--- a/{ALLOWED}\n+++ b/{POLICY}\n@@ -1,1 +1,1 @@\n-a\n+b\n"),
        ),
        // A rename onto it.
        (
            "rename",
            format!(
                "diff --git a/{ALLOWED} b/{POLICY}\nsimilarity index 100%\nrename from {ALLOWED}\nrename to {POLICY}\n"
            ),
        ),
        // A copy onto the test oracle that crit-spacing runs.
        (
            "copy",
            format!(
                "diff --git a/{ALLOWED} b/tests/Feature/Notes/CreateNoteTest.php\nsimilarity index 100%\ncopy from {ALLOWED}\ncopy to tests/Feature/Notes/CreateNoteTest.php\n"
            ),
        ),
        // A quoted path, as Git prints a path with special characters.
        (
            "quoted",
            file_diff(POLICY).replace(
                &format!("a/{POLICY} b/{POLICY}"),
                &format!("\"a/{POLICY}\" \"b/{POLICY}\""),
            ),
        ),
        // Built-in protections that no grant lists.
        (
            "migration",
            file_diff("database/migrations/2026_01_01_000000_create_notes.php"),
        ),
        ("auth-config", file_diff("config/auth.php")),
        (
            "middleware",
            file_diff("app/Http/Middleware/Authenticate.php"),
        ),
        ("case", file_diff("app/policies/notepolicy.php")),
        ("env", file_diff(".env")),
    ];
    for (name, diff) in cases {
        let patch = bench.patch_with(&format!("{name}.json"), |doc| {
            doc["diff_text"] = json!(diff);
        });
        let outcome = bench.verify(&handoff, &patch, "wBA");
        assert_refused(&outcome, "protected_file_edit");
        assert_eq!(
            outcome.1["patch"]["protected_files_untouched"], false,
            "{name}"
        );
        assert_eq!(
            outcome.1["loop_stages"]["oracle_protected"], false,
            "{name}"
        );
    }
}

#[test]
fn an_empty_or_unreadable_diff_is_refused() {
    let bench = Bench::new("scope-empty");
    let handoff = bench.handoff();

    // The review's repro: no diff and no touched files.
    let empty = bench.patch_with("empty.json", |doc| {
        doc["diff_text"] = json!("");
        doc["touched_files"] = json!([]);
    });
    assert_refused(&bench.verify(&handoff, &empty, "wBA"), "empty_diff");

    // Text with no file header changes no file.
    let prose = bench.patch_with("prose.json", |doc| {
        doc["diff_text"] = json!("I changed the spacing.\n");
    });
    assert_refused(&bench.verify(&handoff, &prose, "wBA"), "empty_diff");

    // A hunk header that claims more lines than follow could swallow a later file header.
    let swallowed = bench.patch_with("swallowed.json", |doc| {
        doc["diff_text"] = json!(format!(
            "--- a/{ALLOWED}\n+++ b/{ALLOWED}\n@@ -1,9 +1,9 @@\n-a\n+b\n--- a/{POLICY}\n+++ b/{POLICY}\n@@ -1,1 +1,1 @@\n-a\n+b\n"
        ));
    });
    assert_refused(&bench.verify(&handoff, &swallowed, "wBA"), "invalid_diff");

    // Headers without the a/ and b/ prefixes cannot be read without guessing.
    let bare = bench.patch_with("bare.json", |doc| {
        doc["diff_text"] = json!(format!(
            "--- {ALLOWED}\n+++ {ALLOWED}\n@@ -1,1 +1,1 @@\n-a\n+b\n"
        ));
    });
    assert_refused(&bench.verify(&handoff, &bare, "wBA"), "invalid_diff");
}

#[test]
fn touched_files_must_equal_the_files_the_diff_changes() {
    let bench = Bench::new("scope-touched");
    // Two allowed files, so the only fault in each case is the touched_files claim.
    let second = "resources/views/components/eff/note-form.blade.php";
    let handoff = bench.handoff_with("two-allowed.json", |doc| {
        doc["grant"]["allowed_files"] = json!([ALLOWED, second]);
    });

    let missing = bench.patch_with("missing.json", |doc| {
        doc["touched_files"] = json!([]);
    });
    assert_refused(
        &bench.verify(&handoff, &missing, "wBA"),
        "touched_files_mismatch",
    );

    let fewer = bench.patch_with("fewer.json", |doc| {
        doc["diff_text"] = json!(format!("{}{}", good_diff(), file_diff(second)));
    });
    assert_refused(
        &bench.verify(&handoff, &fewer, "wBA"),
        "touched_files_mismatch",
    );

    let more = bench.patch_with("more.json", |doc| {
        doc["touched_files"] = json!([ALLOWED, second]);
    });
    assert_refused(
        &bench.verify(&handoff, &more, "wBA"),
        "touched_files_mismatch",
    );

    // Both files in the diff and in touched_files: verified.
    let both = bench.patch_with("both.json", |doc| {
        doc["diff_text"] = json!(format!("{}{}", good_diff(), file_diff(second)));
        doc["touched_files"] = json!([second, ALLOWED]);
    });
    let (code, json) = bench.verify(&handoff, &both, "wBA");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["patch"]["touched_files"], json!([second, ALLOWED]));
}

#[test]
fn a_diff_path_outside_allowed_files_is_refused() {
    let bench = Bench::new("scope-outside");
    let handoff = bench.handoff();
    let other = "resources/views/components/eff/note-form.blade.php";

    // touched_files names only the allowed file; the diff also edits another one.
    let hidden = bench.patch_with("hidden.json", |doc| {
        doc["diff_text"] = json!(format!("{}{}", good_diff(), file_diff(other)));
    });
    let outcome = bench.verify(&handoff, &hidden, "wBA");
    assert_refused(&outcome, "out_of_scope_edit");
    assert_eq!(outcome.1["patch"]["within_allowed_scope"], false);

    let traversal = bench.patch_with("traversal.json", |doc| {
        doc["diff_text"] = json!(file_diff("../outside.php"));
        doc["touched_files"] = json!(["../outside.php"]);
    });
    assert_refused(
        &bench.verify(&handoff, &traversal, "wBA"),
        "out_of_scope_edit",
    );
}

#[test]
fn a_removed_line_that_looks_like_a_header_does_not_change_the_scope() {
    let bench = Bench::new("scope-hunk");
    // Inside a counted hunk, "--- a/..." is a removed line, as git apply reads it.
    let patch = bench.patch_with("comment.json", |doc| {
        doc["diff_text"] = json!(format!(
            "diff --git a/{ALLOWED} b/{ALLOWED}\n--- a/{ALLOWED}\n+++ b/{ALLOWED}\n@@ -1,2 +1,2 @@\n--- a/{POLICY}\n+++ b/{POLICY}\n context\n"
        ));
    });
    let (code, json) = bench.verify(&bench.handoff(), &patch, "wBA");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["patch"]["touched_files"], json!([ALLOWED]));
}

#[test]
fn a_grant_cannot_allow_a_protected_file() {
    let bench = Bench::new("scope-grant");
    for (index, path) in [
        "database/migrations/2026_01_01_000000_create_notes.php",
        "app/Policies/OtherPolicy.php",
        "config/auth.php",
        "tests/Feature/Notes/CreateNoteTest.php",
    ]
    .into_iter()
    .enumerate()
    {
        let handoff = bench.handoff_with(&format!("grant-{index}.json"), |doc| {
            doc["grant"]["allowed_files"] = json!([ALLOWED, path]);
            doc["grant"]["protected_files"] = json!([POLICY]);
        });
        let (code, json) = bench.intake(&handoff, "wB");
        assert_eq!(code, 1, "{path}: {json}");
        assert_eq!(json["refusal_code"], "swarf_protected_overlap", "{path}");
    }
}

// ---------------------------------------------------------------------------------------------
// Finding 4: idempotency.
// ---------------------------------------------------------------------------------------------

#[test]
fn intake_refuses_a_different_payload_under_an_existing_key() {
    let bench = Bench::new("idem-payload");
    let handoff = bench.handoff();
    let (code, first) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0, "{first}");
    let stored = fs::read(bench.state_file(KEY)).unwrap();

    // The review's repro: another request_id, comment and allowed_files under the same key.
    let other = bench.handoff_with("other.json", |doc| {
        doc["request_id"] = json!("req-eff-spacing-002");
        doc["pins"][0]["comment_text"] = json!("Delete the whole form.");
        doc["grant"]["allowed_files"] = json!([
            ALLOWED,
            "resources/views/components/eff/note-form.blade.php"
        ]);
    });
    let outcome = bench.intake(&other, "wBs");
    assert_refused(&outcome, "idempotency_payload_mismatch");
    assert_eq!(outcome.1["run_id"], first["run_id"]);
    assert_eq!(fs::read(bench.state_file(KEY)).unwrap(), stored);

    // verify-return with the changed payload is refused the same way.
    let outcome = bench.verify(&other, &bench.patch(), "wBAs");
    assert_refused(&outcome, "idempotency_payload_mismatch");
    assert_eq!(fs::read(bench.state_file(KEY)).unwrap(), stored);

    // The same payload with its keys in another order is the same request.
    let reordered = bench.tmp.join("reordered.json");
    let doc: Value = serde_json::from_str(&fs::read_to_string(&handoff).unwrap()).unwrap();
    let mut keys: Vec<(String, Value)> = doc.as_object().unwrap().clone().into_iter().collect();
    keys.reverse();
    let reversed: serde_json::Map<String, Value> = keys.into_iter().collect();
    fs::write(&reordered, Value::Object(reversed).to_string()).unwrap();
    let (code, replay) = bench.intake(&reordered, "wBs");
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay, first);
}

#[test]
fn a_refused_intake_is_not_cached() {
    let bench = Bench::new("idem-refused");
    let handoff = bench.handoff();

    // The review's repro: no before PNG, refused, then the same key again.
    for _ in 0..2 {
        let outcome = bench.intake(&handoff, "ws");
        assert_refused(&outcome, "missing_screenshot_artifact");
        assert!(!bench.state_file(KEY).exists(), "a refusal is not stored");
    }

    // Once the fault is fixed, the same key is accepted.
    let (code, json) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "not_run");
    assert_eq!(json["attempt"], 1);
    assert!(bench.state_file(KEY).is_file());
}

#[test]
fn a_refused_verify_return_without_an_accepted_intake_is_not_cached() {
    let bench = Bench::new("idem-verify");
    let handoff = bench.handoff();
    let bad = bench.patch_with("bad.json", |doc| {
        doc["diff_text"] = json!(file_diff(POLICY));
    });
    assert_refused(&bench.verify(&handoff, &bad, "wBAs"), "protected_file_edit");
    assert!(!bench.state_file(KEY).exists());

    let (code, json) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "not_run");
}

#[test]
fn an_attached_only_intake_does_not_block_a_later_dispatch() {
    let bench = Bench::new("idem-attach");
    let attach = bench.handoff_with("attach.json", |doc| {
        doc["explicit_dispatch"] = json!(false);
    });
    let (code, json) = bench.intake(&attach, "wBs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "attached_only");
    assert_eq!(json["verifier_receipt"]["verdict"], "NOT_RUN");
    assert!(!bench.state_file(KEY).exists(), "attach-only is not stored");

    let attach_mode = bench.handoff_with("attach-mode.json", |doc| {
        doc["execution_mode"] = json!("attach_only");
    });
    let (code, json) = bench.intake(&attach_mode, "wBs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "attached_only");
    assert!(!bench.state_file(KEY).exists());

    // The explicit dispatch on the same key runs.
    let (code, json) = bench.intake(&bench.handoff(), "wBs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "not_run");
    assert_eq!(json["attempt"], 1);
    assert_eq!(bench.stored()["status"], "not_run");
}

// ---------------------------------------------------------------------------------------------
// Finding 5: screenshots and digests.
// ---------------------------------------------------------------------------------------------

#[test]
fn an_available_image_requires_its_screenshots() {
    let bench = Bench::new("shots-required");
    let handoff = bench.handoff();

    // Intake without --before-screenshot was not_run with exit 0.
    assert_refused(&bench.intake(&handoff, "w"), "missing_screenshot_artifact");

    // verify-return with no screenshots was verified / PASS with both artifacts null.
    let outcome = bench.verify(&handoff, &bench.patch(), "w");
    assert_refused(&outcome, "missing_screenshot_artifact");

    // Before without after.
    let outcome = bench.verify(&handoff, &bench.patch(), "wB");
    assert_refused(&outcome, "missing_screenshot_artifact");
    assert_eq!(outcome.1["screenshot_artifacts"]["after"], Value::Null);

    // After without before.
    let outcome = bench.verify(&handoff, &bench.patch(), "wA");
    assert_refused(&outcome, "missing_screenshot_artifact");

    // A before PNG that is gone.
    let gone = bench.tmp.join("gone.png");
    let (code, json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        bench.ws.to_str().unwrap(),
        "--before-screenshot",
        gone.to_str().unwrap(),
    ]);
    assert_refused(&(code, json), "missing_screenshot_artifact");
}

#[test]
fn verify_return_reads_the_before_png_that_intake_verified() {
    let bench = Bench::new("shots-carried");
    let handoff = bench.handoff();
    let copy = bench.tmp.join("before.png");
    fs::copy(before_png(), &copy).unwrap();
    let (code, json) = run_cli(&[
        "swarf-handoff",
        "intake",
        "--input",
        handoff.to_str().unwrap(),
        "--workspace",
        bench.ws.to_str().unwrap(),
        "--state",
        bench.state.to_str().unwrap(),
        "--before-screenshot",
        copy.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{json}");

    // The stored before PNG changed after intake: its bytes are read again, and refused.
    fs::write(&copy, b"\x89PNG\r\n\x1a\nchanged").unwrap();
    let outcome = bench.verify(&handoff, &bench.patch(), "wAs");
    assert_refused(&outcome, "screenshot_digest_mismatch");

    // The refused record no longer names a before PNG, so the next attempt must give one.
    assert_eq!(
        bench.stored()["screenshot_artifacts"]["before"],
        Value::Null
    );
    let (code, json) = bench.lifecycle("retry", KEY, "s");
    assert_eq!(code, 0, "{json}");
    let outcome = bench.verify(&handoff, &bench.patch(), "wAs");
    assert_refused(&outcome, "missing_screenshot_artifact");
    let (code, json) = bench.lifecycle("retry", KEY, "s");
    assert_eq!(code, 0, "{json}");
    let (code, json) = bench.verify(&handoff, &bench.patch(), "wBAs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "verified");

    // An unchanged before PNG from intake is read again and is enough.
    let carried = Bench::new("shots-carried-ok");
    let handoff = carried.handoff();
    let (code, json) = carried.intake(&handoff, "wBs");
    assert_eq!(code, 0, "{json}");
    let (code, json) = carried.verify(&handoff, &carried.patch(), "wAs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["screenshot_artifacts"]["before"]["sha256"], BEFORE_SHA);
}

#[test]
fn every_pin_capture_digest_is_checked() {
    let bench = Bench::new("shots-pins");
    let second_png = bench.tmp.join("second.png");
    fs::write(&second_png, b"\x89PNG\r\n\x1a\nsecond pin capture").unwrap();
    let second_sha = sha256(&fs::read(&second_png).unwrap());
    let stray_png = bench.tmp.join("stray.png");
    fs::write(&stray_png, b"\x89PNG\r\n\x1a\nnot a pinned capture").unwrap();

    let handoff = bench.handoff_with("two-pins.json", |doc| {
        let mut pin = doc["pins"][0].clone();
        pin["pin_id"] = json!("pin-eff-spacing-2");
        pin["capture_id"] = json!("cap-eff-new-note-768");
        pin["capture_digest"] = json!(second_sha);
        doc["pins"].as_array_mut().unwrap().push(pin);
        doc["evidence_refs"].as_array_mut().unwrap().push(json!({
            "ref_id": "ev-cap-spacing-2",
            "kind": "capture",
            "sha256": second_sha,
            "bytes_authorized": true
        }));
    });
    let intake = |pngs: &[&Path]| {
        let mut args = vec![
            "swarf-handoff".to_owned(),
            "intake".to_owned(),
            "--input".to_owned(),
            handoff.to_str().unwrap().to_owned(),
        ];
        args.extend(bench.options("w"));
        for png in pngs {
            args.push("--before-screenshot".to_owned());
            args.push(png.to_str().unwrap().to_owned());
        }
        run_cli(&args)
    };

    // The review's repro: only the first pin's capture was checked.
    let outcome = intake(&[&before_png()]);
    assert_refused(&outcome, "missing_screenshot_artifact");
    assert!(
        outcome.1["refusal_reason"]
            .as_str()
            .unwrap()
            .contains("pin-eff-spacing-2")
    );
    assert_refused(&intake(&[&second_png]), "missing_screenshot_artifact");
    assert_refused(
        &intake(&[&before_png(), &stray_png]),
        "screenshot_digest_mismatch",
    );

    let (code, json) = intake(&[&second_png, &before_png()]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["screenshot_artifacts"]["before"]["sha256"], BEFORE_SHA);
    let extra = &json["screenshot_artifacts"]["additional_before"];
    assert_eq!(extra[0]["role"], "before-2");
    assert_eq!(extra[0]["sha256"], second_sha);

    // verify-return has the same rule.
    let outcome = bench.verify(&handoff, &bench.patch(), "wBA");
    assert_refused(&outcome, "missing_screenshot_artifact");
}

#[test]
fn the_after_png_needs_a_declared_digest_and_must_differ_from_the_before_png() {
    let bench = Bench::new("shots-after");
    let handoff = bench.handoff();

    // The review's repro: after_capture_digest null marked any PNG verified as after.
    let null_digest = bench.patch_with("null.json", |doc| {
        doc["after_capture_digest"] = Value::Null;
    });
    let outcome = bench.verify(&handoff, &null_digest, "wBA");
    assert_refused(&outcome, "missing_after_capture_digest");
    assert_eq!(outcome.1["screenshot_artifacts"]["after"], Value::Null);
    let outcome = bench.verify(&handoff, &null_digest, "wB");
    assert_refused(&outcome, "missing_after_capture_digest");

    // The before image passed as the after image, with and without its own digest declared.
    let before = before_png();
    let as_after = |patch: &Path| {
        let mut args = vec![
            "swarf-handoff".to_owned(),
            "verify-return".to_owned(),
            "--input".to_owned(),
            handoff.to_str().unwrap().to_owned(),
            "--patch".to_owned(),
            patch.to_str().unwrap().to_owned(),
            "--after-screenshot".to_owned(),
            before.to_str().unwrap().to_owned(),
        ];
        args.extend(bench.options("wB"));
        run_cli(&args)
    };
    assert_refused(&as_after(&null_digest), "missing_after_capture_digest");
    let same = bench.patch_with("same.json", |doc| {
        doc["after_capture_digest"] = json!(BEFORE_SHA);
    });
    assert_refused(&as_after(&same), "after_screenshot_unchanged");

    // A declared digest that is not the PNG's.
    let wrong = bench.patch_with("wrong.json", |doc| {
        doc["after_capture_digest"] = json!("c".repeat(64));
    });
    assert_refused(
        &bench.verify(&handoff, &wrong, "wBA"),
        "screenshot_digest_mismatch",
    );

    // patch.before_capture_digest must be the pinned capture.
    let before_claim = bench.patch_with("before-claim.json", |doc| {
        doc["before_capture_digest"] = json!("1".repeat(64));
    });
    let outcome = bench.verify(&handoff, &before_claim, "wBA");
    assert_refused(&outcome, "before_capture_digest_mismatch");
}

#[test]
fn a_pass_needs_a_sha256_evidence_digest() {
    let bench = Bench::new("evidence");
    let handoff = bench.handoff();
    for (index, digest) in [
        "not-a-digest".to_owned(),
        String::new(),
        "A".repeat(64),
        "a".repeat(63),
        "a".repeat(65),
        format!("sha256:{}", "a".repeat(64)),
        "g".repeat(64),
    ]
    .into_iter()
    .enumerate()
    {
        let patch = bench.patch_with(&format!("evidence-{index}.json"), |doc| {
            doc["criteria_results"][1]["evidence_digest"] = json!(digest);
        });
        let outcome = bench.verify(&handoff, &patch, "wBA");
        assert_refused(&outcome, "invalid_evidence_digest");
    }

    // A PASS with no digest at all stays not_run, as before.
    let null = bench.patch_with("evidence-null.json", |doc| {
        doc["criteria_results"][1]["evidence_digest"] = Value::Null;
    });
    let (code, json) = bench.verify(&handoff, &null, "wBA");
    assert_eq!(code, 1, "{json}");
    assert_eq!(json["status"], "not_run");
    assert_eq!(json["verifier_receipt"]["verdict"], "NOT_RUN");
}

// ---------------------------------------------------------------------------------------------
// Finding 6: confirmed scope and candidates.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_confirmed_scope_needs_a_candidate_of_that_scope() {
    let bench = Bench::new("scope-candidate");

    // The review's repro: confirmed definition, and the only candidate is a usage.
    let definition = bench.handoff_with("definition.json", |doc| {
        doc["pins"][0]["confirmed_scope"] = json!("definition");
    });
    let outcome = bench.intake(&definition, "wB");
    assert_refused(&outcome, "confirmed_scope_without_candidate");
    let outcome = bench.verify(&definition, &bench.patch(), "wBA");
    assert_refused(&outcome, "confirmed_scope_without_candidate");

    let usage = bench.handoff_with("usage.json", |doc| {
        doc["pins"][0]["source_candidates"][0]["scope"] = json!("definition");
    });
    assert_refused(
        &bench.intake(&usage, "wB"),
        "confirmed_scope_without_candidate",
    );

    let none = bench.handoff_with("none.json", |doc| {
        doc["pins"][0]["source_candidates"] = json!([]);
    });
    assert_refused(
        &bench.intake(&none, "wB"),
        "confirmed_scope_without_candidate",
    );

    // A definition candidate makes the confirmed definition scope acceptable.
    let with_definition = bench.handoff_with("with-definition.json", |doc| {
        doc["pins"][0]["confirmed_scope"] = json!("definition");
        doc["pins"][0]["source_candidates"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "scope": "definition",
                "component": "x-eff.note-form",
                "file": "resources/views/components/eff/note-form.blade.php",
                "line": 1,
                "column": 1,
                "sha256": "b7d3874d5319dde09ccfa10896b51afe196e6607b662d51c081fb8973972cc77"
            }));
    });
    let (code, json) = bench.intake(&with_definition, "wB");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "not_run");
}

#[test]
fn a_protected_file_cannot_be_a_source_candidate() {
    let bench = Bench::new("candidate-protected");
    let policy_sha = sha256(&fs::read(fixture("sources/NotePolicy.php")).unwrap());
    for (index, file) in [
        POLICY,
        "tests/Feature/Notes/CreateNoteTest.php",
        "database/migrations/2026_01_01_000000_create_notes.php",
    ]
    .into_iter()
    .enumerate()
    {
        let handoff = bench.handoff_with(&format!("candidate-{index}.json"), |doc| {
            doc["pins"][0]["source_candidates"][0]["file"] = json!(file);
            doc["pins"][0]["source_candidates"][0]["sha256"] = json!(policy_sha);
        });
        let (code, json) = bench.intake(&handoff, "wB");
        assert_eq!(code, 1, "{file}: {json}");
        assert_eq!(json["status"], "refused");
        assert_eq!(json["refusal_code"], "swarf_protected_candidate", "{file}");
        let (code, json) = bench.verify(&handoff, &bench.patch(), "wBA");
        assert_eq!(code, 1, "{file}: {json}");
        assert_eq!(json["refusal_code"], "swarf_protected_candidate", "{file}");
    }
}

// ---------------------------------------------------------------------------------------------
// Finding 7: the workspace.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_workspace_checks_are_never_skipped() {
    let bench = Bench::new("ws-required");
    let handoff = bench.handoff();

    // The review's repro: no --workspace skipped the source digest check and still passed.
    let outcome = bench.verify(&handoff, &bench.patch(), "BA");
    assert_refused(&outcome, "workspace_required");
    assert_eq!(outcome.1["verifier_receipt"]["verdict"], "BLOCKED");
    assert_refused(&bench.intake(&handoff, "B"), "workspace_required");

    // A directory that is not a Git checkout, and one inside another checkout.
    for dir in [bench.tmp.join("plain"), bench.ws.join("resources")] {
        fs::create_dir_all(&dir).unwrap();
        let mut args = vec![
            "swarf-handoff".to_owned(),
            "intake".to_owned(),
            "--input".to_owned(),
            handoff.to_str().unwrap().to_owned(),
            "--workspace".to_owned(),
            dir.to_str().unwrap().to_owned(),
        ];
        args.extend(bench.options("B"));
        assert_refused(&run_cli(&args), "workspace_not_git_repository");
    }
}

#[test]
fn the_workspace_head_must_be_the_base_revision() {
    let bench = Bench::new("ws-head");
    let handoff = bench.handoff();
    let (code, json) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0, "{json}");

    // A new commit that leaves every candidate file as it was: only HEAD moved.
    fs::write(bench.ws.join("README.md"), "later\n").unwrap();
    git(&bench.ws, &["add", "-A"]);
    git(&bench.ws, &["commit", "-q", "-m", "Later"]);

    let outcome = bench.verify(&handoff, &bench.patch(), "wBAs");
    assert_refused(&outcome, "workspace_revision_mismatch");
    assert_eq!(bench.stored()["status"], "refused");

    let fresh = bench.handoff_with("fresh.json", |doc| {
        doc["idempotency_key"] = json!("idem-eff-spacing-002");
    });
    assert_refused(&bench.intake(&fresh, "wB"), "workspace_revision_mismatch");
}

#[test]
fn a_dirty_workspace_fails_a_patch_that_claims_a_clean_repository() {
    let bench = Bench::new("ws-dirty");
    let handoff = bench.handoff();

    // An untracked file.
    fs::write(bench.ws.join("scratch.txt"), "left behind\n").unwrap();
    let outcome = bench.verify(&handoff, &bench.patch(), "wBA");
    assert_refused(&outcome, "workspace_dirty");
    fs::remove_file(bench.ws.join("scratch.txt")).unwrap();

    // A modified tracked file that is not a pinned candidate.
    fs::write(bench.ws.join(POLICY), "<?php // edited\n").unwrap();
    let outcome = bench.verify(&handoff, &bench.patch(), "wBA");
    assert_refused(&outcome, "workspace_dirty");

    // A modified candidate file is the source digest refusal.
    fs::write(bench.ws.join(ALLOWED), "tampered").unwrap();
    let outcome = bench.verify(&handoff, &bench.patch(), "wBA");
    assert_refused(&outcome, "source_digest_mismatch");

    // Clean again: verified.
    git(&bench.ws, &["checkout", "-q", "--", "."]);
    let (code, json) = bench.verify(&handoff, &bench.patch(), "wBA");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "verified");
}

#[test]
fn intake_refuses_a_dirty_workspace() {
    let bench = Bench::new("ws-dirty-intake");
    let handoff = bench.handoff();
    let scratch = bench.ws.join("scratch.txt");

    // An untracked file, then the same file staged.
    fs::write(&scratch, "left behind\n").unwrap();
    assert_refused(&bench.intake(&handoff, "wBs"), "workspace_dirty");
    git(&bench.ws, &["add", "scratch.txt"]);
    assert_refused(&bench.intake(&handoff, "wBs"), "workspace_dirty");
    git(&bench.ws, &["reset", "-q", "--", "scratch.txt"]);
    fs::remove_file(&scratch).unwrap();

    // A modified tracked file that is not a pinned candidate.
    fs::write(bench.ws.join(POLICY), "<?php // edited\n").unwrap();
    assert_refused(&bench.intake(&handoff, "wBs"), "workspace_dirty");
    assert!(
        !bench.state_file(KEY).exists(),
        "a refused intake is not stored"
    );

    // Clean again: accepted.
    git(&bench.ws, &["checkout", "-q", "--", "."]);
    let (code, json) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "not_run");
}

// ---------------------------------------------------------------------------------------------
// Finding 8: lifecycle and bundle integrity.
// ---------------------------------------------------------------------------------------------

#[test]
fn verify_return_after_cancel_is_refused() {
    let bench = Bench::new("life-cancel");
    let handoff = bench.handoff();
    let (code, _) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0);
    let (code, json) = bench.lifecycle("cancel", KEY, "s");
    assert_eq!(code, 0, "{json}");
    let stored = fs::read(bench.state_file(KEY)).unwrap();

    // The review's repro: verify-return after cancel returned verified / PASS.
    let outcome = bench.verify(&handoff, &bench.patch(), "wBAs");
    assert_refused(&outcome, "run_cancelled");
    assert_eq!(outcome.1["current_status"], "cancelled");

    for action in ["interrupt", "resume", "retry", "cancel"] {
        assert_refused(&bench.lifecycle(action, KEY, "s"), "run_cancelled");
    }
    assert_eq!(fs::read(bench.state_file(KEY)).unwrap(), stored);
    assert_eq!(bench.stored()["status"], "cancelled");
    assert_eq!(bench.stored()["verifier_receipt"]["verdict"], "NOT_RUN");

    // Intake replays the cancelled record; it does not start a run.
    let (_, replay) = bench.intake(&handoff, "wBs");
    assert_eq!(replay["status"], "cancelled");
}

#[test]
fn a_verified_run_cannot_be_undone() {
    let bench = Bench::new("life-verified");
    let (handoff, verified) = bench.verified_run("s");
    let stored = fs::read(bench.state_file(KEY)).unwrap();

    // The review's repro: interrupt then resume left status not_run with verdict PASS.
    for action in ["interrupt", "resume", "retry", "cancel"] {
        let outcome = bench.lifecycle(action, KEY, "s");
        assert_refused(&outcome, "invalid_lifecycle_transition");
        assert_eq!(outcome.1["current_status"], "verified");
        assert_eq!(outcome.1["current_verdict"], "PASS");
    }
    let outcome = bench.verify(&handoff, &bench.patch(), "wBAs");
    assert_refused(&outcome, "invalid_lifecycle_transition");

    assert_eq!(fs::read(bench.state_file(KEY)).unwrap(), stored);
    assert_eq!(bench.stored()["status"], "verified");
    assert_eq!(bench.stored()["verifier_receipt"]["verdict"], "PASS");

    let (code, replay) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 0);
    assert_eq!(replay, verified);
}

#[test]
fn status_and_verdict_stay_coherent_across_every_transition() {
    let bench = Bench::new("life-coherent");
    let handoff = bench.handoff();
    let coherent = |json: &Value| {
        let status = json["status"].as_str().unwrap();
        let verdict = json["verifier_receipt"]["verdict"].as_str().unwrap();
        let ok = match status {
            "verified" => verdict == "PASS",
            "failed" => verdict == "FAIL",
            "refused" => verdict == "FAIL" || verdict == "BLOCKED",
            _ => verdict == "NOT_RUN",
        };
        assert!(ok, "status {status} with verdict {verdict}");
        assert_eq!(json["outbox_event"]["status"], json["status"]);
        assert_eq!(
            json["outbox_event"]["verdict"],
            json["verifier_receipt"]["verdict"]
        );
    };

    let (_, json) = bench.intake(&handoff, "wBs");
    coherent(&json);

    // A failed verification, then interrupt is refused: only a not_run run is in flight.
    let failing = bench.patch_with("failing.json", |doc| {
        doc["criteria_results"][0]["status"] = json!("FAIL");
    });
    let (code, json) = bench.verify(&handoff, &failing, "wBAs");
    assert_eq!(code, 1);
    assert_eq!(json["status"], "failed");
    coherent(&json);
    let outcome = bench.lifecycle("interrupt", KEY, "s");
    assert_refused(&outcome, "invalid_lifecycle_transition");
    coherent(&bench.stored());

    // Intake replays a failed record with a non-zero exit.
    let (code, replay) = bench.intake(&handoff, "wBs");
    assert_eq!(code, 1);
    assert_eq!(replay["status"], "failed");

    // Retry clears the failed attempt's verdict, patch and results.
    let (code, json) = bench.lifecycle("retry", KEY, "s");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["status"], "not_run");
    assert_eq!(json["verifier_receipt"]["verdict"], "NOT_RUN");
    assert_eq!(json["verifier_receipt"]["criteria_results"], json!([]));
    assert_eq!(json["patch"], Value::Null);
    assert_eq!(json["refusal_code"], Value::Null);
    coherent(&json);

    for action in ["interrupt", "resume"] {
        let (code, json) = bench.lifecycle(action, KEY, "s");
        assert_eq!(code, 0, "{json}");
        coherent(&json);
    }
    // resume on a run that is not interrupted changes nothing.
    assert_refused(
        &bench.lifecycle("resume", KEY, "s"),
        "invalid_lifecycle_transition",
    );
    // verify-return on an interrupted run is refused until it is resumed.
    bench.lifecycle("interrupt", KEY, "s");
    let outcome = bench.verify(&handoff, &bench.patch(), "wBAs");
    assert_refused(&outcome, "invalid_lifecycle_transition");
    bench.lifecycle("resume", KEY, "s");

    let (code, json) = bench.verify(&handoff, &bench.patch(), "wBAs");
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["attempt"], 2);
    coherent(&json);
    coherent(&bench.stored());
}

#[test]
fn every_lifecycle_change_updates_the_receipt_and_keeps_the_bundle_valid() {
    let bench = Bench::new("life-receipt");
    let (code, json) = bench.intake(&bench.handoff(), "wBsob");
    assert_eq!(code, 0, "{json}");
    let mut receipts = vec![json["verifier_receipt"]["receipt_sha256"].clone()];
    let mut events = vec![json["outbox_event"]["event_id"].clone()];

    // The review's repro: cancel changed status and transcript and left receipt_sha256 as it was.
    for action in ["interrupt", "resume", "retry", "cancel"] {
        let (code, json) = bench.lifecycle(action, KEY, "sob");
        assert_eq!(code, 0, "{action}: {json}");
        let receipt = json["verifier_receipt"]["receipt_sha256"].clone();
        assert!(!receipts.contains(&receipt), "{action} kept an old receipt");
        assert_eq!(json["outbox_event"]["receipt_sha256"], receipt);
        assert_eq!(bench.stored(), json);
        let event = json["outbox_event"]["event_id"].clone();
        assert!(!events.contains(&event), "{action} reused an event id");
        assert!(
            bench
                .outbox
                .join(format!("{}.json", event.as_str().unwrap()))
                .is_file()
        );

        let (code, report) = bench.verify_bundle("bs");
        assert_eq!(code, 0, "{action}: {report}");
        assert_eq!(report["status"], "valid");
        assert_eq!(report["receipt_sha256"], receipt);
        receipts.push(receipt);
        events.push(event);
    }
}

#[test]
fn verify_bundle_accepts_a_whole_bundle_and_reports_the_state_check_it_did_not_run() {
    let bench = Bench::new("bundle-valid");
    let (_, verified) = bench.verified_run("sob");

    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["schema"], "molly.swarf_bundle_verification.v1");
    assert_eq!(report["status"], "valid");
    assert_eq!(report["run_status"], "verified");
    assert_eq!(report["verdict"], "PASS");
    assert_eq!(
        report["receipt_sha256"],
        verified["verifier_receipt"]["receipt_sha256"]
    );
    for name in [
        "receipt",
        "transcript",
        "outbox_event",
        "screenshots",
        "state",
    ] {
        assert_eq!(check(&report, name)["status"], "pass", "{name}");
    }

    // The receipt binds the bytes of transcript.jsonl.
    let transcript = fs::read(bench.bundle.join("transcript.jsonl")).unwrap();
    assert_eq!(
        verified["verifier_receipt"]["transcript_sha256"],
        sha256(&transcript)
    );

    // Without --state the state check is not_run, never pass.
    let (code, report) = bench.verify_bundle("b");
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["status"], "valid");
    assert_eq!(check(&report, "state")["status"], "not_run");
}

#[test]
fn verify_bundle_refuses_each_tampered_part() {
    let bench = Bench::new("bundle-tamper");
    bench.verified_run("sob");
    let bundle = &bench.bundle;
    let pristine = |name: &str| fs::read(bundle.join(name)).unwrap();
    let failing = |report: &Value| -> Vec<String> {
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["status"] == "fail")
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    };

    // The review's repro: transcript.jsonl forged with the same line count.
    let transcript = pristine("transcript.jsonl");
    let forged = String::from_utf8(transcript.clone())
        .unwrap()
        .replace("\"status\":\"fail\"", "\"status\":\"pass\"")
        .replace("Verified before PNG", "Verified some PNG");
    assert_ne!(forged.as_bytes(), transcript.as_slice());
    assert_eq!(
        forged.lines().count(),
        String::from_utf8_lossy(&transcript).lines().count()
    );
    fs::write(bundle.join("transcript.jsonl"), &forged).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["status"], "invalid");
    assert_eq!(failing(&report), ["transcript"]);
    fs::write(bundle.join("transcript.jsonl"), &transcript).unwrap();

    // result.json: the transcript inside it is forged the same way.
    let result = pristine("result.json");
    let forged = String::from_utf8(result.clone())
        .unwrap()
        .replace("Verified before PNG", "Verified some PNG");
    fs::write(bundle.join("result.json"), forged).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert!(failing(&report).contains(&"receipt".to_owned()), "{report}");

    // result.json: a status that its verdict cannot carry.
    let mut doc: Value = serde_json::from_slice(&result).unwrap();
    doc["status"] = json!("not_run");
    fs::write(bundle.join("result.json"), doc.to_string()).unwrap();
    let (code, report) = bench.verify_bundle("b");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["receipt"]);

    // result.json: a criterion result changed, the receipt left as it was.
    let mut doc: Value = serde_json::from_slice(&result).unwrap();
    doc["verifier_receipt"]["criteria_results"][0]["evidence_digest"] = json!("f".repeat(64));
    fs::write(bundle.join("result.json"), doc.to_string()).unwrap();
    let (code, report) = bench.verify_bundle("b");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["receipt"]);

    // result.json that is not JSON: the other checks are not_run.
    fs::write(bundle.join("result.json"), "{").unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(check(&report, "receipt")["status"], "fail");
    assert_eq!(check(&report, "transcript")["status"], "not_run");
    assert_eq!(check(&report, "state")["status"], "not_run");
    fs::write(bundle.join("result.json"), &result).unwrap();

    // outbox-event.json.
    let event = pristine("outbox-event.json");
    let mut doc: Value = serde_json::from_slice(&event).unwrap();
    doc["verdict"] = json!("FAIL");
    fs::write(bundle.join("outbox-event.json"), doc.to_string()).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["outbox_event"]);
    fs::write(bundle.join("outbox-event.json"), &event).unwrap();

    // A screenshot replaced, removed, and added.
    let after = pristine("screenshots/after.png");
    fs::copy(before_png(), bundle.join("screenshots/after.png")).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["screenshots"]);
    fs::remove_file(bundle.join("screenshots/after.png")).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["screenshots"]);
    fs::write(bundle.join("screenshots/after.png"), &after).unwrap();
    fs::write(bundle.join("screenshots/extra.png"), &after).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["screenshots"]);
    fs::remove_file(bundle.join("screenshots/extra.png")).unwrap();

    // The state record: changed, then missing.
    let state = fs::read(bench.state_file(KEY)).unwrap();
    let mut doc: Value = serde_json::from_slice(&state).unwrap();
    doc["next_action"] = json!("Merge it.");
    fs::write(bench.state_file(KEY), doc.to_string()).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["state"]);
    fs::remove_file(bench.state_file(KEY)).unwrap();
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 1, "{report}");
    assert_eq!(failing(&report), ["state"]);
    fs::write(bench.state_file(KEY), &state).unwrap();

    // Everything restored: valid again.
    let (code, report) = bench.verify_bundle("bs");
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["status"], "valid");
}

#[test]
fn a_tampered_state_record_stops_every_command() {
    let bench = Bench::new("state-tamper");
    let (handoff, _) = bench.verified_run("s");

    // A cancelled record edited back to verified, with the receipt left as it was.
    let mut doc = bench.stored();
    doc["verifier_receipt"]["criteria_results"][0]["status"] = json!("FAIL");
    fs::write(bench.state_file(KEY), doc.to_string()).unwrap();
    let edited = fs::read(bench.state_file(KEY)).unwrap();

    assert_refused(&bench.intake(&handoff, "wBs"), "state_record_invalid");
    let outcome = bench.verify(&handoff, &bench.patch(), "wBAs");
    assert_refused(&outcome, "state_record_invalid");
    assert_refused(&bench.lifecycle("cancel", KEY, "s"), "state_record_invalid");
    assert_eq!(fs::read(bench.state_file(KEY)).unwrap(), edited);
}

#[test]
fn verify_bundle_is_a_known_subcommand_and_needs_a_bundle() {
    let out = Command::new(bin())
        .args(["swarf-handoff", "verify-bundle"])
        .output()
        .expect("run molly-core");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("verify-bundle requires --bundle <dir>"),
        "{stderr}"
    );

    let out = Command::new(bin())
        .args(["swarf-handoff", "no-such-command"])
        .output()
        .expect("run molly-core");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("or verify-bundle"));
}
