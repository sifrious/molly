//! Exact-version framework documentation ingestion and retrieval (MME-9513 / Slice A).
//!
//! Pins documentation snapshots to exact `composer.lock` package versions and documented
//! docs releases/revisions. Never silently falls back to newer or incompatible docs (for
//! example, Laravel 13.x docs are explicitly rejected for a locked Laravel 12.x project).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::composer_lock::DetailedLockSummary;
use crate::evidence::{EvidenceItem, EvidenceSourceRef};
use crate::graph_query::GraphQuery;
use crate::graph_snapshot::GraphSnapshot;
use crate::laravel_version::major_from_version;
use crate::namespaces::{
    GraphNamespace, SourceManifest, SourceStatus, VersionCompatibility, scoped_namespace,
};
use crate::record_ids::{node_id, source_id};
use crate::store::{KnowledgeStore, StoreError};

/// One curated official documentation page/section entry ready for exact-version indexing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameworkDocEntry {
    pub doc_key: String,
    pub title: String,
    pub url_or_path: String,
    pub span: String,
    pub content: String,
    pub license: String,
    pub acquired_at: String,
    /// Documented compatible version prefixes (e.g. `["12."]` or `["12.4.1"]`).
    /// Must explicitly match the installed package version; empty means unverified/unsupported.
    pub compatible_versions: Vec<String>,
    /// Framework symbols/seams described by this doc span (e.g. `["Illuminate\\Routing\\Router"]`).
    pub symbols: Vec<String>,
}

/// A cited framework documentation item returned by exact-version retrieval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameworkEvidence {
    pub node_id: String,
    pub doc_key: String,
    pub title: String,
    pub package_name: String,
    pub package_version: String,
    pub docs_release: String,
    pub docs_revision: String,
    pub url_or_path: String,
    pub span: String,
    pub content: String,
    pub content_sha256: String,
    pub source_id: String,
    pub lock_hash: String,
}

impl FrameworkEvidence {
    /// Converts into a canonical v2 `EvidenceItem` for the shared evidence compiler.
    pub fn to_evidence_item(
        &self,
        selection_reason: impl Into<String>,
        mandatory: bool,
    ) -> EvidenceItem {
        EvidenceItem {
            id: format!(
                "framework:{}@{}:{}",
                self.package_name, self.package_version, self.doc_key
            ),
            namespace: GraphNamespace::Framework,
            kind: "framework_doc".to_string(),
            mandatory,
            source: EvidenceSourceRef {
                id: self.source_id.clone(),
                revision: self.docs_revision.clone(),
                span: format!("{}:{}", self.url_or_path, self.span),
                sha256: self.content_sha256.clone(),
            },
            selection_reason: selection_reason.into(),
            content: self.content.clone(),
        }
    }
}

/// Result of exact-version framework documentation retrieval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameworkRetrievalResult {
    pub status: SourceStatus,
    pub compatibility: VersionCompatibility,
    pub package_name: String,
    pub installed_version: Option<String>,
    pub lock_hash: String,
    pub docs_revision: Option<String>,
    pub manifest_sha256: Option<String>,
    pub items: Vec<FrameworkEvidence>,
    pub truncated: bool,
    pub reason: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn invalid_content(
    manifest: &SourceManifest,
    package_name: &str,
    installed_version: &str,
    lock: &DetailedLockSummary,
    workspace_id: &str,
    detail: String,
) -> FrameworkRetrievalResult {
    FrameworkRetrievalResult {
        status: SourceStatus::Invalid,
        compatibility: VersionCompatibility::Unknown,
        package_name: package_name.to_string(),
        installed_version: Some(installed_version.to_string()),
        lock_hash: lock.lock_hash.clone(),
        docs_revision: manifest.docs_revision.clone(),
        manifest_sha256: Some(manifest.manifest_sha256.clone()),
        items: Vec::new(),
        truncated: false,
        reason: format!(
            "Stored framework evidence for '{package_name}@{installed_version}' in workspace '{workspace_id}' failed content verification: {detail}."
        ),
    }
}

/// Canonical SQLite `version` key for a locked package in the `framework` namespace.
pub fn framework_scope_version(package_name: &str, exact_version: &str) -> String {
    format!("{package_name}@{exact_version}")
}

/// Checks whether a documented `docs_release` and explicit `compatible_versions` list match
/// the installed `exact_version` without silent cross-major or newest-docs fallback.
pub fn check_docs_compatibility(
    installed_version: &str,
    docs_release: &str,
    compatible_versions: &[String],
) -> VersionCompatibility {
    if compatible_versions.is_empty() {
        return VersionCompatibility::Unknown;
    }
    // A missing or unversioned docs release cannot establish compatibility; never skip the
    // major-version check and fall through to pattern matching.
    if docs_release.trim().is_empty() {
        return VersionCompatibility::Unknown;
    }
    let installed_major = major_from_version(installed_version);
    let Some(docs_major) = major_from_version(docs_release) else {
        return VersionCompatibility::Unknown;
    };
    if let Some(installed_major) = installed_major
        && installed_major != docs_major
    {
        return VersionCompatibility::Incompatible;
    }

    let matched = compatible_versions.iter().any(|pattern| {
        if pattern == installed_version {
            return true;
        }
        if let Some(prefix) = pattern.strip_suffix(".x") {
            return installed_version == prefix
                || installed_version.starts_with(&format!("{prefix}."));
        }
        if pattern.ends_with('.') {
            return installed_version.starts_with(pattern);
        }
        false
    });

    if matched {
        VersionCompatibility::Supported
    } else {
        VersionCompatibility::Incompatible
    }
}

/// Indexes curated framework documentation entries for one locked package into `KnowledgeStore`.
///
/// Fails closed if the package is not present in `lock`, or if any entry's documented
/// compatibility does not support the exact installed version.
#[allow(clippy::too_many_arguments)]
pub fn index_framework_docs(
    store: &mut KnowledgeStore,
    workspace_id: &str,
    lock: &DetailedLockSummary,
    package_name: &str,
    docs_release: &str,
    docs_revision: &str,
    entries: &[FrameworkDocEntry],
    observed_at: &str,
) -> Result<SourceManifest, StoreError> {
    let locked = lock.get(package_name).ok_or_else(|| {
        StoreError::from(format!(
            "FRAMEWORK_PACKAGE_MISSING: Package '{package_name}' is not present in composer.lock."
        ))
    })?;

    if entries.is_empty() {
        return Err(StoreError::from(format!(
            "FRAMEWORK_DOCS_MISSING: No documentation entries supplied for '{package_name}@{}'.",
            locked.version
        )));
    }

    for entry in entries {
        let compat =
            check_docs_compatibility(&locked.version, docs_release, &entry.compatible_versions);
        if compat != VersionCompatibility::Supported {
            return Err(StoreError::from(format!(
                "FRAMEWORK_VERSION_INCOMPATIBLE: Docs release '{docs_release}' for '{}' is {:?} with installed '{package_name}@{}'.",
                entry.doc_key, compat, locked.version
            )));
        }
    }

    if workspace_id.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_SCOPE_INVALID: Framework docs indexing requires a workspace id.".to_string(),
        ));
    }
    let ns_owned = scoped_namespace(workspace_id, GraphNamespace::Framework);
    let ns = ns_owned.as_str();
    let scope_version = framework_scope_version(package_name, &locked.version);

    let mut sources: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut edges: Vec<Value> = Vec::new();

    // Lockfile provenance source & package_version root node.
    let lock_src_key = format!("composer.lock:{package_name}@{}", locked.version);
    let lock_src_id = source_id(ns, &scope_version, "composer_lock", &lock_src_key);
    sources.push(json!({
        "namespace": ns,
        "version": scope_version,
        "type": "composer_lock",
        "key": lock_src_key,
        "title": format!("{package_name}@{}", locked.version),
        "location": "composer.lock",
        "revision": locked.source_reference.clone().or_else(|| locked.dist_reference.clone()),
        "digest": lock.lock_hash,
        "metadata": {
            "package_name": package_name,
            "package_version": locked.version,
            "source_reference": locked.source_reference,
            "dist_reference": locked.dist_reference,
            "dev": locked.dev,
        },
    }));

    let pkg_node_id = node_id(ns, &scope_version, "package_version", &scope_version);
    nodes.push(json!({
        "namespace": ns,
        "version": scope_version,
        "type": "package_version",
        "key": scope_version,
        "label": format!("{package_name} {}", locked.version),
        "source_ids": [lock_src_id],
        "metadata": {
            "package_name": package_name,
            "package_version": locked.version,
            "docs_release": docs_release,
            "docs_revision": docs_revision,
            "lock_hash": lock.lock_hash,
        },
    }));

    let mut symbol_node_ids: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();

    for entry in entries {
        let content_sha256 = sha256_hex(entry.content.as_bytes());
        let doc_src_id = source_id(ns, &scope_version, "framework_doc", &entry.doc_key);
        sources.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "framework_doc",
            "key": entry.doc_key,
            "title": entry.title,
            "location": entry.url_or_path,
            "revision": docs_revision,
            "digest": content_sha256,
            "metadata": {
                "package_name": package_name,
                "package_version": locked.version,
                "docs_release": docs_release,
                "docs_revision": docs_revision,
                "span": entry.span,
                "license": entry.license,
                "acquired_at": entry.acquired_at,
                "compatible_versions": entry.compatible_versions,
            },
        }));

        let doc_node_id = node_id(ns, &scope_version, "doc_span", &entry.doc_key);
        nodes.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "doc_span",
            "key": entry.doc_key,
            "label": entry.title,
            "source_ids": [doc_src_id],
            "metadata": {
                "package_name": package_name,
                "package_version": locked.version,
                "docs_release": docs_release,
                "docs_revision": docs_revision,
                "url_or_path": entry.url_or_path,
                "span": entry.span,
                "content": entry.content,
                "content_sha256": content_sha256,
                "source_id": doc_src_id,
                "lock_hash": lock.lock_hash,
            },
        }));

        edges.push(json!({
            "namespace": ns,
            "version": scope_version,
            "relation": "documents_package",
            "from": doc_node_id,
            "to": pkg_node_id,
            "source_ids": [doc_src_id, lock_src_id],
            "metadata": {
                "compatibility": VersionCompatibility::Supported.as_str(),
            },
        }));

        for sym in &entry.symbols {
            let sym_node_id = if let Some(existing) = symbol_node_ids.get(sym) {
                existing.clone()
            } else {
                let id = node_id(ns, &scope_version, "framework_symbol", sym);
                nodes.push(json!({
                    "namespace": ns,
                    "version": scope_version,
                    "type": "framework_symbol",
                    "key": sym,
                    "label": sym,
                    "source_ids": [doc_src_id],
                    "metadata": {
                        "package_name": package_name,
                        "package_version": locked.version,
                    },
                }));
                edges.push(json!({
                    "namespace": ns,
                    "version": scope_version,
                    "relation": "contains_symbol",
                    "from": pkg_node_id,
                    "to": id,
                    "source_ids": [doc_src_id, lock_src_id],
                    "metadata": {},
                }));
                symbol_node_ids.insert(sym.clone(), id.clone());
                id
            };

            edges.push(json!({
                "namespace": ns,
                "version": scope_version,
                "relation": "describes_symbol",
                "from": doc_node_id,
                "to": sym_node_id,
                "source_ids": [doc_src_id],
                "metadata": {},
            }));
        }
    }

    let snapshot = GraphSnapshot::new(ns, &scope_version, sources, nodes, edges)?;
    let snapshot_sha256 = snapshot.snapshot_digest();

    let manifest = SourceManifest {
        workspace_id: workspace_id.to_string(),
        namespace: GraphNamespace::Framework,
        scope_version,
        revision: docs_revision.to_string(),
        lock_hash: Some(lock.lock_hash.clone()),
        package_name: Some(package_name.to_string()),
        package_version: Some(locked.version.clone()),
        docs_revision: Some(docs_revision.to_string()),
        compatibility: VersionCompatibility::Supported,
        observed_at: observed_at.to_string(),
        watermark: locked
            .source_reference
            .clone()
            .or_else(|| locked.dist_reference.clone()),
        status: SourceStatus::Available,
        snapshot_sha256,
        manifest_sha256: String::new(),
        metadata: json!({
            "docs_release": docs_release,
            "entry_count": entries.len(),
        }),
    }
    .with_computed_digest();

    store.publish_snapshot_with_manifest(&snapshot, &manifest)?;
    Ok(manifest)
}

/// Retrieves exact-version framework documentation from `KnowledgeStore` against a frozen
/// `composer.lock`. Rejects missing, stale-lock, or incompatible docs explicitly without
/// ever falling back to another version's docs.
///
/// The manifest, snapshot and graph query reads run inside `store.with_consistent_read`, so a
/// concurrent publication cannot mix generations within one retrieval.
pub fn retrieve_framework_docs(
    store: &KnowledgeStore,
    workspace_id: &str,
    lock: &DetailedLockSummary,
    package_name: &str,
    concept: &str,
    depth: i64,
    limit: i64,
) -> Result<FrameworkRetrievalResult, StoreError> {
    store.with_consistent_read(|pinned| {
        retrieve_framework_docs_pinned(
            pinned,
            workspace_id,
            lock,
            package_name,
            concept,
            depth,
            limit,
        )
    })
}

fn retrieve_framework_docs_pinned(
    store: &KnowledgeStore,
    workspace_id: &str,
    lock: &DetailedLockSummary,
    package_name: &str,
    concept: &str,
    depth: i64,
    limit: i64,
) -> Result<FrameworkRetrievalResult, StoreError> {
    let Some(locked) = lock.get(package_name) else {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Missing,
            compatibility: VersionCompatibility::MissingDocs,
            package_name: package_name.to_string(),
            installed_version: None,
            lock_hash: lock.lock_hash.clone(),
            docs_revision: None,
            manifest_sha256: None,
            items: Vec::new(),
            truncated: false,
            reason: format!("Package '{package_name}' is not installed in frozen composer.lock."),
        });
    };

    if workspace_id.trim().is_empty() {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Unauthorized,
            compatibility: VersionCompatibility::Unknown,
            package_name: package_name.to_string(),
            installed_version: Some(locked.version.clone()),
            lock_hash: lock.lock_hash.clone(),
            docs_revision: None,
            manifest_sha256: None,
            items: Vec::new(),
            truncated: false,
            reason: "Framework docs retrieval requires a workspace id.".to_string(),
        });
    }
    let graph_namespace = scoped_namespace(workspace_id, GraphNamespace::Framework);
    let scope_version = framework_scope_version(package_name, &locked.version);
    let Some(manifest) =
        store.get_manifest(workspace_id, GraphNamespace::Framework, &scope_version)?
    else {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Missing,
            compatibility: VersionCompatibility::MissingDocs,
            package_name: package_name.to_string(),
            installed_version: Some(locked.version.clone()),
            lock_hash: lock.lock_hash.clone(),
            docs_revision: None,
            manifest_sha256: None,
            items: Vec::new(),
            truncated: false,
            reason: format!(
                "No compatible framework docs manifest indexed for '{package_name}@{}'; refusing version fallback.",
                locked.version
            ),
        });
    };

    if !manifest.verify_digest() {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Invalid,
            compatibility: VersionCompatibility::Unknown,
            package_name: package_name.to_string(),
            installed_version: Some(locked.version.clone()),
            lock_hash: lock.lock_hash.clone(),
            docs_revision: manifest.docs_revision.clone(),
            manifest_sha256: Some(manifest.manifest_sha256.clone()),
            items: Vec::new(),
            truncated: false,
            reason: "Framework manifest digest verification failed.".to_string(),
        });
    }

    if manifest.compatibility != VersionCompatibility::Supported {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Unsupported,
            compatibility: manifest.compatibility,
            package_name: package_name.to_string(),
            installed_version: Some(locked.version.clone()),
            lock_hash: lock.lock_hash.clone(),
            docs_revision: manifest.docs_revision.clone(),
            manifest_sha256: Some(manifest.manifest_sha256.clone()),
            items: Vec::new(),
            truncated: false,
            reason: format!(
                "Indexed framework docs for '{package_name}@{}' have compatibility {:?}; refusing substitution.",
                locked.version, manifest.compatibility
            ),
        });
    }

    if manifest.lock_hash.as_deref() != Some(lock.lock_hash.as_str()) {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Stale,
            compatibility: manifest.compatibility,
            package_name: package_name.to_string(),
            installed_version: Some(locked.version.clone()),
            lock_hash: lock.lock_hash.clone(),
            docs_revision: manifest.docs_revision.clone(),
            manifest_sha256: Some(manifest.manifest_sha256.clone()),
            items: Vec::new(),
            truncated: false,
            reason: format!(
                "Framework docs manifest lock_hash '{}' does not match current frozen composer.lock '{}'.",
                manifest.lock_hash.as_deref().unwrap_or("<none>"),
                lock.lock_hash
            ),
        });
    }

    // Verify the stored snapshot still matches the digest pinned by this workspace's manifest.
    // A manifest whose snapshot rows are gone reads as Missing; any digest mismatch is Invalid.
    let live_snapshot = match store.load_snapshot(&graph_namespace, &scope_version) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            return Ok(FrameworkRetrievalResult {
                status: SourceStatus::Invalid,
                compatibility: VersionCompatibility::Unknown,
                package_name: package_name.to_string(),
                installed_version: Some(locked.version.clone()),
                lock_hash: lock.lock_hash.clone(),
                docs_revision: manifest.docs_revision.clone(),
                manifest_sha256: Some(manifest.manifest_sha256.clone()),
                items: Vec::new(),
                truncated: false,
                reason: format!(
                    "Stored framework snapshot for '{package_name}@{}' in workspace '{workspace_id}' could not be validated: {}",
                    locked.version, err.message
                ),
            });
        }
    };
    let Some(live_snapshot) = live_snapshot else {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Missing,
            compatibility: VersionCompatibility::MissingDocs,
            package_name: package_name.to_string(),
            installed_version: Some(locked.version.clone()),
            lock_hash: lock.lock_hash.clone(),
            docs_revision: manifest.docs_revision.clone(),
            manifest_sha256: Some(manifest.manifest_sha256.clone()),
            items: Vec::new(),
            truncated: false,
            reason: format!(
                "Framework docs manifest for '{package_name}@{}' in workspace '{workspace_id}' has no stored snapshot; source is missing.",
                locked.version
            ),
        });
    };
    let live_digest = live_snapshot.snapshot_digest();
    if live_digest != manifest.snapshot_sha256 {
        return Ok(FrameworkRetrievalResult {
            status: SourceStatus::Invalid,
            compatibility: VersionCompatibility::Unknown,
            package_name: package_name.to_string(),
            installed_version: Some(locked.version.clone()),
            lock_hash: lock.lock_hash.clone(),
            docs_revision: manifest.docs_revision.clone(),
            manifest_sha256: Some(manifest.manifest_sha256.clone()),
            items: Vec::new(),
            truncated: false,
            reason: format!(
                "Stored framework snapshot digest '{live_digest}' does not match manifest snapshot_sha256 '{}' for '{package_name}@{}' in workspace '{workspace_id}'.",
                manifest.snapshot_sha256, locked.version
            ),
        });
    }

    let query = GraphQuery::new(&graph_namespace, &scope_version, concept, depth, limit, &[])?;
    let result = store.query(&query)?;

    let mut items = Vec::new();
    for node in &result.nodes {
        if node.get("type").and_then(Value::as_str) != Some("doc_span") {
            continue;
        }
        let meta = node.get("metadata").and_then(Value::as_object);
        let Some(meta) = meta else {
            return Ok(invalid_content(
                &manifest,
                package_name,
                &locked.version,
                lock,
                workspace_id,
                "doc_span node has no metadata object".to_string(),
            ));
        };
        let doc_key = node["key"].as_str().unwrap_or_default();
        let Some(content) = meta.get("content").and_then(Value::as_str) else {
            return Ok(invalid_content(
                &manifest,
                package_name,
                &locked.version,
                lock,
                workspace_id,
                format!("doc '{doc_key}' has no stored content"),
            ));
        };
        let stored_sha = meta
            .get("content_sha256")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let actual_sha = sha256_hex(content.as_bytes());
        if stored_sha != actual_sha {
            return Ok(invalid_content(
                &manifest,
                package_name,
                &locked.version,
                lock,
                workspace_id,
                format!(
                    "doc '{doc_key}' content_sha256 '{stored_sha}' does not match recomputed content digest '{actual_sha}'"
                ),
            ));
        }
        items.push(FrameworkEvidence {
            node_id: node["id"].as_str().unwrap_or_default().to_string(),
            doc_key: node["key"].as_str().unwrap_or_default().to_string(),
            title: node["label"].as_str().unwrap_or_default().to_string(),
            package_name: meta
                .get("package_name")
                .and_then(Value::as_str)
                .unwrap_or(package_name)
                .to_string(),
            package_version: meta
                .get("package_version")
                .and_then(Value::as_str)
                .unwrap_or(&locked.version)
                .to_string(),
            docs_release: meta
                .get("docs_release")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            docs_revision: meta
                .get("docs_revision")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            url_or_path: meta
                .get("url_or_path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            span: meta
                .get("span")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            content: meta
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            content_sha256: meta
                .get("content_sha256")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            source_id: meta
                .get("source_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            lock_hash: meta
                .get("lock_hash")
                .and_then(Value::as_str)
                .unwrap_or(&lock.lock_hash)
                .to_string(),
        });
    }

    Ok(FrameworkRetrievalResult {
        status: SourceStatus::Available,
        compatibility: VersionCompatibility::Supported,
        package_name: package_name.to_string(),
        installed_version: Some(locked.version.clone()),
        lock_hash: lock.lock_hash.clone(),
        docs_revision: manifest.docs_revision.clone(),
        manifest_sha256: Some(manifest.manifest_sha256.clone()),
        items,
        truncated: result.truncated,
        reason: format!(
            "Retrieved exact-version framework evidence for '{package_name}@{}'.",
            locked.version
        ),
    })
}
