//! Unit and integration tests for Wave 2B (`MME-9513` Slice B): standalone Rust work/TODO graph
//! and verification receipt ingestion, strict workspace isolation, staleness detection, SQLite
//! tamper fail-closed checks, `delete_scope` cleanup, cycle/unknown-prereq handling, and bounded
//! deterministic retrieval.

use molly_knowledge::evidence::{
    ApplicationSourceState, EvidenceBudget, EvidenceMode, EvidencePack, EvidenceScope,
    EvidenceSources, FrameworkSourceState, SCHEMA_V2,
};
use molly_knowledge::graph_snapshot::GraphSnapshot;
use molly_knowledge::namespaces::{
    GraphNamespace, SourceManifest, SourceStatus, VersionCompatibility, scoped_namespace,
};
use molly_knowledge::record_ids::node_id;
use molly_knowledge::store::KnowledgeStore;
use molly_knowledge::work_graph::{
    CheckOutcome, VerificationReceipt, VerificationVerdict, WorkDecision, WorkItem, WorkItemStatus,
    WorkQuery, WorkSnapshotInput, index_work_graph, retrieve_work_evidence,
};
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};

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
        "molly-knowledge-work-{label}-{}-{nanos}.sqlite",
        std::process::id()
    ))
}

fn sample_item(id: &str, title: &str, status: WorkItemStatus) -> WorkItem {
    WorkItem {
        id: id.to_string(),
        provider: "local".to_string(),
        external_ref: None,
        title: title.to_string(),
        summary: format!("Summary for {title}"),
        status,
        priority: Some(2),
        parent_id: None,
        blocked_by: Vec::new(),
        depends_on: Vec::new(),
        acceptance_criteria: vec![format!("Criterion for {id}")],
        affected_symbols: vec![format!("molly_knowledge::work_graph::{id}")],
        protected_tests: vec![format!("tests/{id}.rs")],
        updated_at: "2026-12-19T14:00:00Z".to_string(),
        source_location: format!(".molly/work/{id}.json"),
    }
}

fn sample_receipt(
    receipt_id: &str,
    work_item_id: &str,
    attempt: u32,
    verdict: VerificationVerdict,
    recorded_at: &str,
) -> VerificationReceipt {
    VerificationReceipt {
        receipt_id: receipt_id.to_string(),
        work_item_id: work_item_id.to_string(),
        run_id: format!("run-{receipt_id}"),
        attempt,
        verdict,
        commit_sha: "c4819ed6a5fe692d475bcce938c5a0185d04b90e".to_string(),
        recorded_at: recorded_at.to_string(),
        artifact_digest: sha256_hex(format!("artifact-{receipt_id}").as_bytes()),
        checks: vec![
            CheckOutcome {
                name: "cargo clippy".to_string(),
                passed: true,
                detail: "0 warnings".to_string(),
            },
            CheckOutcome {
                name: "cargo test -p molly-knowledge".to_string(),
                passed: verdict == VerificationVerdict::Pass,
                detail: if verdict == VerificationVerdict::Pass {
                    "all green".to_string()
                } else {
                    "1 failed".to_string()
                },
            },
        ],
        source_location: format!(".molly/receipts/{receipt_id}.json"),
    }
}

fn sample_snapshot() -> WorkSnapshotInput {
    let mut epic = sample_item("epic-1", "Three-graph RAG", WorkItemStatus::InProgress);
    epic.external_ref = Some("MME-9525".to_string());
    epic.priority = Some(1);

    let mut store_task = sample_item("task-store", "SQLite store", WorkItemStatus::Done);
    store_task.parent_id = Some("epic-1".to_string());

    let mut work_task = sample_item(
        "task-work",
        "Work graph slice B",
        WorkItemStatus::InProgress,
    );
    work_task.provider = "linear".to_string();
    work_task.external_ref = Some("MME-9513".to_string());
    work_task.parent_id = Some("epic-1".to_string());
    work_task.blocked_by = vec!["task-blocker".to_string()];
    work_task.depends_on = vec!["task-store".to_string()];

    let mut blocker = sample_item(
        "task-blocker",
        "Fix manifest cleanup",
        WorkItemStatus::Blocked,
    );
    blocker.depends_on = vec!["task-store".to_string()];

    let decision = WorkDecision {
        id: "dec-standalone".to_string(),
        title: "Keep work graph standalone in Rust".to_string(),
        rationale: "No hosted Burdgen or Linear network calls at retrieval time.".to_string(),
        work_item_ids: vec!["task-work".to_string()],
        decided_at: "2026-12-19T12:00:00Z".to_string(),
        source_location: ".molly/decisions/dec-standalone.md".to_string(),
    };

    let receipt_old = sample_receipt(
        "rcpt-1",
        "task-work",
        1,
        VerificationVerdict::Fail,
        "2026-12-19T13:00:00Z",
    );
    let receipt_new = sample_receipt(
        "rcpt-2",
        "task-work",
        2,
        VerificationVerdict::Pass,
        "2026-12-19T14:30:00Z",
    );

    WorkSnapshotInput {
        scope_version: "cut-2026-12-19".to_string(),
        revision: "rev-001".to_string(),
        observed_at: "2026-12-19T15:00:00Z".to_string(),
        watermark: Some("wm-100".to_string()),
        work_items: vec![epic, store_task, work_task, blocker],
        decisions: vec![decision],
        receipts: vec![receipt_old, receipt_new],
    }
}

#[test]
fn work_items_decisions_and_receipts_index_and_retrieve_deterministically() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let input = sample_snapshot();
    let manifest = index_work_graph(&mut store, "ws-molly", &input).expect("index");

    assert_eq!(manifest.namespace, GraphNamespace::Work);
    assert_eq!(manifest.workspace_id, "ws-molly");
    assert_eq!(manifest.scope_version, "cut-2026-12-19");
    assert!(manifest.verify_digest());

    let ns = scoped_namespace("ws-molly", GraphNamespace::Work);
    assert_eq!(ns, "work:ws-molly");
    let loaded = store
        .load_snapshot(&ns, "cut-2026-12-19")
        .expect("load")
        .expect("present");
    assert_eq!(loaded.snapshot_digest(), manifest.snapshot_sha256);

    // Re-indexing with shuffled input order must produce identical snapshot & manifest digests.
    let mut shuffled = input.clone();
    shuffled.work_items.reverse();
    shuffled.receipts.reverse();
    let mut store2 = KnowledgeStore::open_in_memory().expect("store2");
    let manifest2 = index_work_graph(&mut store2, "ws-molly", &shuffled).expect("index2");
    assert_eq!(manifest.snapshot_sha256, manifest2.snapshot_sha256);
    assert_eq!(manifest.manifest_sha256, manifest2.manifest_sha256);

    // Query anchored by external Linear ref ("MME-9513") pulls task + blocker chain + receipts + decision.
    let mut q = WorkQuery::for_scope("cut-2026-12-19");
    q.work_item_id = Some("MME-9513".to_string());
    let res = retrieve_work_evidence(&store, "ws-molly", &q).expect("retrieve");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(!res.truncated);
    assert_eq!(res.blocker_chain, vec!["task-blocker", "task-store"]);
    assert!(res.dependency_cycles.is_empty());
    assert!(res.unknown_prerequisites.is_empty());

    let keys: Vec<(&str, &str)> = res
        .items
        .iter()
        .map(|i| (i.kind.as_str(), i.item_key.as_str()))
        .collect();
    assert_eq!(
        keys,
        vec![
            ("work_item", "task-work"),
            ("work_item", "task-blocker"),
            ("work_item", "task-store"),
            ("verification_receipt", "rcpt-2"),
            ("verification_receipt", "rcpt-1"),
            ("work_decision", "dec-standalone"),
        ]
    );

    // Verify EvidenceItem v2 compatibility and EvidencePack freezing.
    let evidence_items = res.to_evidence_items(true);
    assert_eq!(evidence_items.len(), 6);
    assert!(
        evidence_items
            .iter()
            .all(|e| e.namespace == GraphNamespace::Work)
    );
    assert_eq!(
        evidence_items[0].source.sha256,
        sha256_hex(evidence_items[0].content.as_bytes())
    );

    let pack = EvidencePack {
        schema: SCHEMA_V2.to_string(),
        mode: EvidenceMode::Execute,
        scope: EvidenceScope {
            workspace_id: "ws-molly".to_string(),
            base_revision: "c4819ed6a5fe692d475bcce938c5a0185d04b90e".to_string(),
            task_id: Some("task-work".to_string()),
            policy_version: "v1".to_string(),
        },
        sources: EvidenceSources {
            framework: FrameworkSourceState {
                status: SourceStatus::NotApplicable,
                manifest_sha256: None,
                package_version: None,
                docs_revision: None,
                compatibility: VersionCompatibility::Unknown,
            },
            application: ApplicationSourceState {
                status: SourceStatus::NotApplicable,
                manifest_sha256: None,
                revision: None,
            },
            work: res.to_source_state(),
            registered: Vec::new(),
        },
        budget: EvidenceBudget {
            max_context_tokens: 4096,
            estimated_tokens: 512,
            estimator: "bytes_div_4".to_string(),
            provider_tokens: None,
        },
        items: evidence_items,
        omissions: Vec::new(),
        blockers: Vec::new(),
        pack_sha256: String::new(),
    }
    .freeze()
    .expect("freeze");
    assert!(pack.verify_digest().expect("verify"));
}

#[test]
fn cross_workspace_work_graph_isolation_in_shared_sqlite() {
    let path = temp_db("isolation");
    let mut store = KnowledgeStore::open(&path).expect("store");

    let mut snap_a = sample_snapshot();
    snap_a.work_items = vec![sample_item(
        "task-1",
        "Workspace A task",
        WorkItemStatus::InProgress,
    )];
    snap_a.work_items[0].external_ref = Some("MME-9513".to_string());
    snap_a.decisions = Vec::new();
    snap_a.receipts = vec![sample_receipt(
        "rcpt-1",
        "task-1",
        1,
        VerificationVerdict::Pass,
        "2026-12-19T14:00:00Z",
    )];

    let mut snap_b = snap_a.clone();
    snap_b.revision = "rev-b".to_string();
    snap_b.work_items[0].title = "Workspace B task".to_string();
    snap_b.work_items[0].summary = "PRIVATE TO B".to_string();
    snap_b.receipts[0].verdict = VerificationVerdict::Fail;

    let m_a = index_work_graph(&mut store, "ws-a", &snap_a).expect("index a");
    let m_b = index_work_graph(&mut store, "ws-b", &snap_b).expect("index b");
    assert_ne!(m_a.snapshot_sha256, m_b.snapshot_sha256);

    let mut q = WorkQuery::for_scope("cut-2026-12-19");
    q.work_item_id = Some("MME-9513".to_string());

    let res_a = retrieve_work_evidence(&store, "ws-a", &q).expect("get a");
    assert_eq!(res_a.status, SourceStatus::Available);
    assert_eq!(res_a.items.len(), 2);
    assert_eq!(res_a.items[0].title, "Workspace A task");
    assert_eq!(res_a.items[1].status_or_verdict, "pass");

    let res_b = retrieve_work_evidence(&store, "ws-b", &q).expect("get b");
    assert_eq!(res_b.status, SourceStatus::Available);
    assert_eq!(res_b.items.len(), 2);
    assert_eq!(res_b.items[0].title, "Workspace B task");
    assert_eq!(res_b.items[1].status_or_verdict, "fail");

    // Deleting ws-b must leave ws-a completely intact.
    store
        .delete_scope(
            &scoped_namespace("ws-b", GraphNamespace::Work),
            "cut-2026-12-19",
        )
        .expect("delete b");
    assert_eq!(
        retrieve_work_evidence(&store, "ws-b", &q)
            .expect("b after delete")
            .status,
        SourceStatus::Missing
    );
    let res_a_after = retrieve_work_evidence(&store, "ws-a", &q).expect("a after delete");
    assert_eq!(res_a_after.status, SourceStatus::Available);
    assert_eq!(res_a_after.items[0].title, "Workspace A task");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn stale_revision_and_watermark_fail_closed() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let input = sample_snapshot();
    index_work_graph(&mut store, "ws-molly", &input).expect("index");

    let mut q_rev = WorkQuery::for_scope("cut-2026-12-19");
    q_rev.expected_revision = Some("rev-002".to_string());
    let res = retrieve_work_evidence(&store, "ws-molly", &q_rev).expect("stale rev");
    assert_eq!(res.status, SourceStatus::Stale);
    assert!(res.items.is_empty());
    assert!(res.reason.contains("revision"));

    let mut q_wm = WorkQuery::for_scope("cut-2026-12-19");
    q_wm.expected_watermark = Some("wm-200".to_string());
    let res = retrieve_work_evidence(&store, "ws-molly", &q_wm).expect("stale wm");
    assert_eq!(res.status, SourceStatus::Stale);
    assert!(res.items.is_empty());
    assert!(res.reason.contains("watermark"));

    let mut q_ok = WorkQuery::for_scope("cut-2026-12-19");
    q_ok.expected_revision = Some("rev-001".to_string());
    q_ok.expected_watermark = Some("wm-100".to_string());
    let res = retrieve_work_evidence(&store, "ws-molly", &q_ok).expect("fresh");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(!res.items.is_empty());
}

#[test]
fn sqlite_content_tampering_and_repinned_bad_hash_fail_closed_invalid() {
    let path = temp_db("tamper");
    let mut store = KnowledgeStore::open(&path).expect("store");
    let input = sample_snapshot();
    let manifest = index_work_graph(&mut store, "ws-tamper", &input).expect("index");
    let ns = scoped_namespace("ws-tamper", GraphNamespace::Work);
    let q = WorkQuery::for_scope("cut-2026-12-19");

    assert_eq!(
        retrieve_work_evidence(&store, "ws-tamper", &q)
            .expect("ok")
            .status,
        SourceStatus::Available
    );

    // 1. Direct SQLite tamper on a work_item's content.
    {
        let conn = Connection::open(&path).expect("raw");
        let target_id = node_id(&ns, "cut-2026-12-19", "work_item", "task-work");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE id = ?1",
                [&target_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content"] = Value::String("TAMPERED WORK ITEM".to_string());
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("update");
    }
    let tampered = retrieve_work_evidence(&store, "ws-tamper", &q).expect("tampered");
    assert_eq!(
        tampered.status,
        SourceStatus::Invalid,
        "reason: {}",
        tampered.reason
    );
    assert!(tampered.items.is_empty());
    assert!(tampered.reason.contains("snapshot digest"));

    // 2. Even if an attacker also rewrites content_sha256 to match the tampered content,
    //    snapshot_sha256 verification still fails closed.
    {
        let conn = Connection::open(&path).expect("raw");
        let target_id = node_id(&ns, "cut-2026-12-19", "work_item", "task-work");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE id = ?1",
                [&target_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content_sha256"] = Value::String(sha256_hex(b"TAMPERED WORK ITEM"));
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("update hash");
    }
    let tampered2 = retrieve_work_evidence(&store, "ws-tamper", &q).expect("tampered2");
    assert_eq!(tampered2.status, SourceStatus::Invalid);
    assert!(tampered2.items.is_empty());

    // 3. Re-pinning a manifest over a snapshot whose verification_receipt has a mismatched
    //    content_sha256 must STILL fail closed via per-node content_sha256 recomputation.
    let mut mem = KnowledgeStore::open_in_memory().expect("mem");
    let orig_manifest = index_work_graph(&mut mem, "ws-repin", &input).expect("index mem");
    let repin_ns = scoped_namespace("ws-repin", GraphNamespace::Work);
    let loaded = mem
        .load_snapshot(&repin_ns, "cut-2026-12-19")
        .expect("load")
        .expect("present");
    let mut nodes = loaded.nodes.clone();
    for n in &mut nodes {
        if n["type"] == "verification_receipt" && n["key"] == "rcpt-2" {
            n["metadata"]["content_sha256"] = Value::String(sha256_hex(b"forged"));
        }
    }
    let altered = GraphSnapshot::new(
        repin_ns,
        orig_manifest.scope_version.clone(),
        loaded.sources.clone(),
        nodes,
        loaded.edges.clone(),
    )
    .expect("snapshot");
    let repinned = SourceManifest {
        snapshot_sha256: altered.snapshot_digest(),
        manifest_sha256: String::new(),
        ..orig_manifest
    }
    .with_computed_digest();
    mem.publish_snapshot_with_manifest(&altered, &repinned)
        .expect("repin");

    let res = retrieve_work_evidence(&mem, "ws-repin", &q).expect("repin check");
    assert_eq!(res.status, SourceStatus::Invalid, "reason: {}", res.reason);
    assert!(res.items.is_empty());
    assert!(res.reason.contains("content_sha256"));
    assert_eq!(manifest.scope_version, "cut-2026-12-19");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn delete_scope_and_empty_cut_distinguish_missing_from_available() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let q = WorkQuery::for_scope("cut-empty");

    // Never indexed -> Missing.
    assert_eq!(
        retrieve_work_evidence(&store, "ws-empty", &q)
            .expect("missing")
            .status,
        SourceStatus::Missing
    );

    // Explicitly indexed empty cut -> Available with 0 items.
    let empty_cut = WorkSnapshotInput {
        scope_version: "cut-empty".to_string(),
        revision: "rev-0".to_string(),
        observed_at: "2026-12-19T15:00:00Z".to_string(),
        watermark: None,
        work_items: Vec::new(),
        decisions: Vec::new(),
        receipts: Vec::new(),
    };
    index_work_graph(&mut store, "ws-empty", &empty_cut).expect("index empty");
    let res = retrieve_work_evidence(&store, "ws-empty", &q).expect("available empty");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(res.items.is_empty());

    // After delete_scope -> Missing again (and manifest removed).
    let ns = scoped_namespace("ws-empty", GraphNamespace::Work);
    store.delete_scope(&ns, "cut-empty").expect("delete");
    assert!(
        store
            .get_manifest("ws-empty", GraphNamespace::Work, "cut-empty")
            .expect("get manifest")
            .is_none()
    );
    assert_eq!(
        retrieve_work_evidence(&store, "ws-empty", &q)
            .expect("deleted")
            .status,
        SourceStatus::Missing
    );
}

#[test]
fn rejects_empty_workspace_id_and_invalid_queries() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let input = sample_snapshot();

    assert!(index_work_graph(&mut store, "", &input).is_err());
    assert!(index_work_graph(&mut store, "   ", &input).is_err());

    let mut bad_scope = input.clone();
    bad_scope.scope_version = "  ".to_string();
    assert!(index_work_graph(&mut store, "ws-1", &bad_scope).is_err());

    let mut dup_items = input.clone();
    dup_items.work_items.push(dup_items.work_items[0].clone());
    assert!(index_work_graph(&mut store, "ws-1", &dup_items).is_err());

    let q = WorkQuery::for_scope("cut-2026-12-19");
    let unauth = retrieve_work_evidence(&store, " ", &q).expect("unauth");
    assert_eq!(unauth.status, SourceStatus::Unauthorized);

    let mut zero_limit = WorkQuery::for_scope("cut-2026-12-19");
    zero_limit.limit = 0;
    let invalid = retrieve_work_evidence(&store, "ws-1", &zero_limit).expect("zero limit");
    assert_eq!(invalid.status, SourceStatus::Invalid);
}

#[test]
fn bounded_retrieval_deterministic_ordering_and_status_filters() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let mut input = sample_snapshot();
    input.work_items = vec![
        sample_item("z-done", "Finished", WorkItemStatus::Done),
        sample_item("b-todo", "Queued", WorkItemStatus::Todo),
        sample_item("a-blocked", "Blocked", WorkItemStatus::Blocked),
        sample_item("c-progress", "Active", WorkItemStatus::InProgress),
    ];
    input.decisions.clear();
    input.receipts.clear();
    index_work_graph(&mut store, "ws-rank", &input).expect("index");

    // Full query sorted by urgency: Blocked -> InProgress -> Todo -> Done.
    let mut q = WorkQuery::for_scope("cut-2026-12-19");
    q.limit = 2;
    let bounded = retrieve_work_evidence(&store, "ws-rank", &q).expect("bounded");
    assert_eq!(bounded.status, SourceStatus::Available);
    assert!(bounded.truncated);
    let ids: Vec<&str> = bounded.items.iter().map(|i| i.item_key.as_str()).collect();
    assert_eq!(ids, vec!["a-blocked", "c-progress"]);

    // Filter to only Todo and Done.
    let mut q_status = WorkQuery::for_scope("cut-2026-12-19");
    q_status.statuses = vec![WorkItemStatus::Todo, WorkItemStatus::Done];
    let filtered = retrieve_work_evidence(&store, "ws-rank", &q_status).expect("filtered");
    let filtered_ids: Vec<&str> = filtered.items.iter().map(|i| i.item_key.as_str()).collect();
    assert_eq!(filtered_ids, vec!["b-todo", "z-done"]);
}

#[test]
fn detects_dependency_cycles_and_unknown_prerequisites_cleanly() {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let mut a = sample_item("task-a", "Alpha", WorkItemStatus::Blocked);
    a.blocked_by = vec!["task-b".to_string(), "missing-prereq".to_string()];
    let mut b = sample_item("task-b", "Beta", WorkItemStatus::Blocked);
    b.depends_on = vec!["task-a".to_string()];

    let input = WorkSnapshotInput {
        scope_version: "cut-cycle".to_string(),
        revision: "rev-cycle".to_string(),
        observed_at: "2026-12-19T15:00:00Z".to_string(),
        watermark: None,
        work_items: vec![a, b],
        decisions: Vec::new(),
        receipts: Vec::new(),
    };
    index_work_graph(&mut store, "ws-cycle", &input).expect("index cycle");

    let mut q = WorkQuery::for_scope("cut-cycle");
    q.work_item_id = Some("task-a".to_string());
    let res = retrieve_work_evidence(&store, "ws-cycle", &q).expect("retrieve cycle");
    assert_eq!(res.status, SourceStatus::Available);
    assert_eq!(
        res.dependency_cycles,
        vec![vec!["task-a".to_string(), "task-b".to_string()]]
    );
    assert_eq!(
        res.unknown_prerequisites,
        vec!["missing-prereq".to_string()]
    );
    assert_eq!(
        res.blocker_chain,
        vec!["missing-prereq".to_string(), "task-b".to_string()]
    );
}
