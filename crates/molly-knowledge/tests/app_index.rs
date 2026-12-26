//! Unit and live-probe integration tests for Wave 2A application symbol & dependency
//! indexing and retrieval (MME-9363).

use std::fs;
use std::path::PathBuf;

use molly_knowledge::app_index::{
    APP_SCOPE_VERSION, AppIndexConfig, AppSourceFile, ResolutionKind, index_application,
    index_workspace_directory, is_secret_or_sensitive_path, retrieve_application_evidence,
};
use molly_knowledge::evidence::{
    ApplicationSourceState, EvidenceBudget, EvidenceMode, EvidencePack, EvidenceScope,
    EvidenceSources, FrameworkSourceState, WorkSourceState,
};
use molly_knowledge::namespaces::{
    GraphNamespace, SourceStatus, VersionCompatibility, scoped_namespace,
};
use molly_knowledge::store::KnowledgeStore;
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn temp_path(label: &str, ext: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "molly-app-index-{label}-{}-{nanos}{ext}",
        std::process::id()
    ))
}

fn laravel_fixture_files() -> Vec<AppSourceFile> {
    vec![
        AppSourceFile {
            path: "app/Contracts/SummaryGenerator.php".to_string(),
            content: r#"<?php

namespace App\Contracts;

interface SummaryGenerator
{
    public function summarize(string $sha): string;
}
"#
            .to_string(),
        },
        AppSourceFile {
            path: "app/Models/CommitSummary.php".to_string(),
            content: r#"<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class CommitSummary extends Model
{
    public static function forCommit(string $sha): ?self
    {
        return null;
    }
}
"#
            .to_string(),
        },
        AppSourceFile {
            path: "app/Services/CommitSummaryService.php".to_string(),
            content: r#"<?php

namespace App\Services;

use App\Contracts\SummaryGenerator;
use App\Models\CommitSummary;
use Illuminate\Support\Str;

class CommitSummaryService implements SummaryGenerator
{
    public function summarize(string $sha): string
    {
        $existing = CommitSummary::forCommit($sha);
        $slug = Str::slug($sha);
        $handler = 'format';
        $this->$handler($slug);
        $cls = 'App\\Dynamic\\Formatter';
        $dyn = new $cls();
        return $slug;
    }
}
"#
            .to_string(),
        },
        AppSourceFile {
            path: "app/Http/Controllers/CommitSummaryController.php".to_string(),
            content: r#"<?php

namespace App\Http\Controllers;

use App\Services\CommitSummaryService;
use Illuminate\Http\JsonResponse;
use Illuminate\Routing\Controller;

class CommitSummaryController extends Controller
{
    public function store(string $sha): JsonResponse
    {
        $svc = new CommitSummaryService();
        $summary = $svc->summarize($sha);
        return new JsonResponse(['summary' => $summary]);
    }
}
"#
            .to_string(),
        },
        AppSourceFile {
            path: "app/Providers/AppServiceProvider.php".to_string(),
            content: r#"<?php

namespace App\Providers;

use App\Contracts\SummaryGenerator;
use App\Services\CommitSummaryService;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->bind(SummaryGenerator::class, CommitSummaryService::class);
    }
}
"#
            .to_string(),
        },
        AppSourceFile {
            path: "routes/api.php".to_string(),
            content: r#"<?php

use App\Http\Controllers\CommitSummaryController;
use Illuminate\Support\Facades\Route;

Route::post('/api/summaries', [CommitSummaryController::class, 'store']);
Route::get('/api/health', fn () => 'ok');
"#
            .to_string(),
        },
        AppSourceFile {
            path: "tests/Feature/CommitSummaryTest.php".to_string(),
            content: r#"<?php

namespace Tests\Feature;

use App\Http\Controllers\CommitSummaryController;
use App\Services\CommitSummaryService;
use Tests\TestCase;

class CommitSummaryTest extends TestCase
{
    public function test_it_generates_deterministic_commit_summary(): void
    {
        $svc = new CommitSummaryService();
        $ctrl = new CommitSummaryController();
        $this->assertNotNull($svc);
        $this->assertNotNull($ctrl);
    }
}
"#
            .to_string(),
        },
        AppSourceFile {
            path: "tests/Unit/SummaryPestTest.php".to_string(),
            content: r#"<?php

use App\Services\CommitSummaryService;

it('summarizes a commit deterministically', function () {
    $svc = new CommitSummaryService();
    expect($svc)->not->toBeNull();
});
"#
            .to_string(),
        },
    ]
}

#[test]
fn laravel_symbol_dependency_route_test_and_framework_seam_retrieval() {
    let db = temp_path("laravel-fixture", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open store");
    let files = laravel_fixture_files();

    let report = index_application(
        &mut store,
        "burdgen-ws",
        "rev-0001",
        &files,
        "2026-12-19T15:00:00Z",
    )
    .expect("index application");

    assert_eq!(report.stats.files_indexed, files.len());
    assert!(report.stats.symbols_indexed >= 8);
    assert_eq!(report.stats.routes_indexed, 2);
    assert!(report.stats.tests_indexed >= 2);
    assert!(report.stats.resolved_edges >= 10);
    assert!(
        report.stats.unresolved_edges >= 3,
        "expected dynamic dispatch + closure route unresolved edges, got {}",
        report.stats.unresolved_edges
    );
    assert!(report.stats.framework_seams >= 3);
    assert!(report.manifest.verify_digest());

    // Retrieve CommitSummaryService neighborhood.
    let res = retrieve_application_evidence(
        &store,
        "burdgen-ws",
        "rev-0001",
        "CommitSummaryService",
        2,
        30,
        &[],
    )
    .expect("retrieve");

    assert_eq!(res.status, SourceStatus::Available);
    assert_eq!(res.indexed_revision.as_deref(), Some("rev-0001"));
    assert_eq!(
        res.manifest_sha256.as_deref(),
        Some(report.manifest.manifest_sha256.as_str())
    );
    assert!(!res.items.is_empty());

    // Verify exact span + recomputed SHA-256 on every returned item.
    for item in &res.items {
        assert_eq!(
            item.content_sha256,
            sha256_hex(item.content.as_bytes()),
            "item {} sha256 mismatch",
            item.symbol
        );
        assert!(
            item.span.starts_with('L'),
            "expected line span, got {}",
            item.span
        );
        assert!(!item.file_path.is_empty());
        assert!(!item.source_id.is_empty());
    }

    // Confirm CommitSummaryService, its summarize method, and its test/controller neighbors exist.
    let symbols: Vec<&str> = res.items.iter().map(|i| i.symbol.as_str()).collect();
    assert!(symbols.contains(&r"App\Services\CommitSummaryService"));
    assert!(symbols.contains(&r"App\Services\CommitSummaryService::summarize"));

    // Dynamic dispatch in CommitSummaryService::summarize must be explicitly Unresolved.
    assert!(
        res.unresolved_edges.iter().any(|e| {
            e.resolution == ResolutionKind::Unresolved
                && e.reason.as_deref() == Some("dynamic_dispatch")
        }),
        "expected explicit unresolved dynamic_dispatch edge, got {:?}",
        res.unresolved_edges
    );

    // Retrieve route neighborhood for CommitSummaryController.
    let route_res = retrieve_application_evidence(
        &store,
        "burdgen-ws",
        "rev-0001",
        "CommitSummaryController",
        2,
        30,
        &[],
    )
    .expect("retrieve controller");
    assert_eq!(route_res.status, SourceStatus::Available);
    assert!(
        route_res
            .items
            .iter()
            .any(|i| i.kind == "route" && i.label.contains("/api/summaries")),
        "expected /api/summaries route linked to CommitSummaryController"
    );

    // Verify compatibility with molly.evidence_pack.v2.
    let evidence_items: Vec<_> = res
        .items
        .iter()
        .take(3)
        .map(|item| item.to_evidence_item("target_symbol_neighborhood", true))
        .collect();
    let pack = EvidencePack {
        schema: String::new(),
        mode: EvidenceMode::Execute,
        scope: EvidenceScope {
            workspace_id: "burdgen-ws".to_string(),
            base_revision: "rev-0001".to_string(),
            task_id: Some("MME-9363".to_string()),
            policy_version: "1".to_string(),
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
                status: res.status,
                manifest_sha256: res.manifest_sha256.clone(),
                revision: res.indexed_revision.clone(),
            },
            work: WorkSourceState {
                status: SourceStatus::NotApplicable,
                manifest_sha256: None,
                observed_at: None,
                watermark: None,
            },
            registered: Vec::new(),
        },
        budget: EvidenceBudget {
            max_context_tokens: 4096,
            estimated_tokens: 256,
            estimator: "bytes_div_4.v1".to_string(),
            provider_tokens: None,
        },
        items: evidence_items,
        omissions: Vec::new(),
        blockers: Vec::new(),
        pack_sha256: String::new(),
    }
    .freeze()
    .expect("freeze pack");
    assert!(pack.verify_digest().expect("verify"));

    let _ = fs::remove_file(&db);
}

#[test]
fn rust_source_extraction_and_retrieval() {
    let db = temp_path("rust-fixture", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");
    let files = vec![AppSourceFile {
        path: "src/worker.rs".to_string(),
        content: r#"use crate::queue::Job;

pub struct WorkerPool {
    pub size: usize,
}

pub fn run_worker(job: Job) -> bool {
    true
}

#[test]
fn worker_runs_job() {
    assert!(true);
}
"#
        .to_string(),
    }];

    let report = index_application(&mut store, "rust-ws", "sha-rust-1", &files, "t1").expect("idx");
    assert_eq!(report.stats.files_indexed, 1);
    assert_eq!(report.stats.symbols_indexed, 2);
    assert_eq!(report.stats.tests_indexed, 1);

    let res =
        retrieve_application_evidence(&store, "rust-ws", "sha-rust-1", "WorkerPool", 2, 20, &[])
            .expect("retrieve");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(
        res.items
            .iter()
            .any(|i| i.kind == "struct" && i.label == "WorkerPool")
    );
    let _ = fs::remove_file(&db);
}

#[test]
fn cross_workspace_isolation_in_shared_sqlite_store() {
    let db = temp_path("isolation", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");

    let files_a = vec![AppSourceFile {
        path: "app/Services/BillingService.php".to_string(),
        content: "<?php\nnamespace App\\Services;\nclass BillingService { public function charge(): string { return 'WORKSPACE_A'; } }\n".to_string(),
    }];
    let files_b = vec![AppSourceFile {
        path: "app/Services/BillingService.php".to_string(),
        content: "<?php\nnamespace App\\Services;\nclass BillingService { public function charge(): string { return 'WORKSPACE_B'; } }\n".to_string(),
    }];

    let rep_a = index_application(&mut store, "ws-a", "same-rev", &files_a, "t1").expect("idx a");
    let rep_b = index_application(&mut store, "ws-b", "same-rev", &files_b, "t2").expect("idx b");
    assert_ne!(
        rep_a.manifest.snapshot_sha256,
        rep_b.manifest.snapshot_sha256
    );

    let a = retrieve_application_evidence(&store, "ws-a", "same-rev", "BillingService", 2, 20, &[])
        .expect("get a");
    let b = retrieve_application_evidence(&store, "ws-b", "same-rev", "BillingService", 2, 20, &[])
        .expect("get b");

    assert_eq!(a.status, SourceStatus::Available);
    assert_eq!(b.status, SourceStatus::Available);
    assert!(a.items.iter().any(|i| i.content.contains("WORKSPACE_A")));
    assert!(!a.items.iter().any(|i| i.content.contains("WORKSPACE_B")));
    assert!(b.items.iter().any(|i| i.content.contains("WORKSPACE_B")));
    assert!(!b.items.iter().any(|i| i.content.contains("WORKSPACE_A")));

    // Deleting ws-b must not affect ws-a.
    store
        .delete_scope(
            &scoped_namespace("ws-b", GraphNamespace::Application),
            APP_SCOPE_VERSION,
        )
        .expect("delete b");
    assert_eq!(
        retrieve_application_evidence(&store, "ws-b", "same-rev", "BillingService", 2, 20, &[])
            .expect("get b deleted")
            .status,
        SourceStatus::Missing
    );
    let a_after =
        retrieve_application_evidence(&store, "ws-a", "same-rev", "BillingService", 2, 20, &[])
            .expect("get a after");
    assert_eq!(a_after.status, SourceStatus::Available);
    assert!(
        a_after
            .items
            .iter()
            .any(|i| i.content.contains("WORKSPACE_A"))
    );

    let _ = fs::remove_file(&db);
}

#[test]
fn stale_revision_detection_and_deleted_file_invalidation() {
    let db = temp_path("stale", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");

    let rev1_files = vec![
        AppSourceFile {
            path: "app/Services/KeepService.php".to_string(),
            content: "<?php\nnamespace App\\Services;\nclass KeepService {}\n".to_string(),
        },
        AppSourceFile {
            path: "app/Services/LegacyService.php".to_string(),
            content: "<?php\nnamespace App\\Services;\nclass LegacyService {}\n".to_string(),
        },
    ];
    index_application(&mut store, "ws-stale", "rev-1", &rev1_files, "t1").expect("idx rev1");

    // Asking for rev-2 while store is at rev-1 must return Stale with empty items.
    let stale =
        retrieve_application_evidence(&store, "ws-stale", "rev-2", "KeepService", 2, 20, &[])
            .expect("retrieve stale");
    assert_eq!(stale.status, SourceStatus::Stale);
    assert_eq!(stale.indexed_revision.as_deref(), Some("rev-1"));
    assert_eq!(stale.expected_revision, "rev-2");
    assert!(stale.items.is_empty());

    // Re-index at rev-2 with LegacyService.php removed.
    let rev2_files = vec![rev1_files[0].clone()];
    index_application(&mut store, "ws-stale", "rev-2", &rev2_files, "t2").expect("idx rev2");

    let fresh =
        retrieve_application_evidence(&store, "ws-stale", "rev-2", "KeepService", 2, 20, &[])
            .expect("retrieve rev2");
    assert_eq!(fresh.status, SourceStatus::Available);
    assert!(
        fresh
            .items
            .iter()
            .any(|i| i.symbol == r"App\Services\KeepService")
    );

    let deleted =
        retrieve_application_evidence(&store, "ws-stale", "rev-2", "LegacyService", 2, 20, &[])
            .expect("retrieve legacy");
    assert_eq!(deleted.status, SourceStatus::Available);
    assert!(
        deleted.items.is_empty(),
        "deleted file symbols must not linger after re-indexing"
    );

    let _ = fs::remove_file(&db);
}

#[test]
fn sqlite_tampering_fails_closed_to_invalid_and_delete_scope_returns_missing() {
    let db = temp_path("tamper", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");

    let files = vec![AppSourceFile {
        path: "app/Services/TokenService.php".to_string(),
        content: "<?php\nnamespace App\\Services;\nclass TokenService { public function issue(): string { return 'SAFE'; } }\n".to_string(),
    }];
    let report = index_application(&mut store, "ws-tamper", "rev-9", &files, "t1").expect("idx");

    let ns = scoped_namespace("ws-tamper", GraphNamespace::Application);
    let loaded = store
        .load_snapshot(&ns, APP_SCOPE_VERSION)
        .expect("load")
        .expect("present");
    assert_eq!(
        loaded.snapshot_digest(),
        report.manifest.snapshot_sha256,
        "manifest.snapshot_sha256 must match loaded snapshot digest immediately after indexing"
    );

    // Tamper with stored node content directly in SQLite.
    {
        let conn = Connection::open(&db).expect("raw conn");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE namespace = ?1 AND type = 'class'",
                [&ns],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("class node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content"] = Value::String("TAMPERED".to_string());
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("tamper");
    }

    let tampered =
        retrieve_application_evidence(&store, "ws-tamper", "rev-9", "TokenService", 2, 20, &[])
            .expect("retrieve tampered");
    assert_eq!(tampered.status, SourceStatus::Invalid);
    assert!(tampered.items.is_empty());

    // Even if an attacker also rewrites content_sha256 on the node, snapshot_sha256 catches it.
    {
        let conn = Connection::open(&db).expect("raw conn");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE namespace = ?1 AND type = 'class'",
                [&ns],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("class node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content_sha256"] = Value::String(sha256_hex(b"TAMPERED"));
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("rewrite sha");
    }
    let tampered2 =
        retrieve_application_evidence(&store, "ws-tamper", "rev-9", "TokenService", 2, 20, &[])
            .expect("retrieve tampered 2");
    assert_eq!(tampered2.status, SourceStatus::Invalid);
    assert!(tampered2.items.is_empty());

    // delete_scope removes both graph rows and manifest -> Missing.
    store
        .delete_scope(&ns, APP_SCOPE_VERSION)
        .expect("delete scope");
    let missing =
        retrieve_application_evidence(&store, "ws-tamper", "rev-9", "TokenService", 2, 20, &[])
            .expect("retrieve missing");
    assert_eq!(missing.status, SourceStatus::Missing);
    assert!(missing.items.is_empty());

    let _ = fs::remove_file(&db);
}

#[test]
fn rejects_empty_workspace_empty_revision_and_unsafe_or_secret_paths() {
    let db = temp_path("validation", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");
    let good = vec![AppSourceFile {
        path: "app/Good.php".to_string(),
        content: "<?php\nclass Good {}\n".to_string(),
    }];

    assert!(index_application(&mut store, "", "rev-1", &good, "t1").is_err());
    assert!(index_application(&mut store, "   ", "rev-1", &good, "t1").is_err());
    assert!(index_application(&mut store, "ws-1", "", &good, "t1").is_err());
    assert!(index_application(&mut store, "ws-1", "rev-1", &[], "t1").is_err());

    let unauth =
        retrieve_application_evidence(&store, "", "rev-1", "Good", 1, 10, &[]).expect("unauth");
    assert_eq!(unauth.status, SourceStatus::Unauthorized);

    let bad_rev =
        retrieve_application_evidence(&store, "ws-1", "", "Good", 1, 10, &[]).expect("bad rev");
    assert_eq!(bad_rev.status, SourceStatus::Invalid);

    for bad_path in [
        ".env",
        ".env.production",
        "config/secrets.php",
        "certs/server.pem",
        "../outside.php",
        "/etc/passwd",
    ] {
        let bad = vec![AppSourceFile {
            path: bad_path.to_string(),
            content: "SECRET=1".to_string(),
        }];
        assert!(
            index_application(&mut store, "ws-1", "rev-1", &bad, "t1").is_err(),
            "path '{bad_path}' should be rejected"
        );
    }

    assert!(is_secret_or_sensitive_path(".env"));
    assert!(is_secret_or_sensitive_path("deploy/id_ed25519"));
    assert!(!is_secret_or_sensitive_path(
        "app/Services/OrderService.php"
    ));

    let _ = fs::remove_file(&db);
}

#[test]
fn workspace_directory_collection_skips_secrets_ignored_dirs_and_symlinks() {
    let dir = temp_path("ws-dir", "");
    let db = temp_path("ws-dir-db", ".sqlite");
    fs::create_dir_all(dir.join("app/Services")).expect("mkdir app");
    fs::create_dir_all(dir.join("vendor/laravel")).expect("mkdir vendor");
    fs::create_dir_all(dir.join("storage/logs")).expect("mkdir storage");

    fs::write(
        dir.join("app/Services/OrderService.php"),
        "<?php\nnamespace App\\Services;\nclass OrderService {}\n",
    )
    .expect("write php");
    fs::write(dir.join(".env"), "APP_KEY=base64:secret").expect("write env");
    fs::write(
        dir.join("vendor/laravel/Framework.php"),
        "<?php\nclass Framework {}\n",
    )
    .expect("write vendor");
    fs::write(dir.join("storage/logs/laravel.log"), "log").expect("write log");

    #[cfg(unix)]
    std::os::unix::fs::symlink(
        dir.join("app/Services/OrderService.php"),
        dir.join("app/Services/Link.php"),
    )
    .expect("symlink");

    let mut store = KnowledgeStore::open(&db).expect("open");
    let (report, skipped) = index_workspace_directory(
        &mut store,
        "ws-dir",
        "rev-dir-1",
        &dir,
        &AppIndexConfig::default(),
        "t1",
    )
    .expect("index dir");

    assert_eq!(report.stats.files_indexed, 1);
    assert!(
        skipped
            .iter()
            .any(|s| s.path == ".env" && s.reason == "secret")
    );
    assert!(
        skipped
            .iter()
            .any(|s| s.path == "vendor" && s.reason == "ignored_dir")
    );
    assert!(
        skipped
            .iter()
            .any(|s| s.path == "storage" && s.reason == "ignored_dir")
    );
    #[cfg(unix)]
    assert!(
        skipped
            .iter()
            .any(|s| s.path == "app/Services/Link.php" && s.reason == "symlink")
    );

    let res =
        retrieve_application_evidence(&store, "ws-dir", "rev-dir-1", "OrderService", 2, 20, &[])
            .expect("retrieve");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(
        res.items
            .iter()
            .any(|i| i.symbol == r"App\Services\OrderService")
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_file(&db);
}

#[test]
fn bounded_retrieval_and_deterministic_ordering() {
    let db1 = temp_path("det-1", ".sqlite");
    let db2 = temp_path("det-2", ".sqlite");
    let mut store1 = KnowledgeStore::open(&db1).expect("open1");
    let mut store2 = KnowledgeStore::open(&db2).expect("open2");

    let mut files: Vec<AppSourceFile> = (0..15)
        .map(|i| AppSourceFile {
            path: format!("app/Services/Worker{i:02}Service.php"),
            content: format!(
                "<?php\nnamespace App\\Services;\nclass Worker{i:02}Service {{ public function run(): void {{}} }}\n"
            ),
        })
        .collect();

    let rep1 = index_application(&mut store1, "ws-det", "rev-det", &files, "t1").expect("idx1");
    files.reverse();
    let rep2 = index_application(&mut store2, "ws-det", "rev-det", &files, "t1").expect("idx2");

    assert_eq!(
        rep1.manifest.snapshot_sha256, rep2.manifest.snapshot_sha256,
        "snapshot digest must be independent of input file order"
    );
    assert_eq!(rep1.manifest.manifest_sha256, rep2.manifest.manifest_sha256);

    let r1 = retrieve_application_evidence(&store1, "ws-det", "rev-det", "Worker", 1, 5, &[])
        .expect("r1");
    let r2 = retrieve_application_evidence(&store2, "ws-det", "rev-det", "Worker", 1, 5, &[])
        .expect("r2");

    assert_eq!(r1.status, SourceStatus::Available);
    assert!(r1.items.len() <= 5);
    assert!(r1.truncated);
    assert_eq!(
        r1.items, r2.items,
        "retrieval ordering must be deterministic"
    );

    let _ = fs::remove_file(&db1);
    let _ = fs::remove_file(&db2);
}

#[test]
fn content_hash_mismatch_is_invalid_even_when_snapshot_digest_matches() {
    let db = temp_path("content-sha-tamper", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");

    let files = vec![AppSourceFile {
        path: "app/Services/AuditService.php".to_string(),
        content: r"<?php
namespace App\Services;
class AuditService {}
"
        .to_string(),
    }];
    let report = index_application(&mut store, "ws-audit", "rev-a1", &files, "t1").expect("idx");
    let ns = scoped_namespace("ws-audit", GraphNamespace::Application);

    // Tamper node content in SQLite AND update manifest.snapshot_sha256 + manifest_sha256 to match
    // the tampered snapshot, proving per-item content_sha256 recomputation still fails closed.
    {
        let conn = Connection::open(&db).expect("raw conn");
        let (id, meta): (String, String) = conn
            .query_row(
                "SELECT id, metadata FROM nodes WHERE namespace = ?1 AND type = 'class'",
                [&ns],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("class node");
        let mut v: Value = serde_json::from_str(&meta).expect("json");
        v["content"] = Value::String("FORGED_CONTENT".to_string());
        conn.execute(
            "UPDATE nodes SET metadata = ?1 WHERE id = ?2",
            [v.to_string(), id],
        )
        .expect("tamper node");
    }

    let forged_snap = store
        .load_snapshot(&ns, APP_SCOPE_VERSION)
        .expect("load forged")
        .expect("present");
    let mut forged_manifest = report.manifest.clone();
    forged_manifest.snapshot_sha256 = forged_snap.snapshot_digest();
    let forged_manifest = forged_manifest.with_computed_digest();
    store
        .publish_manifest(&forged_manifest)
        .expect("republish forged manifest");

    let res =
        retrieve_application_evidence(&store, "ws-audit", "rev-a1", "AuditService", 2, 20, &[])
            .expect("retrieve");
    assert_eq!(res.status, SourceStatus::Invalid);
    assert!(res.items.is_empty());

    let _ = fs::remove_file(&db);
}

#[test]
fn multibyte_utf8_after_punctuation_indexes_without_panic() {
    // Gage QA on #234: `&src[i..i + 2]` in tokenize_php panicked when ASCII punctuation
    // was immediately followed by a 3- or 4-byte UTF-8 character.
    let blade = "<div>\n    <h1>Caf\u{e9} \u{2014} Men\u{fc}</h1>\u{2014}dash\n    <p>Price: 5\u{20ac}; \u{1f600} done</p>;\u{20ac}\n    <span>;\u{1f600}</span>\n    <?php $label = \"a\\\u{20ac}b\"; ?>\u{2014}\n</div>\n";
    let php = "<?php\n\nnamespace App\\Services;\n\nclass UtfPunctService\n{\n    public function label(): string\n    {\n        $s = 'x\\\u{1f600}y';\n        return $s;\n    }\n}\u{2014}\n;\u{20ac}\n";
    let rust = "pub struct UtfPunctWorker {\n    pub size: usize,\n}\u{2014}\n\npub fn run_utf_punct() -> bool {\n    true\n}\n;\u{1f600}\n";

    // index_application with caller-supplied files, including uppercase extensions.
    let db = temp_path("utf8-punct", ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open");
    let files = vec![
        AppSourceFile {
            path: "resources/views/welcome.blade.php".to_string(),
            content: blade.to_string(),
        },
        AppSourceFile {
            path: "app/Services/UtfPunctService.PHP".to_string(),
            content: php.to_string(),
        },
        AppSourceFile {
            path: "src/utf_punct.RS".to_string(),
            content: rust.to_string(),
        },
    ];
    let report =
        index_application(&mut store, "ws-utf8", "rev-utf8-1", &files, "t1").expect("idx utf8");
    assert_eq!(report.stats.files_indexed, 3);

    let res = retrieve_application_evidence(
        &store,
        "ws-utf8",
        "rev-utf8-1",
        "UtfPunctService",
        2,
        20,
        &[],
    )
    .expect("retrieve php");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(
        res.items
            .iter()
            .any(|i| i.symbol == r"App\Services\UtfPunctService" && i.kind == "class"),
        "uppercase .PHP must still be extracted as PHP: {:?}",
        res.items.iter().map(|i| &i.symbol).collect::<Vec<_>>()
    );

    let res = retrieve_application_evidence(
        &store,
        "ws-utf8",
        "rev-utf8-1",
        "UtfPunctWorker",
        2,
        20,
        &[],
    )
    .expect("retrieve rust");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(
        res.items
            .iter()
            .any(|i| i.label == "UtfPunctWorker" && i.kind == "struct"),
        "uppercase .RS must still be extracted as Rust"
    );
    let _ = fs::remove_file(&db);

    // index_workspace_directory over real files on disk.
    let dir = temp_path("utf8-punct-dir", "");
    let db = temp_path("utf8-punct-dir-db", ".sqlite");
    fs::create_dir_all(dir.join("resources/views")).expect("mkdir views");
    fs::create_dir_all(dir.join("app/Services")).expect("mkdir app");
    fs::create_dir_all(dir.join("src")).expect("mkdir src");
    fs::write(dir.join("resources/views/welcome.blade.php"), blade).expect("write blade");
    fs::write(dir.join("app/Services/UtfPunctService.php"), php).expect("write php");
    fs::write(dir.join("src/utf_punct.rs"), rust).expect("write rust");

    let mut store = KnowledgeStore::open(&db).expect("open");
    let (report, _skipped) = index_workspace_directory(
        &mut store,
        "ws-utf8-dir",
        "rev-utf8-dir-1",
        &dir,
        &AppIndexConfig::default(),
        "t1",
    )
    .expect("index dir utf8");
    assert_eq!(report.stats.files_indexed, 3);

    let res = retrieve_application_evidence(
        &store,
        "ws-utf8-dir",
        "rev-utf8-dir-1",
        "UtfPunctService",
        2,
        20,
        &[],
    )
    .expect("retrieve dir php");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(
        res.items
            .iter()
            .any(|i| i.symbol == r"App\Services\UtfPunctService")
    );
    let res = retrieve_application_evidence(
        &store,
        "ws-utf8-dir",
        "rev-utf8-dir-1",
        "UtfPunctWorker",
        2,
        20,
        &[],
    )
    .expect("retrieve dir rust");
    assert_eq!(res.status, SourceStatus::Available);
    assert!(res.items.iter().any(|i| i.label == "UtfPunctWorker"));

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_file(&db);
}

fn php_file(path: &str, content: &str) -> AppSourceFile {
    AppSourceFile {
        path: path.to_string(),
        content: content.to_string(),
    }
}

/// Files that declare the classes the receiver-call tests point at.
fn receiver_target_files() -> Vec<AppSourceFile> {
    vec![
        php_file(
            "app/Contracts/Gateway.php",
            "<?php\nnamespace App\\Contracts;\ninterface Gateway\n{\n    public function charge(int $cents): void;\n}\n",
        ),
        php_file(
            "app/Actions/CancelOrder.php",
            "<?php\nnamespace App\\Actions;\nclass CancelOrder\n{\n    public function handle(): void {}\n}\n",
        ),
        php_file(
            "app/Actions/Notifier.php",
            "<?php\nnamespace App\\Actions;\nclass Notifier\n{\n    public function tell(): void {}\n    public function handle(): void {}\n}\n",
        ),
    ]
}

/// Indexes `source` with the target files and returns its call edges as
/// `(relation, from, to, resolution, reason)`.
fn call_edges(
    label: &str,
    path: &str,
    source: &str,
) -> Vec<(String, String, String, String, String)> {
    let db = temp_path(label, ".sqlite");
    let mut store = KnowledgeStore::open(&db).expect("open store");
    let mut files = receiver_target_files();
    files.push(php_file(path, source));
    index_application(&mut store, "ws", "rev-1", &files, "2026-12-23T18:00:00Z").expect("index");
    drop(store);

    let conn = Connection::open(&db).expect("open sqlite");
    let mut statement = conn
        .prepare("SELECT relation, metadata FROM edges ORDER BY relation, metadata")
        .expect("prepare");
    let edges = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .expect("query")
        .map(|row| {
            let (relation, metadata) = row.expect("row");
            let meta: Value = serde_json::from_str(&metadata).expect("metadata json");
            let text = |key: &str| meta[key].as_str().unwrap_or_default().to_string();
            (
                relation,
                text("from_key"),
                text("to_key"),
                text("resolution"),
                text("reason"),
            )
        })
        .filter(|(relation, ..)| matches!(relation.as_str(), "calls" | "tests" | "unresolved_call"))
        .collect();
    drop(statement);
    drop(conn);
    let _ = fs::remove_file(&db);
    edges
}

fn has_call(
    edges: &[(String, String, String, String, String)],
    relation: &str,
    from: &str,
    to: &str,
) -> bool {
    edges.iter().any(|(r, f, t, resolution, _)| {
        r == relation && f == from && t == to && resolution == "static"
    })
}

#[test]
fn calls_through_declared_receiver_types_resolve_to_the_declared_class() {
    let edges = call_edges(
        "receiver-typed",
        "app/Actions/PlaceOrder.php",
        r#"<?php

namespace App\Actions;

use App\Contracts\Gateway;
use Illuminate\Http\Request;

class PlaceOrder
{
    #[Locked]
    protected ?CancelOrder $cancel = null;

    public function __construct(private readonly Gateway $gateway, private Notifier|null $notifier) {}

    public function property(): void
    {
        $this->gateway->charge(100);
        $this->notifier?->tell();
        $this->cancel->handle();
    }

    public function parameter(CancelOrder $cancel, Request $request): void
    {
        $cancel->handle();
        $request->input('total');
    }

    public function container(): void
    {
        app(CancelOrder::class)->handle();
        resolve(Notifier::class)->tell();
        app()->make(\App\Contracts\Gateway::class)->charge(100);
    }

    public function local(): void
    {
        $cancel = new CancelOrder();
        $cancel->handle();
        (new Notifier)->tell();
        $gateway = $this->gateway;
        $gateway->charge(100);
    }

    public function closure(array $orders): void
    {
        array_map(fn (CancelOrder $item) => $item->handle(), $orders);
    }
}
"#,
    );
    let owner = r"App\Actions\PlaceOrder";
    for (method, target) in [
        ("property", r"App\Contracts\Gateway::charge"),
        ("property", r"App\Actions\Notifier::tell"),
        ("property", r"App\Actions\CancelOrder::handle"),
        ("parameter", r"App\Actions\CancelOrder::handle"),
        ("parameter", r"Illuminate\Http\Request::input"),
        ("container", r"App\Actions\CancelOrder::handle"),
        ("container", r"App\Actions\Notifier::tell"),
        ("container", r"App\Contracts\Gateway::charge"),
        ("local", r"App\Actions\CancelOrder::handle"),
        ("local", r"App\Actions\Notifier::tell"),
        ("local", r"App\Contracts\Gateway::charge"),
        ("closure", r"App\Actions\CancelOrder::handle"),
    ] {
        assert!(
            has_call(&edges, "calls", &format!("{owner}::{method}"), target),
            "missing {method} -> {target} in {edges:#?}"
        );
    }
    assert!(
        !edges
            .iter()
            .any(|(relation, ..)| relation == "unresolved_call"),
        "every receiver is declared: {edges:#?}"
    );
}

#[test]
fn calls_without_one_declared_receiver_class_are_recorded_as_unresolved() {
    let edges = call_edges(
        "receiver-unknown",
        "app/Actions/Guess.php",
        r#"<?php

namespace App\Actions;

class Guess
{
    private $untyped;

    private CancelOrder|Notifier $either;

    private CancelOrder $cancel;

    public function untypedProperty(): void { $this->untyped->handle(); }

    public function union(): void { $this->either->handle(); }

    public function untypedParameter($thing): void { $thing->handle(); }

    public function reassigned(CancelOrder $thing, bool $swap): void
    {
        if ($swap) {
            $thing = new Notifier();
        }
        $thing->handle();
    }

    public function iterated(CancelOrder $thing, array $things): void
    {
        foreach ($things as $thing) {
            $thing->handle();
        }
    }

    public function callable(callable $next): void { $next(); }

    public function chained(): void { $this->cancel->handle()->first()->second(); }
}
"#,
    );
    let unresolved: Vec<(&str, &str, &str)> = edges
        .iter()
        .filter(|(relation, ..)| relation == "unresolved_call")
        .map(|(_, from, to, resolution, reason)| {
            assert_eq!(resolution, "unresolved");
            (
                from.rsplit("::").next().unwrap(),
                to.rsplit(':').next().unwrap(),
                reason.as_str(),
            )
        })
        .collect();
    for expected in [
        ("untypedProperty", "handle", "untyped_receiver"),
        ("union", "handle", "untyped_receiver"),
        ("untypedParameter", "handle", "untyped_receiver"),
        ("reassigned", "handle", "untyped_receiver"),
        ("iterated", "handle", "untyped_receiver"),
        ("chained", "first", "call_result_receiver"),
        ("callable", "$next", "variable_function"),
    ] {
        assert!(
            unresolved.contains(&expected),
            "missing {expected:?} in {unresolved:#?}"
        );
    }
    assert_eq!(
        unresolved.len(),
        7,
        "one record per unread call: {unresolved:#?}"
    );

    let resolved: Vec<_> = edges
        .iter()
        .filter(|(relation, ..)| relation == "calls")
        .collect();
    assert_eq!(resolved.len(), 1, "no guessed targets: {resolved:#?}");
}

#[test]
fn pest_tests_link_to_the_methods_they_call() {
    let edges = call_edges(
        "receiver-pest",
        "tests/Feature/CancelOrderTest.php",
        r#"<?php

use App\Actions\CancelOrder;

it('cancels an order', function () {
    $cancel = app(CancelOrder::class);
    $cancel->handle();
    expect($cancel)->toBeObject()->and($cancel)->not->toBeNull();
});
"#,
    );
    assert!(
        has_call(
            &edges,
            "tests",
            "test:tests/Feature/CancelOrderTest.php:cancels an order",
            r"App\Actions\CancelOrder::handle"
        ),
        "{edges:#?}"
    );
    assert!(
        !edges
            .iter()
            .any(|(relation, ..)| relation == "unresolved_call"),
        "{edges:#?}"
    );
}

#[test]
fn inherited_method_calls_link_to_the_class_or_trait_that_declares_them() {
    let edges = call_edges(
        "receiver-inherited",
        "app/Actions/Refund.php",
        r#"<?php

namespace App\Actions;

trait WritesAudit
{
    protected function audit(): void {}
}

class BaseRefund
{
    protected function begin(): void {}

    protected function assertRefundable(): void {}

    protected function finish(): void {}
}

class Refund extends BaseRefund
{
    use WritesAudit;

    public function handle(): void
    {
        $this->begin();
        $this->audit();
        $this->assertRefundable();
        parent::finish();
        $this->missing();
    }
}
"#,
    );
    let from = r"App\Actions\Refund::handle";
    assert!(
        has_call(&edges, "calls", from, r"App\Actions\BaseRefund::begin"),
        "{edges:#?}"
    );
    assert!(
        has_call(&edges, "calls", from, r"App\Actions\WritesAudit::audit"),
        "{edges:#?}"
    );
    assert!(
        has_call(
            &edges,
            "calls",
            from,
            r"App\Actions\BaseRefund::assertRefundable"
        ),
        "{edges:#?}"
    );
    assert!(
        has_call(&edges, "calls", from, r"App\Actions\BaseRefund::finish"),
        "{edges:#?}"
    );
    assert!(
        edges.iter().any(|(_, f, to, resolution, _)| f == from
            && to == r"App\Actions\Refund::missing"
            && resolution == "unresolved"),
        "{edges:#?}"
    );
}

#[test]
fn heredoc_text_does_not_hide_the_code_after_it() {
    let edges = call_edges(
        "heredoc",
        "app/Actions/Prompt.php",
        r#"<?php

namespace App\Actions;

class Prompt
{
    public function __construct(private CancelOrder $cancel) {}

    public function text(): string
    {
        return trim(<<<'TEXT'
            Don't stop at an unmatched { or a quote.
            TEXT);
    }

    public function handle(): void
    {
        $this->cancel->handle();
    }
}
"#,
    );
    assert!(
        has_call(
            &edges,
            "calls",
            r"App\Actions\Prompt::handle",
            r"App\Actions\CancelOrder::handle"
        ),
        "{edges:#?}"
    );
}

#[test]
fn unnamed_classes_and_pest_closures_keep_their_calls() {
    let edges = call_edges(
        "anonymous",
        "database/migrations/create_orders.php",
        r#"<?php

use App\Actions\CancelOrder;
use Illuminate\Database\Migrations\Migration;

return new class extends Migration
{
    public function up(CancelOrder $cancel): void
    {
        $cancel->handle();
    }
};
"#,
    );
    assert!(
        has_call(
            &edges,
            "calls",
            "anonymous@database/migrations/create_orders.php:6::up",
            r"App\Actions\CancelOrder::handle"
        ),
        "{edges:#?}"
    );

    let edges = call_edges(
        "pest-this",
        "tests/Feature/OrderTest.php",
        "<?php\nit('orders', function () {\n    $this->post('/orders')->assertOk();\n});\n",
    );
    assert!(
        edges
            .iter()
            .any(|(relation, _, to, ..)| relation == "unresolved_call"
                && to == "unresolved:untyped_receiver:tests/Feature/OrderTest.php:L3:post"),
        "{edges:#?}"
    );
}
