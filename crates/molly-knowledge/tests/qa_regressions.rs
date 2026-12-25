//! Regression tests for the PR #230 QA findings: cross-workspace framework isolation,
//! tampered stored content, delete_scope leaving manifests, and empty docs_release.

use molly_knowledge::composer_lock::summarize_detailed;
use molly_knowledge::framework_docs::{
    FrameworkDocEntry, check_docs_compatibility, index_framework_docs, retrieve_framework_docs,
};
use molly_knowledge::namespaces::{
    GraphNamespace, SourceStatus, VersionCompatibility, scoped_namespace,
};
use molly_knowledge::store::KnowledgeStore;
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};

const LOCK: &str = r#"{
    "packages": [
        {
            "name": "laravel/framework",
            "version": "v12.4.1",
            "source": { "type": "git", "reference": "1241abcdef1241abcdef1241abcdef1241abcdef" }
        }
    ],
    "packages-dev": []
}"#;

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn temp_db(label: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "molly-knowledge-qa-{label}-{}-{nanos}.sqlite",
        std::process::id()
    ))
}

fn docs(content: &str) -> Vec<FrameworkDocEntry> {
    vec![FrameworkDocEntry {
        doc_key: "routing/middleware".to_string(),
        title: "Routing Middleware".to_string(),
        url_or_path: "docs/12.x/routing.md".to_string(),
        span: "L120-L165".to_string(),
        content: content.to_string(),
        license: "MIT".to_string(),
        acquired_at: "2026-12-18T22:00:00Z".to_string(),
        compatible_versions: vec!["12.x".to_string()],
        symbols: vec!["Illuminate\\Routing\\Router".to_string()],
    }]
}

fn retrieve(
    store: &KnowledgeStore,
    workspace: &str,
) -> molly_knowledge::framework_docs::FrameworkRetrievalResult {
    let lock = summarize_detailed(LOCK).expect("lock");
    retrieve_framework_docs(
        store,
        workspace,
        &lock,
        "laravel/framework",
        "middleware",
        2,
        20,
    )
    .expect("retrieve")
}

#[test]
fn cross_workspace_framework_docs_are_isolated() {
    let path = temp_db("isolation");
    let mut store = KnowledgeStore::open(&path).expect("store");
    let lock = summarize_detailed(LOCK).expect("lock");

    let m_a = index_framework_docs(
        &mut store,
        "ws-a",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-a",
        &docs("ORIGINAL A"),
        "t1",
    )
    .expect("index a");
    let m_b = index_framework_docs(
        &mut store,
        "ws-b",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-b",
        &docs("FROM B"),
        "t2",
    )
    .expect("index b");

    assert_eq!(
        scoped_namespace("ws-a", GraphNamespace::Framework),
        "framework:ws-a"
    );
    assert_ne!(m_a.snapshot_sha256, m_b.snapshot_sha256);

    let a = retrieve(&store, "ws-a");
    assert_eq!(a.status, SourceStatus::Available);
    assert_eq!(a.docs_revision.as_deref(), Some("docs-a"));
    assert_eq!(a.items.len(), 1);
    assert_eq!(a.items[0].content, "ORIGINAL A");
    assert_eq!(a.items[0].docs_revision, "docs-a");

    let b = retrieve(&store, "ws-b");
    assert_eq!(b.status, SourceStatus::Available);
    assert_eq!(b.items.len(), 1);
    assert_eq!(b.items[0].content, "FROM B");

    // Re-indexing A must not affect B either.
    index_framework_docs(
        &mut store,
        "ws-a",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-a2",
        &docs("ORIGINAL A v2"),
        "t3",
    )
    .expect("reindex a");
    assert_eq!(retrieve(&store, "ws-b").items[0].content, "FROM B");
    assert_eq!(retrieve(&store, "ws-a").items[0].content, "ORIGINAL A v2");

    // delete_scope on B's scoped framework rows leaves A intact.
    store
        .delete_scope(
            &scoped_namespace("ws-b", GraphNamespace::Framework),
            &m_b.scope_version,
        )
        .expect("delete b");
    assert_eq!(retrieve(&store, "ws-b").status, SourceStatus::Missing);
    let a = retrieve(&store, "ws-a");
    assert_eq!(a.status, SourceStatus::Available);
    assert_eq!(a.items[0].content, "ORIGINAL A v2");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn snapshot_digest_matches_manifest_and_tampering_is_invalid() {
    let path = temp_db("tamper");
    let mut store = KnowledgeStore::open(&path).expect("store");
    let lock = summarize_detailed(LOCK).expect("lock");
    let manifest = index_framework_docs(
        &mut store,
        "ws-b",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-b",
        &docs("FROM B"),
        "t",
    )
    .expect("index");

    let ns = scoped_namespace("ws-b", GraphNamespace::Framework);
    let loaded = store
        .load_snapshot(&ns, &manifest.scope_version)
        .expect("load")
        .expect("present");
    assert_eq!(
        loaded.snapshot_digest(),
        manifest.snapshot_sha256,
        "manifest.snapshot_sha256 must equal the loaded snapshot digest right after indexing"
    );
    let ok = retrieve(&store, "ws-b");
    assert_eq!(ok.status, SourceStatus::Available);
    assert_eq!(ok.items[0].content_sha256, sha256_hex(b"FROM B"));

    // Tamper with the stored doc content directly in SQLite.
    {
        let conn = Connection::open(&path).expect("raw");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE namespace = ?1 AND type = 'doc_span'",
                [&ns],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("doc node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content"] = Value::String("TAMPERED".to_string());
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("tamper");
    }
    let t = retrieve(&store, "ws-b");
    assert_eq!(t.status, SourceStatus::Invalid, "reason: {}", t.reason);
    assert!(t.items.is_empty());
    assert!(t.reason.contains("snapshot digest"), "reason: {}", t.reason);

    // Tamper content AND update the stored content_sha256 to match the tampered content:
    // the snapshot digest check must still reject it.
    {
        let conn = Connection::open(&path).expect("raw");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE namespace = ?1 AND type = 'doc_span'",
                [&ns],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("doc node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content_sha256"] = Value::String(sha256_hex(b"TAMPERED"));
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("tamper hash");
    }
    let t = retrieve(&store, "ws-b");
    assert_eq!(t.status, SourceStatus::Invalid, "reason: {}", t.reason);
    assert!(t.items.is_empty());

    // Content digest check on its own: metadata content hash wrong while content is original.
    let path2 = temp_db("tamper-hash");
    let mut store2 = KnowledgeStore::open(&path2).expect("store");
    index_framework_docs(
        &mut store2,
        "ws-b",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-b",
        &docs("FROM B"),
        "t",
    )
    .expect("index");
    {
        let conn = Connection::open(&path2).expect("raw");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE namespace = ?1 AND type = 'doc_span'",
                [&ns],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("doc node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content_sha256"] = Value::String(sha256_hex(b"something else"));
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("tamper hash");
    }
    let t = retrieve(&store2, "ws-b");
    assert_eq!(t.status, SourceStatus::Invalid);
    assert!(t.items.is_empty());
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&path2);
}

#[test]
fn content_hash_mismatch_is_invalid_even_when_snapshot_digest_matches() {
    // Simulate a manifest that pins a snapshot whose doc content_sha256 is wrong: write the
    // snapshot directly with a bad content hash, then publish a manifest for that snapshot.
    use molly_knowledge::graph_snapshot::GraphSnapshot;
    use molly_knowledge::namespaces::SourceManifest;

    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let lock = summarize_detailed(LOCK).expect("lock");
    let manifest = index_framework_docs(
        &mut store,
        "ws-c",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-c",
        &docs("FROM C"),
        "t",
    )
    .expect("index");
    let ns = scoped_namespace("ws-c", GraphNamespace::Framework);
    let loaded = store
        .load_snapshot(&ns, &manifest.scope_version)
        .expect("load")
        .expect("present");
    let mut nodes = loaded.nodes.clone();
    for n in &mut nodes {
        if n["type"] == "doc_span" {
            n["metadata"]["content_sha256"] = Value::String(sha256_hex(b"wrong"));
        }
    }
    let altered = GraphSnapshot::new(
        ns.clone(),
        manifest.scope_version.clone(),
        loaded.sources.clone(),
        nodes,
        loaded.edges.clone(),
    )
    .expect("valid");
    let repinned = SourceManifest {
        snapshot_sha256: altered.snapshot_digest(),
        manifest_sha256: String::new(),
        ..manifest.clone()
    }
    .with_computed_digest();
    store
        .publish_snapshot_with_manifest(&altered, &repinned)
        .expect("publish altered");
    let t = retrieve(&store, "ws-c");
    assert_eq!(t.status, SourceStatus::Invalid, "reason: {}", t.reason);
    assert!(t.items.is_empty());
    assert!(t.reason.contains("content_sha256"), "reason: {}", t.reason);
}

#[test]
fn delete_scope_removes_manifests_and_retrieval_reports_missing() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let lock = summarize_detailed(LOCK).expect("lock");
    let m_a = index_framework_docs(
        &mut store,
        "ws-a",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-a",
        &docs("ORIGINAL A"),
        "t",
    )
    .expect("a");
    index_framework_docs(
        &mut store,
        "ws-b",
        &lock,
        "laravel/framework",
        "12.x",
        "docs-b",
        &docs("FROM B"),
        "t",
    )
    .expect("b");

    let deleted = store
        .delete_scope("framework:ws-b", &m_a.scope_version)
        .expect("delete");
    assert!(deleted.nodes > 0);
    assert!(
        store
            .get_manifest("ws-b", GraphNamespace::Framework, &m_a.scope_version)
            .expect("get")
            .is_none(),
        "delete_scope must remove the matching manifest"
    );
    let b = retrieve(&store, "ws-b");
    assert_eq!(b.status, SourceStatus::Missing);
    assert!(b.items.is_empty());

    // Other workspace untouched.
    assert!(
        store
            .get_manifest("ws-a", GraphNamespace::Framework, &m_a.scope_version)
            .expect("get")
            .is_some()
    );
    assert_eq!(retrieve(&store, "ws-a").status, SourceStatus::Available);

    // Defense in depth: a manifest left behind without its snapshot rows reads as Missing.
    let m = store
        .get_manifest("ws-a", GraphNamespace::Framework, &m_a.scope_version)
        .expect("get")
        .expect("present");
    store
        .delete_scope("framework:ws-a", &m_a.scope_version)
        .expect("delete a");
    store
        .publish_manifest(&m)
        .expect("re-publish orphan manifest");
    let a = retrieve(&store, "ws-a");
    assert_eq!(a.status, SourceStatus::Missing, "reason: {}", a.reason);
    assert!(a.items.is_empty());
}

#[test]
fn empty_or_unversioned_docs_release_is_unknown() {
    assert_eq!(
        check_docs_compatibility("12.4.1", "", &["12.x".to_string()]),
        VersionCompatibility::Unknown
    );
    assert_eq!(
        check_docs_compatibility("12.4.1", "   ", &["12.4.1".to_string()]),
        VersionCompatibility::Unknown
    );
    assert_eq!(
        check_docs_compatibility("12.4.1", "x", &["12.4.1".to_string()]),
        VersionCompatibility::Unknown
    );
    assert_eq!(
        check_docs_compatibility("12.4.1", "12.x", &["12.x".to_string()]),
        VersionCompatibility::Supported
    );
    assert_eq!(
        check_docs_compatibility("12.4.1", "13.x", &["13.x".to_string()]),
        VersionCompatibility::Incompatible
    );
}
