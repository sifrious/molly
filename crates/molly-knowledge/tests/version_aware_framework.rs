use molly_knowledge::composer_lock::{summarize, summarize_detailed};
use molly_knowledge::framework_docs::{
    FrameworkDocEntry, check_docs_compatibility, index_framework_docs, retrieve_framework_docs,
};
use molly_knowledge::namespaces::{SourceStatus, VersionCompatibility};
use molly_knowledge::store::KnowledgeStore;

const LARAVEL_12_LOCK: &str = r#"{
    "packages": [
        {
            "name": "laravel/framework",
            "version": "v12.4.1",
            "source": { "type": "git", "reference": "1241abcdef1241abcdef1241abcdef1241abcdef" },
            "dist": { "type": "zip", "reference": "1241abcdef1241abcdef1241abcdef1241abcdef" }
        },
        {
            "name": "spatie/laravel-data",
            "version": "v4.11.0",
            "source": { "type": "git", "reference": "4110abcdef" }
        }
    ],
    "packages-dev": [
        {
            "name": "pestphp/pest",
            "version": "v3.7.4",
            "source": { "type": "git", "reference": "3740abcdef" }
        }
    ]
}"#;

const LARAVEL_12_LOCK_UPDATED: &str = r#"{
    "packages": [
        {
            "name": "laravel/framework",
            "version": "v12.4.1",
            "source": { "type": "git", "reference": "9999abcdef9999abcdef9999abcdef9999abcdef" }
        }
    ],
    "packages-dev": []
}"#;

const LARAVEL_13_LOCK: &str = r#"{
    "packages": [
        {
            "name": "laravel/framework",
            "version": "v13.0.2",
            "source": { "type": "git", "reference": "1302abcdef1302abcdef1302abcdef1302abcdef" }
        }
    ],
    "packages-dev": []
}"#;

fn laravel_12_docs() -> Vec<FrameworkDocEntry> {
    vec![FrameworkDocEntry {
        doc_key: "routing/middleware".to_string(),
        title: "Routing Middleware (Laravel 12)".to_string(),
        url_or_path: "docs/12.x/routing.md".to_string(),
        span: "L120-L165".to_string(),
        content: "In Laravel 12.x, register route middleware aliases in bootstrap/app.php via withMiddleware().".to_string(),
        license: "MIT".to_string(),
        acquired_at: "2026-12-18T22:00:00Z".to_string(),
        compatible_versions: vec!["12.x".to_string()],
        symbols: vec!["Illuminate\\Routing\\Router".to_string()],
    }]
}

fn laravel_13_docs() -> Vec<FrameworkDocEntry> {
    vec![FrameworkDocEntry {
        doc_key: "routing/middleware".to_string(),
        title: "Routing Middleware (Laravel 13)".to_string(),
        url_or_path: "docs/13.x/routing.md".to_string(),
        span: "L90-L140".to_string(),
        content: "In Laravel 13.x, routing middleware uses the v13 pipeline contract.".to_string(),
        license: "MIT".to_string(),
        acquired_at: "2026-12-18T22:00:00Z".to_string(),
        compatible_versions: vec!["13.x".to_string()],
        symbols: vec!["Illuminate\\Routing\\Router".to_string()],
    }]
}

#[test]
fn composer_lock_summary_and_detailed_pinning() {
    assert_eq!(
        summarize("not json").unwrap_err(),
        "COMPOSER_LOCK_INVALID: composer.lock is not valid JSON."
    );

    let summary = summarize(LARAVEL_12_LOCK).expect("valid lock");
    assert_eq!(summary.laravel.as_deref(), Some("12.4.1"));
    assert_eq!(summary.laravel_major.as_deref(), Some("12"));
    assert_eq!(summary.package_version("pestphp/pest"), Some("3.7.4"));
    assert_eq!(summary.lock_hash.len(), 64);

    let detailed = summarize_detailed(LARAVEL_12_LOCK).expect("detailed");
    let fw = detailed.get("laravel/framework").expect("framework");
    assert_eq!(fw.version, "12.4.1");
    assert_eq!(
        fw.source_reference.as_deref(),
        Some("1241abcdef1241abcdef1241abcdef1241abcdef")
    );
    assert!(!fw.dev);
    assert!(detailed.get("pestphp/pest").expect("pest").dev);
}

#[test]
fn version_aware_framework_selection() {
    assert_eq!(
        check_docs_compatibility("12.4.1", "12.x", &["12.x".to_string()]),
        VersionCompatibility::Supported
    );
    assert_eq!(
        check_docs_compatibility("12.4.1", "13.x", &["13.x".to_string()]),
        VersionCompatibility::Incompatible
    );
    assert_eq!(
        check_docs_compatibility("12.4.1", "12.x", &[]),
        VersionCompatibility::Unknown
    );

    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let lock_12 = summarize_detailed(LARAVEL_12_LOCK).expect("lock 12");
    let lock_13 = summarize_detailed(LARAVEL_13_LOCK).expect("lock 13");

    // 1. Reject indexing Laravel 13 docs against a locked Laravel 12 project (no silent fallback).
    let mismatch = index_framework_docs(
        &mut store,
        "ws-burdgen",
        &lock_12,
        "laravel/framework",
        "13.x",
        "docs-13-commit-abc",
        &laravel_13_docs(),
        "2026-12-18T23:00:00Z",
    );
    assert!(
        mismatch
            .unwrap_err()
            .message
            .starts_with("FRAMEWORK_VERSION_INCOMPATIBLE:")
    );

    // 2. Index compatible Laravel 12 docs for Laravel 12 lock and Laravel 13 docs for Laravel 13 lock.
    let m12 = index_framework_docs(
        &mut store,
        "ws-burdgen",
        &lock_12,
        "laravel/framework",
        "12.x",
        "docs-12-commit-111",
        &laravel_12_docs(),
        "2026-12-18T23:00:00Z",
    )
    .expect("index 12");
    assert!(m12.verify_digest());

    let m13 = index_framework_docs(
        &mut store,
        "ws-burdgen",
        &lock_13,
        "laravel/framework",
        "13.x",
        "docs-13-commit-222",
        &laravel_13_docs(),
        "2026-12-18T23:00:00Z",
    )
    .expect("index 13");
    assert!(m13.verify_digest());

    // 3. Querying with Laravel 12 lock returns ONLY Laravel 12 docs with exact provenance.
    let r12 = retrieve_framework_docs(
        &store,
        "ws-burdgen",
        &lock_12,
        "laravel/framework",
        "middleware",
        2,
        20,
    )
    .expect("retrieve 12");
    assert_eq!(r12.status, SourceStatus::Available);
    assert_eq!(r12.compatibility, VersionCompatibility::Supported);
    assert_eq!(r12.installed_version.as_deref(), Some("12.4.1"));
    assert_eq!(r12.docs_revision.as_deref(), Some("docs-12-commit-111"));
    assert_eq!(r12.items.len(), 1);
    assert!(r12.items[0].content.contains("Laravel 12.x"));
    assert!(!r12.items[0].content.contains("Laravel 13.x"));
    assert_eq!(r12.items[0].lock_hash, lock_12.lock_hash);
    assert_eq!(r12.items[0].content_sha256.len(), 64);

    // 4. Changed composer.lock rejects stale manifest explicitly.
    let lock_12_changed = summarize_detailed(LARAVEL_12_LOCK_UPDATED).expect("lock changed");
    let stale = retrieve_framework_docs(
        &store,
        "ws-burdgen",
        &lock_12_changed,
        "laravel/framework",
        "middleware",
        2,
        20,
    )
    .expect("retrieve stale");
    assert_eq!(stale.status, SourceStatus::Stale);
    assert!(stale.items.is_empty());

    // 5. Missing compatible docs for an installed package reports Missing/MissingDocs (no fallback).
    let missing_docs = retrieve_framework_docs(
        &store,
        "ws-burdgen",
        &lock_12,
        "spatie/laravel-data",
        "data",
        2,
        20,
    )
    .expect("retrieve missing docs");
    assert_eq!(missing_docs.status, SourceStatus::Missing);
    assert_eq!(
        missing_docs.compatibility,
        VersionCompatibility::MissingDocs
    );
    assert!(missing_docs.items.is_empty());

    // 6. Foreign workspace cannot see ws-burdgen's manifest.
    let foreign = retrieve_framework_docs(
        &store,
        "ws-other",
        &lock_12,
        "laravel/framework",
        "middleware",
        2,
        20,
    )
    .expect("retrieve foreign");
    assert_eq!(foreign.status, SourceStatus::Missing);
    assert!(foreign.items.is_empty());
}
