use molly_knowledge::citation::LearningCitation;
use molly_knowledge::evidence::{
    ApplicationSourceState, EvidenceBlocker, EvidenceBudget, EvidenceItem, EvidenceMode,
    EvidenceOmission, EvidencePack, EvidenceScope, EvidenceSourceRef, EvidenceSources,
    FrameworkSourceState, SCHEMA_V2, WorkSourceState,
};
use molly_knowledge::graph_cache_entry::{build_entry, read_entry};
use molly_knowledge::graph_manifest::normalize;
use molly_knowledge::graph_snapshot::GraphSnapshot;
use molly_knowledge::laravel_version::known_major;
use molly_knowledge::manifest_freshness::freshness;
use molly_knowledge::manifest_units::{all_ready, with_replaced_unit};
use molly_knowledge::namespaces::{GraphNamespace, SourceStatus, VersionCompatibility};
use molly_knowledge::record_ids::source_id;
use serde_json::json;

fn sample_pack() -> EvidencePack {
    EvidencePack {
        schema: SCHEMA_V2.to_string(),
        mode: EvidenceMode::Execute,
        scope: EvidenceScope {
            workspace_id: "fixture-burdgen".to_string(),
            base_revision: "1832c23a".to_string(),
            task_id: Some("b1551f63-91d2-490f-aa27-60ffc895e74d".to_string()),
            policy_version: "1".to_string(),
        },
        sources: EvidenceSources {
            framework: FrameworkSourceState {
                status: SourceStatus::Available,
                manifest_sha256: Some("fw-digest".to_string()),
                package_version: Some("12.4.1".to_string()),
                docs_revision: Some("docs-12-commit-111".to_string()),
                compatibility: VersionCompatibility::Supported,
            },
            application: ApplicationSourceState {
                status: SourceStatus::Available,
                manifest_sha256: Some("app-digest".to_string()),
                revision: Some("1832c23a".to_string()),
            },
            work: WorkSourceState {
                status: SourceStatus::Available,
                manifest_sha256: Some("work-digest".to_string()),
                observed_at: Some("2026-12-18T23:00:00Z".to_string()),
                watermark: Some("wm-1".to_string()),
            },
            registered: Vec::new(),
        },
        budget: EvidenceBudget {
            max_context_tokens: 4096,
            estimated_tokens: 512,
            estimator: "bytes_div_4_v1".to_string(),
            provider_tokens: None,
        },
        items: vec![EvidenceItem {
            id: "work:MME-5719:acceptance:0".to_string(),
            namespace: GraphNamespace::Work,
            kind: "acceptance_criterion".to_string(),
            mandatory: true,
            source: EvidenceSourceRef {
                id: "b1551f63-91d2-490f-aa27-60ffc895e74d".to_string(),
                revision: "wm-1".to_string(),
                span: "acceptance[0]".to_string(),
                sha256: "deadbeef".to_string(),
            },
            selection_reason: "frozen task acceptance".to_string(),
            content: "Generate and preserve a deterministic per-commit change summary.".to_string(),
        }],
        omissions: vec![EvidenceOmission {
            id: "app:extra:helper".to_string(),
            namespace: GraphNamespace::Application,
            reason: "over_budget".to_string(),
            estimated_tokens: 900,
            referent: "app/Services/Helper.php:L1-L80".to_string(),
        }],
        blockers: vec![],
        pack_sha256: String::new(),
    }
    .freeze()
    .expect("freeze")
}

#[test]
fn stable_order_and_digest() {
    let p1 = sample_pack();
    let p2 = sample_pack();

    assert_eq!(p1.schema, "molly.evidence_pack.v2");
    assert_eq!(p1.pack_sha256.len(), 64);
    assert_eq!(p1.pack_sha256, p2.pack_sha256);
    assert_eq!(
        p1.to_canonical_json().expect("json"),
        p2.to_canonical_json().expect("json")
    );
    assert!(p1.verify_digest().expect("verify"));

    // Tampering invalidates digest verification.
    let mut tampered = p1.clone();
    tampered.items[0].content.push_str(" tampered");
    assert!(!tampered.verify_digest().expect("verify tampered"));

    // Legacy ContextPack v1 projection preserves v1 schema.
    let v1 = p1.to_context_pack_v1().expect("v1 projection");
    assert_eq!(v1.status, "advisory");
    assert_eq!(v1.version.as_deref(), Some("12.4.1"));
    assert_eq!(v1.to_value()["schema"], "molly.context_pack.v1");

    // Blocker projects to unavailable in v1.
    let mut blocked = p1.clone();
    blocked.blockers.push(EvidenceBlocker {
        code: "WORK_STALE".to_string(),
        namespace: GraphNamespace::Work,
        status: SourceStatus::Stale,
        message: "Work snapshot is stale.".to_string(),
        referent: None,
    });
    let blocked_v1 = blocked
        .freeze()
        .expect("freeze")
        .to_context_pack_v1()
        .expect("v1");
    assert_eq!(blocked_v1.status, "unavailable");
}

#[test]
fn ported_php_helpers_roundtrip() {
    assert_eq!(known_major(Some("v12.4.1")).unwrap(), "12");
    assert!(
        known_major(None)
            .unwrap_err()
            .starts_with("KNOWLEDGE_VERSION_UNKNOWN:")
    );

    let c = LearningCitation::from_value(&json!({
        "path": "app/Services/CommitSummarizer.php",
        "revisionRef": "1832c23a",
        "lineStart": 10,
        "lineEnd": 42
    }));
    assert_eq!(c.to_value()["lineStart"], 10);

    let norm = normalize(&json!({
        "schema_version": 1,
        "lock_hash": "abc",
        "laravel_major": "12",
        "units": [{"id": "u1", "status": "ready", "revision": "rev1", "lock_hash": "abc", "package": "laravel/framework", "exact_version": "12.4.1"}]
    }))
    .expect("normalize");
    assert!(all_ready(&norm));

    let fresh = freshness(
        &norm,
        "rev1",
        Some("abc"),
        &json!({"laravel/framework": "12.4.1"}),
        None,
    );
    assert_eq!(fresh["status"], "fresh");

    let stale = freshness(
        &norm,
        "rev2",
        Some("abc"),
        &json!({"laravel/framework": "12.4.1"}),
        None,
    );
    assert_eq!(stale["status"], "stale");

    let replaced =
        with_replaced_unit(&norm, &json!({"id": "u2", "status": "ready"})).expect("replace");
    assert_eq!(replaced["units"].as_array().unwrap().len(), 2);

    // GraphCache entry build + read round-trip.
    let sid = source_id("framework", "12.4.1", "doc", "routing");
    let snap_val = json!({
        "namespace": "framework",
        "version": "12.4.1",
        "sources": [{
            "namespace": "framework",
            "version": "12.4.1",
            "type": "doc",
            "key": "routing",
            "title": "Routing",
            "location": "docs/12.x/routing.md",
            "revision": "r1",
            "digest": "d1",
            "metadata": {}
        }],
        "nodes": [{
            "namespace": "framework",
            "version": "12.4.1",
            "type": "doc_span",
            "key": "routing",
            "label": "Routing",
            "source_ids": [sid],
            "metadata": {}
        }],
        "edges": []
    });
    let snap = GraphSnapshot::from_value(&snap_val).expect("from_value");
    let merged = snap.merge(&snap).expect("idempotent merge");
    assert_eq!(merged.snapshot_digest(), snap.snapshot_digest());

    let built = build_entry(
        "framework",
        "laravel/framework",
        "12.4.1",
        &snap.to_value(),
        "2026-12-18T23:00:00+00:00",
    )
    .expect("build_entry");
    let read = read_entry(Some(&built), "framework", "laravel/framework", "12.4.1")
        .expect("read_entry hit");
    assert_eq!(read["exact_version"], "12.4.1");
}
