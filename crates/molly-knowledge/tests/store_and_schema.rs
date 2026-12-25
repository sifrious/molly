use std::fs;
use std::os::unix::fs::symlink;

use molly_knowledge::graph_query::GraphQuery;
use molly_knowledge::graph_schema::{DDL, VERSION};
use molly_knowledge::graph_snapshot::GraphSnapshot;
use molly_knowledge::namespaces::{
    GraphNamespace, SourceManifest, SourceStatus, VersionCompatibility, scoped_namespace,
};
use molly_knowledge::record_ids::{node_id, source_id};
use molly_knowledge::store::KnowledgeStore;
use rusqlite::Connection;
use serde_json::{Value, json};

fn unique_temp_dir(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "molly-knowledge-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn sample_snapshot(
    namespace: &str,
    version: &str,
    symbol: &str,
    reverse_order: bool,
) -> GraphSnapshot {
    let s1_id = source_id(
        namespace,
        version,
        "file",
        "app/Services/CommitSummarizer.php",
    );
    let s2_id = source_id(
        namespace,
        version,
        "test",
        "tests/Feature/CommitSummarizerTest.php",
    );
    let n1_id = node_id(namespace, version, "class", symbol);
    let n2_id = node_id(namespace, version, "test", "CommitSummarizerTest");

    let mut sources = vec![
        json!({
            "namespace": namespace,
            "version": version,
            "type": "file",
            "key": "app/Services/CommitSummarizer.php",
            "title": "CommitSummarizer",
            "location": "app/Services/CommitSummarizer.php",
            "revision": "1832c23a",
            "digest": "aaa111",
            "metadata": {"workspace": namespace},
        }),
        json!({
            "namespace": namespace,
            "version": version,
            "type": "test",
            "key": "tests/Feature/CommitSummarizerTest.php",
            "title": "CommitSummarizerTest",
            "location": "tests/Feature/CommitSummarizerTest.php",
            "revision": "1832c23a",
            "digest": "bbb222",
            "metadata": {"workspace": namespace},
        }),
    ];
    let mut nodes = vec![
        json!({
            "namespace": namespace,
            "version": version,
            "type": "class",
            "key": symbol,
            "label": "CommitSummarizer",
            "source_ids": [s1_id],
            "metadata": {"file": "app/Services/CommitSummarizer.php"},
        }),
        json!({
            "namespace": namespace,
            "version": version,
            "type": "test",
            "key": "CommitSummarizerTest",
            "label": "CommitSummarizerTest",
            "source_ids": [s2_id],
            "metadata": {"protected": true},
        }),
    ];
    let edges = vec![json!({
        "namespace": namespace,
        "version": version,
        "relation": "tests",
        "from": n2_id,
        "to": n1_id,
        "source_ids": [s2_id],
        "metadata": {"resolution": "static"},
    })];

    if reverse_order {
        sources.reverse();
        nodes.reverse();
    }

    GraphSnapshot::new(namespace, version, sources, nodes, edges).expect("valid snapshot")
}

#[test]
fn ddl_and_schema_compatibility_checks() {
    assert!(DDL.contains("CREATE TABLE IF NOT EXISTS sources"));
    assert!(DDL.contains("CREATE TABLE IF NOT EXISTS nodes"));
    assert!(DDL.contains("CREATE TABLE IF NOT EXISTS edges"));
    assert!(DDL.contains("CREATE TABLE IF NOT EXISTS node_sources"));
    assert!(DDL.contains("CREATE TABLE IF NOT EXISTS edge_sources"));
    assert!(DDL.contains("CREATE TABLE IF NOT EXISTS schema_metadata"));

    let dir = unique_temp_dir("schema");
    let db_path = dir.join("knowledge.sqlite");

    // 1. Fresh open migrates to VERSION 1.
    let store = KnowledgeStore::open(&db_path).expect("open store");
    assert_eq!(store.recorded_version(), Some(VERSION));
    store.assert_compatible().expect("compatible");
    drop(store);

    // 2. Missing schema_version fails with KNOWLEDGE_SCHEMA_MISSING.
    {
        let conn = Connection::open(&db_path).expect("raw open");
        conn.execute("DELETE FROM schema_metadata", [])
            .expect("clear metadata");
    }
    let raw = KnowledgeStore::open_existing_raw(&db_path).expect("raw open");
    let err = raw.assert_compatible().unwrap_err();
    assert!(
        err.message.starts_with("KNOWLEDGE_SCHEMA_MISSING:"),
        "got: {}",
        err.message
    );
    drop(raw);

    // 3. Newer schema_version fails with KNOWLEDGE_SCHEMA_UNSUPPORTED.
    {
        let conn = Connection::open(&db_path).expect("raw open");
        conn.execute(
            "INSERT INTO schema_metadata (key, value) VALUES ('schema_version', '99')",
            [],
        )
        .expect("insert newer");
    }
    let raw = KnowledgeStore::open_existing_raw(&db_path).expect("raw open");
    let err = raw.assert_compatible().unwrap_err();
    assert!(
        err.message.starts_with("KNOWLEDGE_SCHEMA_UNSUPPORTED:"),
        "got: {}",
        err.message
    );
    drop(raw);

    // 4. Stale schema_version fails with KNOWLEDGE_SCHEMA_STALE.
    {
        let conn = Connection::open(&db_path).expect("raw open");
        conn.execute(
            "UPDATE schema_metadata SET value = '0' WHERE key = 'schema_version'",
            [],
        )
        .expect("set stale");
    }
    let raw = KnowledgeStore::open_existing_raw(&db_path).expect("raw open");
    let err = raw.assert_compatible().unwrap_err();
    assert!(
        err.message.starts_with("KNOWLEDGE_SCHEMA_STALE:"),
        "got: {}",
        err.message
    );
    drop(raw);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn refuses_symlinked_database_path() {
    let dir = unique_temp_dir("symlink");
    let target = dir.join("real.sqlite");
    fs::write(&target, b"").expect("create target");
    let link = dir.join("link.sqlite");
    symlink(&target, &link).expect("create symlink");

    let err = KnowledgeStore::open(&link)
        .err()
        .expect("must reject symlink");
    assert!(
        err.message.starts_with("KNOWLEDGE_DATABASE_INVALID:"),
        "got: {}",
        err.message
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn atomic_snapshot_digest_determinism_and_roundtrip() {
    let mut store = KnowledgeStore::open_in_memory().expect("in-memory store");
    let snap_a = sample_snapshot(
        "application:ws-1",
        "1832c23a",
        "App\\Services\\CommitSummarizer",
        false,
    );
    let snap_b = sample_snapshot(
        "application:ws-1",
        "1832c23a",
        "App\\Services\\CommitSummarizer",
        true,
    );

    assert_eq!(snap_a.snapshot_digest(), snap_b.snapshot_digest());

    let manifest = SourceManifest {
        workspace_id: "ws-1".to_string(),
        namespace: GraphNamespace::Application,
        scope_version: "1832c23a".to_string(),
        revision: "1832c23a".to_string(),
        lock_hash: None,
        package_name: None,
        package_version: None,
        docs_revision: None,
        compatibility: VersionCompatibility::Supported,
        observed_at: "2026-12-18T23:00:00Z".to_string(),
        watermark: None,
        status: SourceStatus::Available,
        snapshot_sha256: snap_a.snapshot_digest(),
        manifest_sha256: String::new(),
        metadata: json!({"source": "static"}),
    }
    .with_computed_digest();

    let counts = store
        .publish_snapshot_with_manifest(&snap_a, &manifest)
        .expect("publish");
    assert_eq!(counts.sources, 2);
    assert_eq!(counts.nodes, 2);
    assert_eq!(counts.edges, 1);

    let loaded = store
        .load_snapshot("application:ws-1", "1832c23a")
        .expect("load")
        .expect("present");
    assert_eq!(loaded.snapshot_digest(), snap_a.snapshot_digest());

    // Invalid snapshot replacement fails before mutating existing data.
    let bad = GraphSnapshot {
        namespace: "application:ws-1".to_string(),
        version: "1832c23a".to_string(),
        sources: vec![],
        nodes: snap_a.nodes.clone(),
        edges: vec![],
    };
    let err = store.replace_snapshot(&bad).unwrap_err();
    assert!(
        err.message.contains("KNOWLEDGE_SOURCE_INVALID"),
        "got: {}",
        err.message
    );
    assert_eq!(
        store
            .counts("application:ws-1", "1832c23a")
            .expect("counts")
            .nodes,
        2
    );

    // Explicit source deletion removes the scope cleanly.
    let deleted = store
        .delete_scope("application:ws-1", "1832c23a")
        .expect("delete");
    assert_eq!(deleted.nodes, 2);
    assert_eq!(
        store
            .counts("application:ws-1", "1832c23a")
            .expect("counts")
            .nodes,
        0
    );
    // delete_scope removes the matching manifest in the same transaction.
    assert!(
        !store
            .invalidate_manifest("ws-1", GraphNamespace::Application, "1832c23a")
            .expect("invalidate")
    );
    assert!(
        store
            .get_manifest("ws-1", GraphNamespace::Application, "1832c23a")
            .expect("get")
            .is_none()
    );
}

#[test]
fn isolates_same_named_symbols_and_issues_across_workspaces() {
    let mut store = KnowledgeStore::open_in_memory().expect("in-memory store");

    let ns_alpha = scoped_namespace("workspace-alpha", GraphNamespace::Application);
    let ns_beta = scoped_namespace("workspace-beta", GraphNamespace::Application);
    let snap_alpha = sample_snapshot(&ns_alpha, "rev-1", "App\\Services\\CommitSummarizer", false);
    let snap_beta = sample_snapshot(&ns_beta, "rev-1", "App\\Services\\CommitSummarizer", false);

    store.replace_snapshot(&snap_alpha).expect("alpha");
    store.replace_snapshot(&snap_beta).expect("beta");

    let q_alpha = GraphQuery::new(&ns_alpha, "rev-1", "CommitSummarizer", 2, 20, &[]).expect("q");
    let res_alpha = store.query(&q_alpha).expect("query alpha");
    assert_eq!(res_alpha.nodes.len(), 2);
    assert_eq!(res_alpha.edges.len(), 1);
    for node in &res_alpha.nodes {
        let srcs = node["sources"].as_array().expect("sources");
        assert!(!srcs.is_empty());
        for s in srcs {
            assert_eq!(s["namespace"].as_str(), Some(ns_alpha.as_str()));
        }
    }

    // Deleting alpha does not affect beta.
    store
        .delete_scope(&ns_alpha, "rev-1")
        .expect("delete alpha");
    assert_eq!(store.counts(&ns_alpha, "rev-1").expect("c").nodes, 0);
    assert_eq!(store.counts(&ns_beta, "rev-1").expect("c").nodes, 2);
}

#[test]
fn graph_query_validation_order_and_bounded_traversal() {
    assert!(
        GraphQuery::new(
            "ns",
            "v1",
            " 	
",
            2,
            20,
            &[]
        )
        .unwrap_err()
        .starts_with("KNOWLEDGE_CONCEPT_REQUIRED:")
    );
    assert!(
        GraphQuery::new("ns", "v1", "routing", 4, 20, &[])
            .unwrap_err()
            .starts_with("KNOWLEDGE_DEPTH_INVALID:")
    );
    assert!(
        GraphQuery::new("ns", "v1", "routing", 2, 0, &[])
            .unwrap_err()
            .starts_with("KNOWLEDGE_LIMIT_INVALID:")
    );
    let too_many: Vec<&str> = vec!["calls"; 21];
    assert!(
        GraphQuery::new("ns", "v1", "routing", 2, 20, &too_many)
            .unwrap_err()
            .starts_with("KNOWLEDGE_RELATIONS_INVALID:")
    );
    assert!(
        GraphQuery::new("ns", "v1", "routing", 2, 20, &["Bad-Rel"])
            .unwrap_err()
            .starts_with("KNOWLEDGE_RELATION_INVALID:")
    );

    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let snap = sample_snapshot(
        "application:ws-1",
        "rev-1",
        "App\\Services\\CommitSummarizer",
        false,
    );
    store.replace_snapshot(&snap).expect("replace");

    // Limit 1 must truncate the 2-node neighborhood.
    let q = GraphQuery::new("application:ws-1", "rev-1", "CommitSummarizer", 2, 1, &[]).expect("q");
    let res = store.query(&q).expect("query");
    assert_eq!(res.nodes.len(), 1);
    assert!(res.truncated);

    // Overview returns bounded nodes with provenance.
    let overview = store
        .overview("application:ws-1", "rev-1", 1)
        .expect("overview");
    assert_eq!(overview.nodes.len(), 1);
    assert!(overview.truncated);
    assert!(
        overview.nodes[0]
            .get("sources")
            .and_then(Value::as_array)
            .is_some()
    );
}
