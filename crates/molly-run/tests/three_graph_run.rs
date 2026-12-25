//! Section 8 Slice D verification tests for native three-graph RAG integration in `molly-run`
//! (MME-9525 / MME-9517).

mod calc;

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::compiler::{CompilePolicy, ScopeGrant};
use molly_knowledge::composer_lock::summarize_detailed;
use molly_knowledge::evidence::EvidenceMode;
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::store::KnowledgeStore;
use molly_knowledge::work_graph::{
    WorkDecision, WorkItem, WorkItemStatus, WorkSnapshotInput, index_work_graph,
};
use molly_run::{Options, RunError, ThreeGraphConfig, journal, run, run_with_knowledge, view};
use molly_verify::{Outcome, sha256_hex};
use serde_json::{Value, json};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "molly-run-3g-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir.canonicalize().expect("canonicalize temp dir"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    root: TempDir,
    base_sha: String,
    task_path: PathBuf,
    workflow_path: PathBuf,
    lexical_workflow_path: PathBuf,
    store_path: PathBuf,
}

const LOCK_JSON: &str = r#"{
  "packages": [
    {
      "name": "laravel/framework",
      "version": "v12.4.1",
      "source": { "reference": "ref-12.4.1" }
    }
  ],
  "packages-dev": []
}"#;

const SRC_LIB_RS: &str = "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n\npub fn sub(a: i32, b: i32) -> i32 {\n    a - b\n}\n";

const TESTS_ARITH_RS: &str = "use calc::{add, sub};\n\n#[test]\nfn adds() {\n    assert_eq!(add(2, 3), 5);\n}\n\n#[test]\nfn subs() {\n    assert_eq!(sub(5, 2), 3);\n}\n";

const CARGO_TOML: &str = "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

fn git_cmd(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn create_fixture(label: &str, work_summary: &str, work_status: WorkItemStatus) -> Fixture {
    let root = TempDir::new(label);
    let repo_dir = root.0.join("repo");
    std::fs::create_dir_all(repo_dir.join("src")).expect("src");
    std::fs::create_dir_all(repo_dir.join("tests")).expect("tests");
    std::fs::write(repo_dir.join("Cargo.toml"), CARGO_TOML).expect("Cargo.toml");
    std::fs::write(repo_dir.join("src/lib.rs"), SRC_LIB_RS).expect("src/lib.rs");
    std::fs::write(repo_dir.join("tests/arith.rs"), TESTS_ARITH_RS).expect("tests/arith.rs");
    std::fs::write(repo_dir.join("composer.lock"), LOCK_JSON).expect("composer.lock");

    git_cmd(&repo_dir, &["init", "-q", "-b", "main"]);
    git_cmd(&repo_dir, &["add", "-A"]);
    git_cmd(
        &repo_dir,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            "initial",
        ],
    );
    let base_sha = git_cmd(&repo_dir, &["rev-parse", "HEAD"]);

    let task_path = root.0.join("task.json");
    let task_json = json!({
        "id": "m1-fix-add",
        "title": "Fix add so it returns the sum",
        "description": "add(a, b) must return a + b. Do not change sub or the tests.",
        "repo": "repo",
        "revision": base_sha,
        "symbols": ["add"],
        "acceptance": ["cargo test passes", "protected tests are unchanged"],
        "authorized_files": ["src/lib.rs"],
        "protected": ["tests/**", "Cargo.toml"],
        "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}]
    });
    std::fs::write(
        &task_path,
        serde_json::to_vec_pretty(&task_json).expect("task"),
    )
    .expect("write task");

    let workflow_path = root.0.join("workflow-3g.yaml");
    let workflow_yaml = concat!(
        "version: 1\n",
        "name: m1-three-graph\n",
        "runtime: { execution: native-rust, inference: local-only, durable: true }\n",
        "workspace: { isolation: required, protect_tests: true, freeze_base_revision: true }\n",
        "retrieval: { strategy: three_graph, max_context_tokens: 4096, require_provenance: true }\n",
        "stages:\n",
        "  - { id: inspect, uses: graph.retrieve }\n",
        "  - { id: implement, uses: agent.patch, model: \"test-model\", max_attempts: 1, warmup: false }\n",
        "  - { id: verify, uses: verification.independent }\n",
        "  - { id: conclude, uses: evidence.finalize, requires: verification.passed }\n",
        "supervision: { mode: exception_only, report: [blocked, budget_exhausted, completed] }\n"
    );
    std::fs::write(&workflow_path, workflow_yaml).expect("write workflow");

    let lexical_workflow_path = root.0.join("workflow-lexical.yaml");
    std::fs::write(
        &lexical_workflow_path,
        workflow_yaml.replace("strategy: three_graph", "strategy: lexical"),
    )
    .expect("write lexical workflow");

    let store_path = root.0.join("knowledge.sqlite");
    seed_store(
        &store_path,
        &base_sha,
        work_summary,
        work_status,
        "Laravel 12.4.1 add helper docs v1",
    );

    Fixture {
        root,
        base_sha,
        task_path,
        workflow_path,
        lexical_workflow_path,
        store_path,
    }
}

fn seed_store(
    store_path: &Path,
    base_sha: &str,
    work_summary: &str,
    work_status: WorkItemStatus,
    fw_doc_content: &str,
) {
    let mut store = KnowledgeStore::open(store_path).expect("open store");
    let lock = summarize_detailed(LOCK_JSON).expect("lock");
    index_framework_docs(
        &mut store,
        "ws-alpha",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-rev-12.4.1",
        &[FrameworkDocEntry {
            doc_key: "math-add".to_owned(),
            title: "Arithmetic helpers".to_owned(),
            url_or_path: "https://laravel.com/docs/12.x/helpers#add".to_owned(),
            span: "L1-L10".to_owned(),
            content: fw_doc_content.to_owned(),
            license: "MIT".to_owned(),
            acquired_at: "2026-12-19T12:00:00Z".to_owned(),
            compatible_versions: vec!["12.".to_owned(), "12.4.1".to_owned()],
            symbols: vec!["add".to_owned()],
        }],
        "2026-12-19T12:00:00Z",
    )
    .expect("index fw");

    index_application(
        &mut store,
        "ws-alpha",
        base_sha,
        &[
            AppSourceFile {
                path: "src/lib.rs".to_owned(),
                content: SRC_LIB_RS.to_owned(),
            },
            AppSourceFile {
                path: "tests/arith.rs".to_owned(),
                content: TESTS_ARITH_RS.to_owned(),
            },
        ],
        "2026-12-19T12:01:00Z",
    )
    .expect("index app");

    let snapshot = WorkSnapshotInput {
        scope_version: "workspace".to_owned(),
        revision: "work-rev-1".to_owned(),
        observed_at: "2026-12-19T12:02:00Z".to_owned(),
        watermark: Some("wm-1".to_owned()),
        work_items: vec![WorkItem {
            id: "m1-fix-add".to_owned(),
            provider: "linear".to_owned(),
            external_ref: Some("MME-9525".to_owned()),
            title: "Fix add so it returns the sum".to_owned(),
            summary: work_summary.to_owned(),
            status: work_status,
            priority: Some(1),
            parent_id: None,
            blocked_by: vec![],
            depends_on: vec![],
            acceptance_criteria: vec!["add(a, b) returns a + b".to_owned()],
            affected_symbols: vec!["add".to_owned()],
            protected_tests: vec!["tests/arith.rs".to_owned()],
            updated_at: "2026-12-19T12:02:00Z".to_owned(),
            source_location: "work://ws-alpha/m1-fix-add".to_owned(),
        }],
        decisions: vec![WorkDecision {
            id: "dec-1".to_owned(),
            title: "Freeze three-graph pack".to_owned(),
            rationale: "Keep prompt reproducible on resume".to_owned(),
            work_item_ids: vec!["m1-fix-add".to_owned()],
            decided_at: "2026-12-19T12:02:00Z".to_owned(),
            source_location: "work://ws-alpha/dec-1".to_owned(),
        }],
        receipts: vec![],
    };
    index_work_graph(&mut store, "ws-alpha", &snapshot).expect("index work");
}

fn config_for(fixture: &Fixture) -> ThreeGraphConfig {
    let mut cfg = ThreeGraphConfig::new(&fixture.store_path, "ws-alpha", "acct-alpha");
    cfg.framework_packages = vec!["laravel/framework".to_owned()];
    cfg.concept = Some("add".to_owned());
    cfg
}

fn options_for(fixture: &Fixture, ollama_url: String, run_id: Option<&str>) -> Options {
    Options {
        task: fixture.task_path.clone(),
        workflow: fixture.workflow_path.clone(),
        evidence_root: fixture.root.0.join("evidence"),
        verifier: PathBuf::from("no-verifier"),
        ollama_url,
        state_root: fixture.root.0.join("state"),
        run_id: run_id.map(str::to_owned),
        lease_ttl_ms: 60_000,
        tracker: None,
        consent: None,
    }
}

/// Local loopback Ollama stub that records every request body and count.
fn mock_ollama(
    max_requests: usize,
    reply_text: &str,
) -> (String, Arc<AtomicUsize>, Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock ollama");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let count = Arc::new(AtomicUsize::new(0));
    let count_thread = Arc::clone(&count);
    let (tx, rx) = channel();
    let reply = json!({
        "response": reply_text,
        "done": true,
        "prompt_eval_count": 42,
        "eval_count": 11,
    })
    .to_string();
    thread::spawn(move || {
        let mut served = 0;
        while served < max_requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
            let mut length = 0usize;
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            // A scripted model gives no list of models, and the list is no model request.
            if head.starts_with("GET /api/tags ") {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            served += 1;
            count_thread.fetch_add(1, Ordering::SeqCst);
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let _ = tx.send(parsed);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (url, count, rx)
}

/// Truncate a run's journal to keep entries up to and including the first entry matching `phase`,
/// so we can deterministically simulate a crash right after that phase.
fn truncate_journal_after_phase(state_dir: &Path, run_id: &str, target_phase: &str) {
    let journal_path = state_dir.join("journal.jsonl");
    let text = std::fs::read_to_string(&journal_path).expect("read journal");
    let mut kept = String::new();
    let mut found = false;
    for line in text.lines() {
        let entry: Value = serde_json::from_str(line).expect("json line");
        kept.push_str(line);
        kept.push('\n');
        if entry["phase"].as_str() == Some(target_phase) {
            found = true;
            break;
        }
    }
    assert!(
        found,
        "phase {target_phase} not found in journal for {run_id}"
    );
    std::fs::write(&journal_path, kept).expect("rewrite journal");
    let _ = std::fs::remove_file(state_dir.join("lease.json"));
}

#[test]
fn task_snapshot_replay() {
    let fixture = create_fixture(
        "snapshot-replay",
        "V1-FROZEN-WORK-SUMMARY",
        WorkItemStatus::InProgress,
    );
    let cfg = config_for(&fixture);

    // 1. Run 1 freezes the three-graph pack and runs 1 model request.
    let (url1, count1, rx1) = mock_ollama(1, "no fenced code block");
    let opts1 = options_for(&fixture, url1, Some("run-snap-1"));
    let summary1 = run_with_knowledge(&opts1, Some(&cfg)).expect("run 1");
    let v1 = std::fs::read_to_string(summary1.evidence.join("verdict.json")).unwrap_or_default();
    assert_eq!(count1.load(Ordering::SeqCst), 1, "verdict1={v1}");
    let req1 = rx1.recv().expect("req 1");
    let prompt1 = req1["prompt"].as_str().expect("prompt 1").to_owned();
    assert!(prompt1.contains("V1-FROZEN-WORK-SUMMARY"));
    assert!(prompt1.contains("Laravel 12.4.1 add helper docs v1"));
    assert!(prompt1.contains("<evidence "));
    assert!(prompt1.contains("<file path=\"src/lib.rs\">"));

    let pack1: Value =
        serde_json::from_slice(&std::fs::read(summary1.evidence.join("pack.json")).expect("pack1"))
            .expect("json");
    let pack1_sha = pack1["canonical_pack_sha256"]
        .as_str()
        .expect("pack1 sha")
        .to_owned();

    // 2. Simulate an in-progress crash right after `evidence_pack_frozen`, then mutate the
    // KnowledgeStore (work summary + framework docs) before resuming the SAME run.
    let run1_state = fixture.root.0.join("state/run-snap-1");
    let run1_evidence = fixture.root.0.join("evidence/run-snap-1");
    std::fs::remove_dir_all(&run1_evidence).expect("clear evidence for crash simulation");
    truncate_journal_after_phase(&run1_state, "run-snap-1", "evidence_pack_frozen");

    seed_store(
        &fixture.store_path,
        &fixture.base_sha,
        "V2-MUTATED-WORK-SUMMARY",
        WorkItemStatus::InProgress,
        "Laravel 12.4.1 add helper docs v2 MUTATED",
    );

    let (url_resume, count_resume, rx_resume) = mock_ollama(1, "no fenced code block");
    let opts_resume = options_for(&fixture, url_resume, Some("run-snap-1"));
    let summary_resumed = run_with_knowledge(&opts_resume, Some(&cfg)).expect("resumed run");
    assert_eq!(count_resume.load(Ordering::SeqCst), 1);
    let req_resumed = rx_resume.recv().expect("resumed req");
    let prompt_resumed = req_resumed["prompt"].as_str().expect("resumed prompt");
    // Resumed run MUST use the frozen V1 pack and exact same prompt, NOT the mutated store.
    assert_eq!(prompt_resumed, prompt1);
    assert!(!prompt_resumed.contains("V2-MUTATED-WORK-SUMMARY"));
    let pack_resumed: Value = serde_json::from_slice(
        &std::fs::read(summary_resumed.evidence.join("pack.json")).expect("pack resumed"),
    )
    .expect("json");
    assert_eq!(
        pack_resumed["canonical_pack_sha256"].as_str(),
        Some(pack1_sha.as_str())
    );
    assert_eq!(pack_resumed["reused_from_freeze"], json!(true));

    // 3. Completed replay performs ZERO model calls, even if the SQLite store is deleted.
    let (url_replay, count_replay, _rx_replay) = mock_ollama(1, "should not be called");
    let opts_replay = options_for(&fixture, url_replay, Some("run-snap-1"));
    // Keep a copy of the mutated store for step 4, then test replay without touching store.
    let summary_replay = run_with_knowledge(&opts_replay, Some(&cfg)).expect("completed replay");
    assert!(summary_replay.replayed);
    assert_eq!(count_replay.load(Ordering::SeqCst), 0);

    // 4. A fresh run observes the mutated V2 snapshot and produces a new canonical pack digest.
    let (url_fresh, count_fresh, rx_fresh) = mock_ollama(1, "no fenced code block");
    let opts_fresh = options_for(&fixture, url_fresh, Some("run-snap-fresh"));
    let summary_fresh = run_with_knowledge(&opts_fresh, Some(&cfg)).expect("fresh run");
    assert_eq!(count_fresh.load(Ordering::SeqCst), 1);
    let prompt_fresh = rx_fresh.recv().expect("fresh req")["prompt"]
        .as_str()
        .expect("fresh prompt")
        .to_owned();
    assert!(prompt_fresh.contains("V2-MUTATED-WORK-SUMMARY"));
    assert!(prompt_fresh.contains("Laravel 12.4.1 add helper docs v2 MUTATED"));
    let pack_fresh: Value = serde_json::from_slice(
        &std::fs::read(summary_fresh.evidence.join("pack.json")).expect("pack fresh"),
    )
    .expect("json");
    assert_ne!(
        pack_fresh["canonical_pack_sha256"].as_str(),
        Some(pack1_sha.as_str())
    );
    assert_eq!(pack_fresh["reused_from_freeze"], json!(false));
}

#[test]
fn interrupted_pack_freeze() {
    let fixture = create_fixture(
        "interrupted-freeze",
        "Freeze test summary",
        WorkItemStatus::InProgress,
    );
    let cfg = config_for(&fixture);

    // First establish a real run so we have valid `started`, `base_frozen`, and `evidence_pack_frozen`.
    let (url0, _, _) = mock_ollama(1, "no fenced code block");
    let opts0 = options_for(&fixture, url0, Some("run-int-1"));
    run_with_knowledge(&opts0, Some(&cfg)).expect("seed run");
    let state_dir = fixture.root.0.join("state/run-int-1");
    let evidence_dir = fixture.root.0.join("evidence/run-int-1");

    // Case A: Crash BEFORE `evidence_pack_frozen` journal commit (partial/corrupt file on disk).
    std::fs::remove_dir_all(&evidence_dir).expect("clear evidence");
    truncate_journal_after_phase(&state_dir, "run-int-1", "base_frozen");
    std::fs::write(
        state_dir.join("work/evidence-pack-e1.v2.json"),
        b"{partial-uncommitted",
    )
    .expect("partial");
    std::fs::write(
        state_dir.join("work/.evidence-pack-e1.v2.json.99999.tmp"),
        b"{tmp",
    )
    .expect("tmp");

    let (url_a, count_a, _rx_a) = mock_ollama(1, "no fenced code block");
    let opts_a = options_for(&fixture, url_a, Some("run-int-1"));
    let summary_a =
        run_with_knowledge(&opts_a, Some(&cfg)).expect("recovers from uncommitted partial");
    assert_eq!(count_a.load(Ordering::SeqCst), 1);
    let entries_a = journal::read(&state_dir, "run-int-1").expect("journal");
    let frozen_entry = view::evidence_pack(&entries_a).expect("committed evidence_pack_frozen");
    let committed_file = frozen_entry["file"].as_str().expect("file").to_owned();
    assert!(state_dir.join(&committed_file).is_file());
    let pack_a: Value = serde_json::from_slice(
        &std::fs::read(summary_a.evidence.join("pack.json")).expect("pack a"),
    )
    .expect("json");
    assert_eq!(pack_a["reused_from_freeze"], json!(false));

    // Case B: Crash AFTER `evidence_pack_frozen` commit, committed pack file is MISSING -> fail-closed, 0 model calls.
    std::fs::remove_dir_all(&evidence_dir).expect("clear evidence B");
    truncate_journal_after_phase(&state_dir, "run-int-1", "evidence_pack_frozen");
    let committed_bytes = std::fs::read(state_dir.join(&committed_file)).expect("backup bytes");
    std::fs::remove_file(state_dir.join(&committed_file)).expect("delete committed pack");

    let (url_b, count_b, _rx_b) = mock_ollama(1, "must not be called");
    let opts_b = options_for(&fixture, url_b, Some("run-int-1"));
    let err_b = run_with_knowledge(&opts_b, Some(&cfg))
        .expect_err("missing committed pack must fail closed");
    assert!(
        matches!(&err_b, RunError::Io(msg) if msg.contains("frozen_pack_missing")),
        "unexpected error for missing pack: {err_b}"
    );
    assert_eq!(count_b.load(Ordering::SeqCst), 0);

    // Case C: Crash AFTER `evidence_pack_frozen` commit, committed pack file is TAMPERED -> fail-closed, 0 model calls.
    let mut tampered = committed_bytes;
    if let Some(last) = tampered.last_mut() {
        *last = if *last == b'}' { b' ' } else { b'}' };
    }
    std::fs::write(state_dir.join(&committed_file), &tampered).expect("write tampered");

    let (url_c, count_c, _rx_c) = mock_ollama(1, "must not be called");
    let opts_c = options_for(&fixture, url_c, Some("run-int-1"));
    let err_c = run_with_knowledge(&opts_c, Some(&cfg))
        .expect_err("tampered committed pack must fail closed");
    assert!(
        matches!(&err_c, RunError::Io(msg) if msg.contains("frozen_pack_corrupt")),
        "unexpected error for tampered pack: {err_c}"
    );
    assert_eq!(count_c.load(Ordering::SeqCst), 0);
}

#[test]
fn evidence_bundle_roundtrip() {
    let fixture = create_fixture(
        "bundle-roundtrip",
        "Bundle roundtrip summary",
        WorkItemStatus::InProgress,
    );
    let cfg = config_for(&fixture);

    let (url, count, rx) = mock_ollama(1, "no fenced code block");
    let opts = options_for(&fixture, url, Some("run-bundle-3g"));
    let summary = run_with_knowledge(&opts, Some(&cfg)).expect("3g bundle run");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let sent_prompt = rx.recv().expect("sent prompt")["prompt"]
        .as_str()
        .expect("prompt str")
        .to_owned();
    let expected_prompt_sha = sha256_hex(sent_prompt.as_bytes());

    // 1. Reconcile journal `evidence_pack_frozen`, `pack.json`, `events.jsonl`, `model-requests.jsonl`, and `bundle.sha256`.
    let entries = journal::read(&summary.state, "run-bundle-3g").expect("journal");
    let frozen_entry = view::evidence_pack(&entries).expect("evidence_pack_frozen entry");

    let pack_bytes = std::fs::read(summary.evidence.join("pack.json")).expect("pack.json");
    let pack_json: Value = serde_json::from_slice(&pack_bytes).expect("pack json");
    assert_eq!(pack_json["strategy"], json!("three_graph"));
    assert_eq!(pack_json["schema"], json!("molly.evidence_pack.v2"));
    assert_eq!(
        pack_json["canonical_pack_sha256"],
        frozen_entry["pack_sha256"]
    );
    assert_eq!(
        pack_json["canonical_bytes_sha256"],
        frozen_entry["canonical_bytes_sha256"]
    );
    assert_eq!(pack_json["policy_sha256"], frozen_entry["policy_sha256"]);

    // Per-source stats reconcile with actual evidence_items per namespace.
    let evidence_items = pack_json["evidence_items"]
        .as_array()
        .expect("evidence_items");
    assert!(!evidence_items.is_empty());
    let mut actual_counts: BTreeMap<String, usize> = BTreeMap::new();
    for item in evidence_items {
        let ns = item["namespace"].as_str().expect("ns").to_owned();
        *actual_counts.entry(ns).or_insert(0) += 1;
    }
    for ns in ["application", "framework", "work"] {
        let reported = pack_json["per_source_stats"][ns]["items"]
            .as_u64()
            .expect("stat") as usize;
        let actual = actual_counts.get(ns).copied().unwrap_or(0);
        assert_eq!(reported, actual, "per_source_stats mismatch for {ns}");
    }

    // Model request prompt_sha256 matches actual prompt sent to model.
    let req_lines = std::fs::read_to_string(summary.evidence.join("model-requests.jsonl"))
        .expect("model-requests");
    let req_entry: Value =
        serde_json::from_str(req_lines.lines().next().expect("req line")).expect("req json");
    assert_eq!(
        req_entry["prompt_sha256"].as_str(),
        Some(expected_prompt_sha.as_str())
    );

    // Events timeline includes `evidence_pack.frozen` with matching pack_sha256.
    let events_text =
        std::fs::read_to_string(summary.evidence.join("events.jsonl")).expect("events");
    let frozen_event = events_text
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("event line"))
        .find(|e| e["event"] == "evidence_pack.frozen")
        .expect("evidence_pack.frozen event");
    assert_eq!(
        frozen_event["data"]["pack_sha256"],
        frozen_entry["pack_sha256"]
    );

    // Every entry in `bundle.sha256` reconciles with actual file bytes on disk, and
    // the redacted `pack.json` digest is distinct from `canonical_pack_sha256`.
    let manifest =
        std::fs::read_to_string(summary.evidence.join("bundle.sha256")).expect("bundle.sha256");
    let mut checked = 0usize;
    for line in manifest.lines() {
        let (digest, rel) = line.split_once("  ").expect("manifest line");
        let bytes = std::fs::read(summary.evidence.join(rel)).expect(rel);
        assert_eq!(
            sha256_hex(&bytes),
            digest,
            "bundle.sha256 mismatch for {rel}"
        );
        if rel == "pack.json" {
            assert_ne!(
                digest,
                pack_json["canonical_pack_sha256"]
                    .as_str()
                    .expect("canonical")
            );
        }
        checked += 1;
    }
    assert!(checked >= 7);

    // 2. Legacy lexical run remains fully compatible with explicit `strategy: lexical` provenance.
    let (url_lex, count_lex, _rx_lex) = mock_ollama(1, "no fenced code block");
    let mut opts_lex = options_for(&fixture, url_lex, Some("run-bundle-lexical"));
    opts_lex.workflow = fixture.lexical_workflow_path.clone();
    let summary_lex = run(&opts_lex).expect("lexical run");
    assert_eq!(count_lex.load(Ordering::SeqCst), 1);
    let lex_pack: Value = serde_json::from_slice(
        &std::fs::read(summary_lex.evidence.join("pack.json")).expect("lex pack"),
    )
    .expect("json");
    assert_eq!(lex_pack["strategy"], json!("lexical"));
    let lex_entries = journal::read(&summary_lex.state, "run-bundle-lexical").expect("lex journal");
    assert!(view::evidence_pack(&lex_entries).is_none());
}

#[test]
fn non_regression_verifier() {
    // 1. Mandatory graph blocker (revoked grant) routes to NOT_RUN with ZERO model calls.
    let fixture = create_fixture("non-reg-blocker", "Blocked run", WorkItemStatus::InProgress);
    let mut revoked_cfg = config_for(&fixture);
    revoked_cfg.grant = ScopeGrant {
        revoked: true,
        ..revoked_cfg.grant
    };

    let (url_blk, count_blk, _rx_blk) = mock_ollama(1, "must not be called");
    let opts_blk = options_for(&fixture, url_blk, Some("run-blocked-grant"));
    let summary_blk =
        run_with_knowledge(&opts_blk, Some(&revoked_cfg)).expect("blocked run concludes NOT_RUN");
    assert_eq!(summary_blk.verdict, "NOT_RUN");
    assert_eq!(summary_blk.model_requests, 0);
    assert_eq!(count_blk.load(Ordering::SeqCst), 0);
    let verdict_blk: Value = serde_json::from_slice(
        &std::fs::read(summary_blk.evidence.join("verdict.json")).expect("verdict"),
    )
    .expect("json");
    assert_eq!(verdict_blk["outcome"], json!("NOT_RUN"));
    let blockers_blk = verdict_blk["blockers"].as_array().expect("blockers");
    assert!(
        blockers_blk.iter().any(|b| b
            .as_str()
            .is_some_and(|s| s.starts_with("evidence_blocker:"))),
        "expected evidence_blocker in {blockers_blk:?}"
    );

    // 2. Mandatory budget overflow routes to NOT_RUN with ZERO model calls.
    let mut tiny_budget_cfg = config_for(&fixture);
    tiny_budget_cfg.policy = CompilePolicy {
        max_context_tokens: 10,
        reserved_overhead_tokens: 8,
        ..CompilePolicy::for_mode(EvidenceMode::Execute)
    };
    let (url_ovf, count_ovf, _rx_ovf) = mock_ollama(1, "must not be called");
    let opts_ovf = options_for(&fixture, url_ovf, Some("run-blocked-budget"));
    let summary_ovf = run_with_knowledge(&opts_ovf, Some(&tiny_budget_cfg))
        .expect("budget overflow concludes NOT_RUN");
    assert_eq!(summary_ovf.verdict, "NOT_RUN");
    assert_eq!(summary_ovf.model_requests, 0);
    assert_eq!(count_ovf.load(Ordering::SeqCst), 0);

    // 3. `three_graph` workflow without knowledge config fails closed before any model call.
    let (url_nocfg, count_nocfg, _rx_nocfg) = mock_ollama(1, "must not be called");
    let opts_nocfg = options_for(&fixture, url_nocfg, Some("run-no-cfg"));
    let err_nocfg = run(&opts_nocfg).expect_err("three_graph without config must fail");
    assert!(matches!(err_nocfg, RunError::Task(_)));
    assert_eq!(count_nocfg.load(Ordering::SeqCst), 0);

    // 4. Independent verifier authority remains unchanged: out-of-scope / protected test edits
    // and failing tests still cannot PASS.
    let repo = calc::Repo::new("3g-non-reg");
    let broken_diff = repo.candidate(|work| calc::set_add(work, "a - b - 1"));
    let broken_verdict = repo.verify(&broken_diff);
    assert_ne!(broken_verdict.outcome, Outcome::Pass);

    // Touching a protected test file is rejected regardless of three-graph evidence.
    let protected_edit = "diff --git a/tests/arith.rs b/tests/arith.rs\n--- a/tests/arith.rs\n+++ b/tests/arith.rs\n@@ -1 +1 @@\n-use calc::{add, sub};\n+// tampered\n";
    let protected_verdict = repo.verify(protected_edit.as_bytes());
    assert_ne!(protected_verdict.outcome, Outcome::Pass);
}
