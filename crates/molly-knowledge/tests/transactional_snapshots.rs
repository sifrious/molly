//! MME-9513: transactionally consistent reads, file snapshots, mixed-generation refusal and
//! full provenance on every node and edge.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use molly_knowledge::app_index::{APP_SCOPE_VERSION, AppSourceFile, index_application};
use molly_knowledge::compiler::{
    CompilePolicy, CompileRequest, GenerationPin, ScopeGrant, compile_evidence,
};
use molly_knowledge::composer_lock::{DetailedLockSummary, summarize_detailed};
use molly_knowledge::evidence::EvidenceMode;
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::graph_snapshot::GraphSnapshot;
use molly_knowledge::namespaces::{GraphNamespace, SourceStatus};
use molly_knowledge::record_ids::{node_id, source_id};
use molly_knowledge::store::{KnowledgeStore, StoreError};
use molly_knowledge::work_graph::{WorkItem, WorkItemStatus, WorkSnapshotInput, index_work_graph};
use serde_json::{Value, json};

const WORKSPACE: &str = "ws-9513";
const APP_REVISION: &str = "app-rev-9513";

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("molly-9513-{label}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn lock_laravel() -> DetailedLockSummary {
    summarize_detailed(
        r#"{"packages":[{"name":"laravel/framework","version":"v12.4.1","source":{"reference":"ref-12.4.1"}}],"packages-dev":[]}"#,
    )
    .expect("lock")
}

fn app_files(generation: usize) -> Vec<AppSourceFile> {
    vec![
        AppSourceFile {
            path: "app/Services/CommitSummaryService.php".to_string(),
            content: format!(
                "<?php\n\nnamespace App\\Services;\n\nuse Illuminate\\Support\\Str;\n\nclass CommitSummaryService\n{{\n    // generation {generation}\n    public function summarize(string $sha): string\n    {{\n        return Str::slug($sha);\n    }}\n}}\n"
            ),
        },
        AppSourceFile {
            path: "tests/Feature/CommitSummaryTest.php".to_string(),
            content: "<?php\n\nnamespace Tests\\Feature;\n\nuse App\\Services\\CommitSummaryService;\n\nclass CommitSummaryTest\n{\n    public function test_it(): void\n    {\n        (new CommitSummaryService())->summarize('abc');\n    }\n}\n".to_string(),
        },
    ]
}

fn docs() -> Vec<FrameworkDocEntry> {
    vec![FrameworkDocEntry {
        doc_key: "support-str".to_string(),
        title: "Illuminate\\Support\\Str Helpers".to_string(),
        url_or_path: "https://laravel.com/docs/12.x/strings#method-str-slug".to_string(),
        span: "L1-L24".to_string(),
        content: "Illuminate\\Support\\Str::slug($title) generates a URL friendly slug."
            .to_string(),
        license: "MIT".to_string(),
        acquired_at: "2026-12-19T12:00:00Z".to_string(),
        compatible_versions: vec!["12.".to_string(), "12.4.1".to_string()],
        symbols: vec!["Illuminate\\Support\\Str".to_string()],
    }]
}

fn work_input() -> WorkSnapshotInput {
    WorkSnapshotInput {
        scope_version: "workspace".to_string(),
        revision: "work-rev-1".to_string(),
        observed_at: "2026-12-19T12:02:00Z".to_string(),
        watermark: Some("wm-1".to_string()),
        work_items: vec![WorkItem {
            id: "task-1".to_string(),
            provider: "linear".to_string(),
            external_ref: Some("MME-9513".to_string()),
            title: "Transactional snapshots".to_string(),
            summary: "Pin one generation per read.".to_string(),
            status: WorkItemStatus::InProgress,
            priority: Some(1),
            parent_id: None,
            blocked_by: vec![],
            depends_on: vec![],
            acceptance_criteria: vec!["One generation per pack.".to_string()],
            affected_symbols: vec!["App\\Services\\CommitSummaryService".to_string()],
            protected_tests: vec![],
            updated_at: "2026-12-19T11:00:00Z".to_string(),
            source_location: "work://ws-9513/task-1".to_string(),
        }],
        decisions: vec![],
        receipts: vec![],
    }
}

fn seed(store: &mut KnowledgeStore) {
    index_framework_docs(
        store,
        WORKSPACE,
        &lock_laravel(),
        "laravel/framework",
        "12.x",
        "laravel-docs-12.4.1-r1",
        &docs(),
        "2026-12-19T12:00:00Z",
    )
    .expect("framework docs");
    index_application(
        store,
        WORKSPACE,
        APP_REVISION,
        &app_files(0),
        "2026-12-19T12:01:00Z",
    )
    .expect("application");
    index_work_graph(store, WORKSPACE, &work_input()).expect("work");
}

fn compile_request() -> CompileRequest {
    CompileRequest {
        mode: EvidenceMode::Ask,
        workspace_id: WORKSPACE.to_string(),
        account_id: "acct-1".to_string(),
        base_revision: APP_REVISION.to_string(),
        grant: ScopeGrant::active_all(WORKSPACE, "acct-1"),
        task_id: None,
        work_scope_version: Some("workspace".to_string()),
        expected_work_revision: None,
        expected_work_watermark: None,
        composer_lock: Some(lock_laravel()),
        framework_packages: vec!["laravel/framework".to_string()],
        concept: "CommitSummaryService".to_string(),
        explicit_targets: vec!["App\\Services\\CommitSummaryService".to_string()],
        explicit_references: vec![],
        required_tests: vec![],
        include_application: None,
        include_work: None,
    }
}

// ---------------------------------------------------------------------------------------------
// Consistent read seam
// ---------------------------------------------------------------------------------------------

#[test]
fn with_consistent_read_nests_without_transaction_errors() {
    let dir = temp_dir("nest");
    let db = dir.join("knowledge.sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");
    seed(&mut store);

    let result: Result<usize, StoreError> = store.with_consistent_read(|outer| {
        outer.with_consistent_read(|inner| {
            inner.with_consistent_read(|innermost| {
                let manifests = innermost.list_manifests(WORKSPACE)?;
                Ok(manifests.len())
            })
        })
    });
    assert_eq!(result.expect("nested reads"), 3);

    // The transaction ended: a write must work again on the same connection.
    index_application(
        &mut store,
        WORKSPACE,
        APP_REVISION,
        &app_files(1),
        "2026-12-19T12:05:00Z",
    )
    .expect("write after consistent read");

    // An error from the closure still ends the transaction.
    let failed: Result<(), StoreError> =
        store.with_consistent_read(|_| Err(StoreError::from("boom".to_string())));
    assert_eq!(failed.unwrap_err().message, "boom");
    index_application(
        &mut store,
        WORKSPACE,
        APP_REVISION,
        &app_files(2),
        "2026-12-19T12:06:00Z",
    )
    .expect("write after failed consistent read");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn consistent_read_ignores_publication_from_another_connection() {
    let dir = temp_dir("pin");
    let db = dir.join("knowledge.sqlite");
    let mut writer = KnowledgeStore::open(&db).expect("writer");
    seed(&mut writer);
    let reader = KnowledgeStore::open(&db).expect("reader");

    let (first, second, after) = reader
        .with_consistent_read(|pinned| -> Result<_, StoreError> {
            let first = pinned
                .get_manifest(WORKSPACE, GraphNamespace::Application, APP_SCOPE_VERSION)?
                .expect("manifest");
            index_application(
                &mut writer,
                WORKSPACE,
                APP_REVISION,
                &app_files(7),
                "2026-12-19T13:00:00Z",
            )?;
            let second = pinned
                .get_manifest(WORKSPACE, GraphNamespace::Application, APP_SCOPE_VERSION)?
                .expect("manifest");
            let live = pinned
                .load_snapshot(&format!("application:{WORKSPACE}"), APP_SCOPE_VERSION)?
                .expect("snapshot");
            Ok((first, second, live.snapshot_digest()))
        })
        .expect("pinned read");

    assert_eq!(first.manifest_sha256, second.manifest_sha256);
    assert_eq!(
        after, first.snapshot_sha256,
        "snapshot read inside the pinned transaction matches the pinned manifest"
    );

    let fresh = reader
        .get_manifest(WORKSPACE, GraphNamespace::Application, APP_SCOPE_VERSION)
        .expect("fresh")
        .expect("manifest");
    assert_ne!(
        fresh.manifest_sha256, first.manifest_sha256,
        "a read after the pinned transaction sees the new generation"
    );
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------------------------
// File snapshot
// ---------------------------------------------------------------------------------------------

fn assert_snapshot_consistent(copy: &Path) {
    let store = KnowledgeStore::open_existing_raw(copy).expect("open copy");
    store.assert_compatible().expect("compatible");
    store
        .with_consistent_read(|pinned| -> Result<(), StoreError> {
            for manifest in pinned.list_manifests(WORKSPACE)? {
                let ns = format!("{}:{WORKSPACE}", manifest.namespace.as_str());
                let snap = pinned
                    .load_snapshot(&ns, &manifest.scope_version)?
                    .expect("snapshot for manifest");
                assert_eq!(
                    snap.snapshot_digest(),
                    manifest.snapshot_sha256,
                    "torn copy: manifest and snapshot disagree for {ns}"
                );
            }
            Ok(())
        })
        .expect("consistent copy");
}

#[test]
fn snapshot_file_consistent_copies_quiescent_store_without_touching_source() {
    let dir = temp_dir("quiet");
    let db = dir.join("knowledge.sqlite");
    {
        let mut store = KnowledgeStore::open(&db).expect("open");
        seed(&mut store);
    }
    let before: Vec<String> = fs::read_dir(&dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().to_string())
        .collect();
    let before_bytes = fs::read(&db).expect("bytes");

    let copy = dir.join("copy.sqlite");
    KnowledgeStore::snapshot_file_consistent(&db, &copy).expect("snapshot");
    assert_snapshot_consistent(&copy);

    let mut after: Vec<String> = fs::read_dir(&dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().to_string())
        .collect();
    after.retain(|name| !name.starts_with("copy.sqlite"));
    assert_eq!(before, after, "no sidecar files appear beside the source");
    assert_eq!(before_bytes, fs::read(&db).expect("bytes"));

    let again = KnowledgeStore::snapshot_file_consistent(&db, &copy).unwrap_err();
    assert!(
        again.message.contains("already exists"),
        "{}",
        again.message
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn snapshot_file_consistent_includes_uncheckpointed_wal_content() {
    let dir = temp_dir("wal");
    let db = dir.join("knowledge.sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");
    seed(&mut store);
    // `store` stays open, so committed data may live only in the -wal file.
    let copy = dir.join("copy.sqlite");
    KnowledgeStore::snapshot_file_consistent(&db, &copy).expect("snapshot");
    assert_snapshot_consistent(&copy);
    let copied = KnowledgeStore::open_existing_raw(&copy).expect("copy");
    assert_eq!(
        copied.list_manifests(WORKSPACE).expect("manifests").len(),
        3
    );
    drop(store);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn snapshot_file_consistent_rejects_symlinked_source() {
    let dir = temp_dir("link");
    let db = dir.join("knowledge.sqlite");
    drop(KnowledgeStore::open(&db).expect("open"));
    let link = dir.join("link.sqlite");
    std::os::unix::fs::symlink(&db, &link).expect("symlink");
    let err =
        KnowledgeStore::snapshot_file_consistent(&link, &dir.join("copy.sqlite")).unwrap_err();
    assert!(
        err.message.starts_with("KNOWLEDGE_DATABASE_INVALID:"),
        "{}",
        err.message
    );
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------------------------
// Concurrent writer
// ---------------------------------------------------------------------------------------------

#[test]
fn concurrent_publication_never_tears_compile_or_file_snapshots() {
    let dir = temp_dir("race");
    let db = dir.join("knowledge.sqlite");
    {
        let mut store = KnowledgeStore::open(&db).expect("open");
        seed(&mut store);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let db = db.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut store = KnowledgeStore::open(&db).expect("writer open");
            let mut generation = 1usize;
            while !stop.load(Ordering::Relaxed) {
                index_application(
                    &mut store,
                    WORKSPACE,
                    APP_REVISION,
                    &app_files(generation),
                    &format!(
                        "2026-12-19T13:{:02}:{:02}Z",
                        (generation / 60) % 60,
                        generation % 60
                    ),
                )
                .expect("writer publish");
                generation += 1;
            }
            generation
        })
    };

    let mut readers = Vec::new();
    for reader_index in 0..3 {
        let db = db.clone();
        let dir = dir.clone();
        readers.push(thread::spawn(move || {
            let store = KnowledgeStore::open(&db).expect("reader open");
            let request = compile_request();
            let policy = CompilePolicy::for_mode(EvidenceMode::Ask);
            let mut manifests = std::collections::BTreeSet::new();
            for round in 0..25 {
                let result = compile_evidence(&store, &request, &policy)
                    .expect("compile_evidence must not hit SQLite errors");
                assert!(
                    result.pack.blockers.is_empty(),
                    "torn or mixed read: {:?}",
                    result.pack.blockers
                );
                assert!(result.pack.verify_digest().expect("digest"));
                assert_eq!(
                    result.pack.sources.application.status,
                    SourceStatus::Available
                );
                manifests.insert(result.pack.sources.application.manifest_sha256.clone());

                let copy = dir.join(format!("copy-{reader_index}-{round}.sqlite"));
                KnowledgeStore::snapshot_file_consistent(&db, &copy)
                    .expect("file snapshot must not hit SQLite errors");
                assert_snapshot_consistent(&copy);
                let _ = fs::remove_file(&copy);
            }
            manifests.len()
        }));
    }

    let distinct: Vec<usize> = readers
        .into_iter()
        .map(|handle| handle.join().expect("reader thread"))
        .collect();
    stop.store(true, Ordering::Relaxed);
    let generations = writer.join().expect("writer thread");
    assert!(
        generations > 2,
        "writer published {generations} generations"
    );
    assert!(
        distinct.iter().any(|count| *count > 1),
        "readers should have observed more than one published generation: {distinct:?}"
    );
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------------------------
// Mixed-generation refusal
// ---------------------------------------------------------------------------------------------

#[test]
fn generation_pin_accepts_one_generation_and_refuses_a_second() {
    let mut pin = GenerationPin::new();
    pin.observe(Some("manifest-a"), Some("rev-1"))
        .expect("first");
    pin.observe(Some("manifest-a"), Some("rev-1"))
        .expect("same");

    let changed_manifest = pin.observe(Some("manifest-b"), Some("rev-1")).unwrap_err();
    assert!(
        changed_manifest.contains("manifest-a"),
        "{changed_manifest}"
    );
    assert!(
        changed_manifest.contains("manifest-b"),
        "{changed_manifest}"
    );

    let changed_revision = pin.observe(Some("manifest-a"), Some("rev-2")).unwrap_err();
    assert!(changed_revision.contains("rev-2"), "{changed_revision}");

    // A seed that suddenly sees nothing is also a different generation.
    assert!(pin.observe(None, None).is_err());
}

#[test]
fn compile_pins_one_generation_for_every_seed() {
    let dir = temp_dir("seeds");
    let db = dir.join("knowledge.sqlite");
    let mut writer = KnowledgeStore::open(&db).expect("writer");
    seed(&mut writer);
    let reader = KnowledgeStore::open(&db).expect("reader");

    // Several seeds make the Application loop query repeatedly; publishing in the middle of
    // an outer pinned read must not change what the pack observes.
    let mut request = compile_request();
    request.explicit_targets = vec![
        "App\\Services\\CommitSummaryService".to_string(),
        "CommitSummaryService".to_string(),
    ];
    request.required_tests = vec!["tests/Feature/CommitSummaryTest.php".to_string()];
    let policy = CompilePolicy::for_mode(EvidenceMode::Ask);

    let baseline = compile_evidence(&reader, &request, &policy).expect("baseline");
    let during = reader
        .with_consistent_read(|pinned| -> Result<_, StoreError> {
            index_application(
                &mut writer,
                WORKSPACE,
                APP_REVISION,
                &app_files(42),
                "2026-12-19T14:00:00Z",
            )?;
            compile_evidence(pinned, &request, &policy)
        })
        .expect("pinned compile");

    assert!(
        during.pack.blockers.is_empty(),
        "{:?}",
        during.pack.blockers
    );
    assert_eq!(
        during.pack.sources.application.manifest_sha256,
        baseline.pack.sources.application.manifest_sha256,
        "all seeds read the pinned generation"
    );
    assert!(
        during
            .pack
            .blockers
            .iter()
            .all(|blocker| blocker.code != "MIXED_GENERATION")
    );
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------------------------
// Provenance
// ---------------------------------------------------------------------------------------------

fn snapshot_parts(namespace: &str, version: &str) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let sid = source_id(namespace, version, "file", "a.php");
    let a = node_id(namespace, version, "class", "A");
    let b = node_id(namespace, version, "class", "B");
    let sources = vec![json!({
        "namespace": namespace, "version": version, "type": "file", "key": "a.php",
        "title": "a.php", "location": "a.php", "revision": "rev-1", "digest": "dig-1",
        "metadata": {"captured_at": "2026-12-19T12:00:00Z"},
    })];
    let nodes = vec![
        json!({"namespace": namespace, "version": version, "type": "class", "key": "A",
               "label": "A", "source_ids": [sid], "metadata": {}}),
        json!({"namespace": namespace, "version": version, "type": "class", "key": "B",
               "label": "B", "source_ids": [sid], "metadata": {}}),
    ];
    let edges = vec![
        json!({"namespace": namespace, "version": version, "relation": "uses",
        "from": a, "to": b, "source_ids": [sid], "metadata": {}}),
    ];
    (sources, nodes, edges)
}

#[test]
fn publish_rejects_nodes_and_edges_without_valid_provenance() {
    let ns = "application:ws-prov";
    let (sources, nodes, edges) = snapshot_parts(ns, "v1");
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let good = GraphSnapshot::new(ns, "v1", sources.clone(), nodes.clone(), edges.clone())
        .expect("valid snapshot");
    store.replace_snapshot(&good).expect("publish good");
    let before = store.counts(ns, "v1").expect("counts");

    // Empty source_ids on a node.
    let mut bad_nodes = nodes.clone();
    bad_nodes[0]["source_ids"] = json!([]);
    let err = GraphSnapshot::new(ns, "v1", sources.clone(), bad_nodes, edges.clone()).unwrap_err();
    assert!(err.starts_with("KNOWLEDGE_PROVENANCE_REQUIRED:"), "{err}");

    // Empty source_ids on an edge.
    let mut bad_edges = edges.clone();
    bad_edges[0]["source_ids"] = json!([]);
    let err = GraphSnapshot::new(ns, "v1", sources.clone(), nodes.clone(), bad_edges).unwrap_err();
    assert!(err.starts_with("KNOWLEDGE_PROVENANCE_REQUIRED:"), "{err}");

    // Dangling source id on a node and on an edge.
    let mut dangling_nodes = nodes.clone();
    dangling_nodes[1]["source_ids"] = json!(["not-a-source"]);
    let err =
        GraphSnapshot::new(ns, "v1", sources.clone(), dangling_nodes, edges.clone()).unwrap_err();
    assert!(err.starts_with("KNOWLEDGE_SOURCE_INVALID:"), "{err}");
    let mut dangling_edges = edges.clone();
    dangling_edges[0]["source_ids"] = json!(["not-a-source"]);
    let err =
        GraphSnapshot::new(ns, "v1", sources.clone(), nodes.clone(), dangling_edges).unwrap_err();
    assert!(err.starts_with("KNOWLEDGE_SOURCE_INVALID:"), "{err}");

    // A snapshot value mutated after validation is re-validated at publication time and
    // leaves the stored generation untouched.
    let mut forged = good.clone();
    forged.nodes[0]["source_ids"] = json!([]);
    let err = store.replace_snapshot(&forged).unwrap_err();
    assert!(
        err.message.starts_with("KNOWLEDGE_PROVENANCE_REQUIRED:"),
        "{}",
        err.message
    );
    let mut forged_edge = good.clone();
    forged_edge.edges[0]["source_ids"] = json!(["not-a-source"]);
    let err = store.replace_snapshot(&forged_edge).unwrap_err();
    assert!(
        err.message.starts_with("KNOWLEDGE_SOURCE_INVALID:"),
        "{}",
        err.message
    );
    assert_eq!(store.counts(ns, "v1").expect("counts"), before);
}

#[test]
fn provenance_is_preserved_on_load_and_query() {
    let ns = "application:ws-prov";
    let (sources, nodes, edges) = snapshot_parts(ns, "v1");
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let snap = GraphSnapshot::new(ns, "v1", sources, nodes, edges).expect("snapshot");
    store.replace_snapshot(&snap).expect("publish");

    let loaded = store
        .load_snapshot(ns, "v1")
        .expect("load")
        .expect("present");
    assert_eq!(loaded.snapshot_digest(), snap.snapshot_digest());
    for record in loaded.nodes.iter().chain(loaded.edges.iter()) {
        assert!(
            !record["source_ids"]
                .as_array()
                .expect("source_ids")
                .is_empty()
        );
    }

    let query =
        molly_knowledge::graph_query::GraphQuery::new(ns, "v1", "A", 1, 10, &[]).expect("query");
    let result = store.query(&query).expect("query");
    assert_eq!(result.nodes.len(), 2);
    assert_eq!(result.edges.len(), 1);
    for record in result.nodes.iter().chain(result.edges.iter()) {
        let sources = record["sources"].as_array().expect("sources");
        assert!(!sources.is_empty(), "record without provenance: {record}");
        for source in sources {
            assert_eq!(source["revision"], "rev-1");
            assert_eq!(source["digest"], "dig-1");
            assert_eq!(source["namespace"], ns);
            assert_eq!(source["version"], "v1");
            assert_eq!(source["metadata"]["captured_at"], "2026-12-19T12:00:00Z");
        }
    }
}

#[test]
fn indexers_attach_revisioned_sources_to_every_node_and_edge() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    seed(&mut store);
    let manifests = store.list_manifests(WORKSPACE).expect("manifests");
    assert_eq!(manifests.len(), 3);
    for manifest in manifests {
        let ns = format!("{}:{WORKSPACE}", manifest.namespace.as_str());
        let snap = store
            .load_snapshot(&ns, &manifest.scope_version)
            .expect("load")
            .expect("snapshot");
        assert!(!snap.nodes.is_empty(), "{ns} has nodes");
        let source_ids: std::collections::BTreeSet<String> = snap
            .sources
            .iter()
            .map(|s| {
                source_id(
                    s["namespace"].as_str().unwrap(),
                    s["version"].as_str().unwrap(),
                    s["type"].as_str().unwrap(),
                    s["key"].as_str().unwrap(),
                )
            })
            .collect();
        for source in &snap.sources {
            let has_revision = source["revision"].as_str().is_some_and(|r| !r.is_empty());
            let has_digest = source["digest"].as_str().is_some_and(|d| !d.is_empty());
            assert!(
                has_revision || has_digest,
                "{ns}: source without revision or digest: {source}"
            );
        }
        for record in snap.nodes.iter().chain(snap.edges.iter()) {
            let ids = record["source_ids"].as_array().expect("source_ids");
            assert!(!ids.is_empty(), "{ns}: record without provenance: {record}");
            for id in ids {
                assert!(
                    source_ids.contains(id.as_str().unwrap()),
                    "{ns}: dangling {id}"
                );
            }
        }
    }
}
