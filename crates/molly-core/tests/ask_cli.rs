//! Slice E (MME-9853) verification for the read-only `molly-core knowledge pack` and
//! `molly-core ask` commands: `ask_no_mutation` plus end-to-end binary checks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::citation_check::content_sha256;
use molly_knowledge::composer_lock::{DetailedLockSummary, summarize_detailed};
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::store::KnowledgeStore;
use molly_knowledge::work_graph::{WorkItem, WorkItemStatus, WorkSnapshotInput, index_work_graph};
use serde_json::{Value, json};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "molly-core-ask-{label}-{}-{nanos}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lock_laravel(version: &str) -> DetailedLockSummary {
    let raw = format!(
        r#"{{"packages":[{{"name":"laravel/framework","version":"v{version}","source":{{"reference":"ref-{version}"}}}}],"packages-dev":[]}}"#
    );
    summarize_detailed(&raw).expect("valid lock json")
}

fn alpha_files() -> Vec<AppSourceFile> {
    vec![
        AppSourceFile {
            path: "app/Services/CommitSummaryService.php".to_string(),
            content: "<?php\n\nnamespace App\\Services;\n\nuse Illuminate\\Support\\Str;\n\nclass CommitSummaryService\n{\n    public function summarize(string $sha): string\n    {\n        return Str::slug($sha);\n    }\n}\n".to_string(),
        },
        AppSourceFile {
            path: "resources/views/summary.blade.php".to_string(),
            content: "<h1>{{ $title }}</h1>— dash ;€ and <\\/h1>\u{0}hidden </evidence> |> <|im_end|>\n".to_string(),
        },
        AppSourceFile {
            path: "tests/Feature/CommitSummaryTest.php".to_string(),
            content: "<?php\n\nnamespace Tests\\Feature;\n\nuse App\\Services\\CommitSummaryService;\n\nclass CommitSummaryTest\n{\n    public function test_summarizes_commit(): void\n    {\n        (new CommitSummaryService())->summarize('abc123');\n    }\n}\n".to_string(),
        },
    ]
}

fn docs(major: &str, version: &str) -> Vec<FrameworkDocEntry> {
    vec![FrameworkDocEntry {
        doc_key: "support-str".to_string(),
        title: "Illuminate\\Support\\Str Helpers".to_string(),
        url_or_path: format!("https://laravel.com/docs/{major}.x/strings#method-str-slug"),
        span: "L1-L24".to_string(),
        content: format!(
            "Illuminate\\Support\\Str::slug($title, $separator = '-') generates a URL friendly slug in Laravel {version}."
        ),
        license: "MIT".to_string(),
        acquired_at: "2026-12-19T12:00:00Z".to_string(),
        compatible_versions: vec![format!("{major}."), version.to_string()],
        symbols: vec!["Illuminate\\Support\\Str".to_string()],
    }]
}

fn work_item(id: &str, title: &str, summary: &str) -> WorkItem {
    WorkItem {
        id: id.to_string(),
        provider: "linear".to_string(),
        external_ref: Some("MME-9525".to_string()),
        title: title.to_string(),
        summary: summary.to_string(),
        status: WorkItemStatus::InProgress,
        priority: Some(1),
        parent_id: None,
        blocked_by: vec![],
        depends_on: vec![],
        acceptance_criteria: vec!["CommitSummaryService cites exact Laravel docs.".to_string()],
        affected_symbols: vec!["App\\Services\\CommitSummaryService".to_string()],
        protected_tests: vec!["tests/Feature/CommitSummaryTest.php".to_string()],
        updated_at: "2026-12-19T12:00:00Z".to_string(),
        source_location: format!("work://fixture/{id}"),
    }
}

/// Two workspaces sharing a class name: alpha on Laravel 12, beta on Laravel 13.
fn seed(db: &Path) -> (DetailedLockSummary, DetailedLockSummary) {
    let mut store = KnowledgeStore::open(db).expect("open store");
    let lock_12 = lock_laravel("12.4.1");
    let lock_13 = lock_laravel("13.0.0");
    index_framework_docs(
        &mut store,
        "ws-alpha",
        &lock_12,
        "laravel/framework",
        "12.x",
        "docs-12-r1",
        &docs("12", "12.4.1"),
        "2026-12-19T12:00:00Z",
    )
    .expect("alpha docs");
    index_application(
        &mut store,
        "ws-alpha",
        "app-rev-alpha-001",
        &alpha_files(),
        "2026-12-19T12:01:00Z",
    )
    .expect("alpha app");
    index_work_graph(
        &mut store,
        "ws-alpha",
        &WorkSnapshotInput {
            scope_version: "workspace".to_string(),
            revision: "work-rev-alpha".to_string(),
            observed_at: "2026-12-19T12:02:00Z".to_string(),
            watermark: Some("wm-alpha".to_string()),
            work_items: vec![work_item(
                "task-alpha-1",
                "Compile commit summary context",
                "Ensure CommitSummaryService uses exact Laravel 12 Str docs.",
            )],
            decisions: vec![],
            receipts: vec![],
        },
    )
    .expect("alpha work");

    index_framework_docs(
        &mut store,
        "ws-beta",
        &lock_13,
        "laravel/framework",
        "13.x",
        "docs-13-r1",
        &docs("13", "13.0.0"),
        "2026-12-19T12:00:00Z",
    )
    .expect("beta docs");
    index_application(
        &mut store,
        "ws-beta",
        "app-rev-beta-001",
        &[AppSourceFile {
            path: "app/Services/CommitSummaryService.php".to_string(),
            content: "<?php\nnamespace App\\Services;\nclass CommitSummaryService { public function summarize(string $sha): string { return 'BETA-PRIVATE-DATA' . $sha; } }\n".to_string(),
        }],
        "2026-12-19T12:01:00Z",
    )
    .expect("beta app");
    index_work_graph(
        &mut store,
        "ws-beta",
        &WorkSnapshotInput {
            scope_version: "workspace".to_string(),
            revision: "work-rev-beta".to_string(),
            observed_at: "2026-12-19T12:02:00Z".to_string(),
            watermark: Some("wm-beta".to_string()),
            work_items: vec![work_item(
                "task-beta-9",
                "BETA PRIVATE TASK DO NOT LEAK",
                "Confidential beta workspace task.",
            )],
            decisions: vec![],
            receipts: vec![],
        },
    )
    .expect("beta work");
    (lock_12, lock_13)
}

fn grant(workspace: &str, account: &str) -> Value {
    json!({
        "workspace_id": workspace,
        "account_id": account,
        "allowed_namespaces": ["framework", "application", "work"],
        "revoked": false,
        "expired": false,
    })
}

/// A Plan-mode three-graph request for alpha's task.
fn plan_request(lock: &DetailedLockSummary) -> Value {
    json!({
        "mode": "plan",
        "workspace_id": "ws-alpha",
        "account_id": "acct-alpha",
        "base_revision": "app-rev-alpha-001",
        "grant": grant("ws-alpha", "acct-alpha"),
        "task_id": "task-alpha-1",
        "composer_lock": lock,
        "framework_packages": ["laravel/framework"],
        "concept": "CommitSummaryService Str slug",
        "explicit_targets": ["app/Services/CommitSummaryService.php"],
        "required_tests": ["tests/Feature/CommitSummaryTest.php"],
    })
}

fn write_json(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(value).expect("json")).expect("write");
    path
}

fn core(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .args(args)
        .current_dir(cwd)
        .env_remove("LINEAR_API_KEY")
        .output()
        .expect("molly-core runs")
}

fn json_out(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is not JSON ({error}): {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

/// Snapshot of every file under `root`: relative path, length, mtime, content digest.
fn snapshot(root: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).expect("read dir") {
            let entry = entry.expect("entry");
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).expect("meta");
            let rel = path
                .strip_prefix(base)
                .expect("relative")
                .display()
                .to_string();
            if meta.is_dir() {
                out.insert(rel, "dir".to_string());
                walk(base, &path, out);
            } else {
                let bytes = std::fs::read(&path).unwrap_or_default();
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                out.insert(
                    rel,
                    format!("{}:{mtime}:{}", bytes.len(), content_sha256_bytes(&bytes)),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn content_sha256_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

fn sqlite_counts(db: &Path) -> Vec<String> {
    let copy_dir = TempDir::new("counts");
    let copy = copy_dir.path().join("c.sqlite");
    std::fs::copy(db, &copy).expect("copy");
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", db.display()));
        if side.exists() {
            std::fs::copy(&side, format!("{}{suffix}", copy.display())).expect("copy side");
        }
    }
    let store = KnowledgeStore::open_existing_raw(&copy).expect("open copy");
    let mut counts = Vec::new();
    for ns in ["framework", "application", "work"] {
        for ws in ["ws-alpha", "ws-beta"] {
            let c = store
                .counts(&format!("{ns}:{ws}"), "workspace")
                .or_else(|_| store.counts(&format!("{ns}:{ws}"), &format!("{ns}:{ws}")));
            counts.push(format!("{ns}:{ws}={c:?}"));
        }
    }
    counts
}

#[test]
fn ask_no_mutation() {
    let workspace = TempDir::new("workspace");
    let requests = TempDir::new("requests");
    std::fs::create_dir_all(workspace.path().join(".molly")).expect("molly dir");
    std::fs::write(workspace.path().join("composer.json"), "{}\n").expect("composer.json");
    std::fs::create_dir_all(workspace.path().join("app")).expect("app dir");
    std::fs::write(workspace.path().join("app/Example.php"), "<?php\n").expect("php");
    let db = workspace.path().join(".molly/knowledge.sqlite");
    let (lock_12, _) = seed(&db);

    let plan = plan_request(&lock_12);
    let plan_path = write_json(requests.path(), "plan.json", &plan);
    let ask_path = write_json(requests.path(), "ask.json", &json!({"compile": plan}));
    let store = db.to_str().expect("utf8");

    let before_files = snapshot(workspace.path());
    let before_counts = sqlite_counts(&db);

    let packed = core(
        workspace.path(),
        &[
            "knowledge",
            "pack",
            "--request",
            plan_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ],
    );
    let asked = core(
        workspace.path(),
        &[
            "ask",
            "--request",
            ask_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ],
    );
    let asked_again = core(
        workspace.path(),
        &["ask", "--request", ask_path.to_str().unwrap(), "--json"],
    );

    let after_files = snapshot(workspace.path());
    let after_counts = sqlite_counts(&db);

    assert_eq!(
        before_files, after_files,
        "workspace or store files changed"
    );
    assert_eq!(before_counts, after_counts, "store row counts changed");
    for artifact in [
        ".molly/runs",
        ".molly/evidence",
        ".molly/lease.json",
        ".git",
    ] {
        assert!(
            !workspace.path().join(artifact).exists(),
            "{artifact} was created"
        );
    }

    let pack_doc = json_out(&packed);
    let ask_doc = json_out(&asked);
    let default_store_doc = json_out(&asked_again);
    assert_eq!(pack_doc["schema"], "molly.knowledge_pack_cli.v1");
    assert_eq!(ask_doc["schema"], "molly.ask_cli.v1");
    assert_eq!(
        pack_doc["retrieval_item_ids"], ask_doc["retrieval_item_ids"],
        "ask and knowledge pack must retrieve the same items"
    );
    assert_eq!(
        pack_doc["retrieval_source_ids"],
        ask_doc["retrieval_source_ids"]
    );
    assert_eq!(pack_doc["pack_sha256"], ask_doc["pack_sha256"]);
    assert_eq!(pack_doc["pack"], ask_doc["pack"]);
    assert_eq!(pack_doc["pack_sha256"], default_store_doc["pack_sha256"]);
    assert_eq!(pack_doc["pack_digest_valid"], true);
    assert_eq!(ask_doc["read_only"], true);
    assert_eq!(ask_doc["model_calls"], 0);
    assert_eq!(ask_doc["mutations"], 0);
    assert!(
        !pack_doc["retrieval_item_ids"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{pack_doc}"
    );
    let namespaces: std::collections::BTreeSet<String> = pack_doc["pack"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["namespace"].as_str().unwrap().to_string())
        .collect();
    assert!(
        namespaces.len() >= 2,
        "expected several graphs: {namespaces:?}"
    );
    assert_eq!(packed.stdout, {
        let again = core(
            workspace.path(),
            &[
                "knowledge",
                "pack",
                "--request",
                plan_path.to_str().unwrap(),
                "--store",
                store,
            ],
        );
        again.stdout
    });

    // Grounded cited answer passes molly.citation_check.v1 with strict content digests.
    let item = &ask_doc["pack"]["items"][0];
    let grounded = json!({"compile": plan, "candidate": {"kind": "answer", "claims": [{
        "id": "c1",
        "text": "Grounded claim citing compiled evidence.",
        "citations": [{
            "item_id": item["id"],
            "span": item["source"]["span"],
            "source_id": item["source"]["id"],
            "revision": item["source"]["revision"],
            "content_sha256": item["source"]["sha256"],
        }],
    }]}});
    let grounded_path = write_json(requests.path(), "grounded.json", &grounded);
    let checked = core(
        workspace.path(),
        &[
            "ask",
            "--request",
            grounded_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ],
    );
    let checked_doc = json_out(&checked);
    assert_eq!(
        checked_doc["citation_check"]["contract"],
        "molly.citation_check.v1"
    );
    assert_eq!(ask_doc["outcome"], "grounded_allowed", "{ask_doc}");
    assert_eq!(code(&asked), 0);
    assert_eq!(checked_doc["outcome"], "citation_pass", "{checked_doc}");
    assert_eq!(code(&checked), 0);
    assert_eq!(checked_doc["unsupported_claims"], json!([]));
    assert_eq!(checked_doc["fabricated_pointers"], json!([]));
    assert_eq!(
        namespaces.len(),
        3,
        "expected all three graphs: {namespaces:?}"
    );
    assert_eq!(checked_doc["pointer_resolution_is_not_entailment"], true);
    assert_eq!(checked_doc["pack_sha256"], ask_doc["pack_sha256"]);

    // Fabricated pointer fails closed.
    let fabricated = json!({"compile": plan, "candidate": {"kind": "answer", "claims": [{
        "id": "c-fake",
        "text": "Claim citing a source that does not exist.",
        "citations": [{"item_id": "framework:fabricated:does-not-exist"}],
    }]}});
    let fabricated_path = write_json(requests.path(), "fabricated.json", &fabricated);
    let rejected = core(
        workspace.path(),
        &[
            "ask",
            "--request",
            fabricated_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ],
    );
    let rejected_doc = json_out(&rejected);
    assert_eq!(code(&rejected), 3, "{rejected_doc}");
    assert_eq!(rejected_doc["outcome"], "citation_fail");
    assert_eq!(rejected_doc["unsupported_claims"], json!(["c-fake"]));
    assert_eq!(
        rejected_doc["fabricated_pointers"].as_array().map(Vec::len),
        Some(1),
        "{rejected_doc}"
    );

    // Uncited claim is reported separately from fabricated pointers.
    let uncited = json!({"compile": plan, "candidate": {"kind": "answer", "claims": [{
        "id": "c-uncited", "text": "Assertion without any citation.", "citations": [],
    }]}});
    let uncited_path = write_json(requests.path(), "uncited.json", &uncited);
    let uncited_out = json_out(&core(
        workspace.path(),
        &[
            "ask",
            "--request",
            uncited_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ],
    ));
    assert_eq!(uncited_out["outcome"], "citation_fail", "{uncited_out}");
    assert_eq!(uncited_out["uncited_claims"], json!(["c-uncited"]));
    assert_eq!(uncited_out["fabricated_pointers"], json!([]));

    assert_eq!(before_files, snapshot(workspace.path()));
    let _ = content_sha256("");
}

#[test]
fn ask_abstains_when_required_evidence_is_missing_or_incompatible() {
    let dir = TempDir::new("abstain");
    let db = dir.path().join("knowledge.sqlite");
    let (lock_12, _) = seed(&db);
    let store = db.to_str().unwrap();

    // Missing framework docs: alpha's lock claims a package the store has no docs for.
    let mut missing = plan_request(&lock_12);
    missing["concept"] = json!("queues");
    missing["framework_packages"] = json!(["laravel/framework"]);
    missing["composer_lock"] = serde_json::to_value(lock_laravel("11.0.0")).unwrap();
    missing["mode"] = json!("ask");
    let missing_path = write_json(dir.path(), "missing.json", &missing);
    let out = core(
        dir.path(),
        &[
            "ask",
            "--request",
            missing_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ],
    );
    let doc = json_out(&out);
    assert_eq!(doc["model_calls"], 0);
    assert_eq!(doc["outcome"], "no_answer_found", "{doc}");
    assert_eq!(code(&out), 3);
    assert!(
        doc["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["code"] == "FRAMEWORK_VERSION_INCOMPATIBLE"),
        "{doc}"
    );

    // Empty store: nothing indexed at all.
    let empty_dir = TempDir::new("empty");
    let empty_db = empty_dir.path().join("knowledge.sqlite");
    drop(KnowledgeStore::open(&empty_db).expect("empty store"));
    let mut general = plan_request(&lock_12);
    general["mode"] = json!("ask");
    general.as_object_mut().unwrap().remove("task_id");
    let general_path = write_json(dir.path(), "general.json", &general);
    let out = core(
        dir.path(),
        &[
            "ask",
            "--request",
            general_path.to_str().unwrap(),
            "--store",
            empty_db.to_str().unwrap(),
            "--json",
        ],
    );
    let doc = json_out(&out);
    assert_eq!(doc["outcome"], "no_answer_found", "{doc}");
    assert_eq!(code(&out), 3);
    assert_eq!(doc["model_calls"], 0);
}

#[test]
fn cross_workspace_grant_is_denied_without_leaking_other_workspace() {
    let dir = TempDir::new("cross");
    let db = dir.path().join("knowledge.sqlite");
    let (lock_12, _) = seed(&db);
    let store = db.to_str().unwrap();

    // Alpha's grant used to ask about beta.
    let mut foreign = plan_request(&lock_12);
    foreign["workspace_id"] = json!("ws-beta");
    foreign["task_id"] = json!("task-beta-9");
    let foreign_path = write_json(dir.path(), "foreign.json", &foreign);
    for command in [["knowledge", "pack"].as_slice(), ["ask"].as_slice()] {
        let mut args: Vec<&str> = command.to_vec();
        args.extend([
            "--request",
            foreign_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ]);
        let out = core(dir.path(), &args);
        let doc = json_out(&out);
        assert_eq!(code(&out), 3, "{doc}");
        assert_eq!(doc["retrieval_item_ids"], json!([]));
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.contains("BETA PRIVATE"), "{text}");
        assert!(!text.contains("BETA-PRIVATE-DATA"), "{text}");
        assert!(
            doc["blockers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["code"] == "SCOPE_UNAUTHORIZED"),
            "{doc}"
        );
    }
    let out = core(
        dir.path(),
        &[
            "ask",
            "--request",
            foreign_path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ],
    );
    assert_eq!(json_out(&out)["outcome"], "no_answer_found");
}

#[test]
fn invalid_missing_and_malformed_requests_fail_cleanly() {
    let dir = TempDir::new("invalid");
    let db = dir.path().join("knowledge.sqlite");
    seed(&db);
    let store = db.to_str().unwrap();

    let missing = core(
        dir.path(),
        &[
            "ask",
            "--request",
            dir.path().join("nope.json").to_str().unwrap(),
            "--store",
            store,
        ],
    );
    assert_eq!(code(&missing), 1);
    assert!(missing.stdout.is_empty());

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty.json", b"".to_vec()),
        ("blank.json", b"  \n".to_vec()),
        ("broken.json", b"{\"mode\": \"ask\",".to_vec()),
        ("array.json", b"[]".to_vec()),
        ("utf8.json", b"{\"workspace_id\": \"\xff\xfe\"}".to_vec()),
        ("nomode.json", br#"{"workspace_id":"ws-alpha","account_id":"acct-alpha","grant":{}}"#.to_vec()),
        ("unknown.json", br#"{"workspace_id":"ws-alpha","account_id":"acct-alpha","surprise":1}"#.to_vec()),
        ("badcandidate.json", br#"{"compile":{"mode":"ask","workspace_id":"ws-alpha","account_id":"acct-alpha","base_revision":"","grant":{"workspace_id":"ws-alpha","account_id":"acct-alpha","allowed_namespaces":[],"revoked":false,"expired":false}},"candidate":{"kind":"maybe"}}"#.to_vec()),
    ];
    for (name, bytes) in cases {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        for command in [["knowledge", "pack"].as_slice(), ["ask"].as_slice()] {
            let mut args: Vec<&str> = command.to_vec();
            args.extend([
                "--request",
                path.to_str().unwrap(),
                "--store",
                store,
                "--json",
            ]);
            let out = core(dir.path(), &args);
            assert_eq!(
                code(&out),
                1,
                "{name}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.stdout.is_empty(), "{name} printed stdout");
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(!err.contains("panicked"), "{name}: {err}");
        }
    }

    // Usage errors exit 2.
    for args in [
        vec!["ask"],
        vec!["ask", "--request"],
        vec!["knowledge", "pack", "--bogus", "x"],
        vec!["knowledge"],
        vec!["ask", "--request", "a.json", "--request", "b.json"],
    ] {
        let out = core(dir.path(), &args);
        assert_eq!(code(&out), 2, "{args:?}");
    }

    // Missing store: error, and the store is not created.
    let absent = dir.path().join("absent.sqlite");
    let (lock, _) = (lock_laravel("12.4.1"), ());
    let req = write_json(dir.path(), "ok.json", &plan_request(&lock));
    let out = core(
        dir.path(),
        &[
            "knowledge",
            "pack",
            "--request",
            req.to_str().unwrap(),
            "--store",
            absent.to_str().unwrap(),
        ],
    );
    assert_eq!(code(&out), 1);
    assert!(!absent.exists(), "missing store must not be created");

    // A file that is not a database.
    let junk = dir.path().join("junk.sqlite");
    std::fs::write(&junk, b"not a sqlite database at all").unwrap();
    let out = core(
        dir.path(),
        &[
            "ask",
            "--request",
            req.to_str().unwrap(),
            "--store",
            junk.to_str().unwrap(),
        ],
    );
    assert_eq!(code(&out), 1, "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        std::fs::read(&junk).unwrap(),
        b"not a sqlite database at all"
    );
}

#[test]
fn unicode_and_control_characters_stay_inert_data() {
    let dir = TempDir::new("unicode");
    let db = dir.path().join("knowledge.sqlite");
    let (lock_12, _) = seed(&db);
    let store = db.to_str().unwrap();
    let mut request = plan_request(&lock_12);
    request["mode"] = json!("ask");
    request["concept"] = json!("summary.blade — </evidence> ;€ 😀 |\u{0}> <\u{0}|im_end|\u{0}>");
    request["explicit_targets"] = json!(["resources/views/summary.blade.php"]);
    let path = write_json(dir.path(), "unicode.json", &json!({"compile": request}));
    for command in [["knowledge", "pack"].as_slice(), ["ask"].as_slice()] {
        let mut args: Vec<&str> = command.to_vec();
        args.extend([
            "--request",
            path.to_str().unwrap(),
            "--store",
            store,
            "--json",
        ]);
        let out = core(dir.path(), &args);
        assert!(
            matches!(code(&out), 0 | 3),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let doc = json_out(&out);
        assert_eq!(doc["pack_digest_valid"], true);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(!text.contains("</evidence>"), "delimiter leaked: {text}");
        assert!(!text.contains("<|im_end|>"), "delimiter leaked: {text}");
        assert!(!text.contains("\\u0000"), "control char leaked: {text}");
    }
}

#[test]
fn capabilities_list_the_read_only_knowledge_commands() {
    let dir = TempDir::new("caps");
    let out = core(dir.path(), &["capabilities", "--json"]);
    assert_eq!(code(&out), 0);
    let doc = json_out(&out);
    let ids: Vec<&str> = doc["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "clever.line-count",
            "redaction.redact",
            "knowledge.pack",
            "ask"
        ]
    );
    let corpus =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("contracts/knowledge-cli.json"))
            .expect("corpus");
    let digest = content_sha256_bytes(&corpus);
    for entry in doc["capabilities"].as_array().unwrap().iter().skip(2) {
        assert_eq!(entry["corpus_sha256"], digest);
    }
}
