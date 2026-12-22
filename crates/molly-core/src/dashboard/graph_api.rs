//! Three-graph retrieval and code representation API for the Molly dashboard.
//!
//! Wires `molly-core serve` directly to `molly-knowledge`:
//! - `GET /api/graph/overview` — reads namespaces, manifests, nodes, and edges from `.molly/knowledge.sqlite`
//! - `POST /api/graph/index` — runs `molly_knowledge::app_index::index_workspace_directory` on a workspace
//! - `POST /api/graph/pack` — compiles a live three-graph `EvidencePack` via `molly_knowledge::compiler::compile_evidence`

use molly_redaction::Redactor;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use molly_knowledge::app_index::{
    AppIndexConfig, index_workspace_directory, is_secret_or_sensitive_path,
};
use molly_knowledge::citation_check::content_sha256;
use molly_knowledge::compiler::{CompilePolicy, CompileRequest, ScopeGrant, compile_evidence};
use molly_knowledge::composer_lock::summarize_detailed;
use molly_knowledge::evidence::EvidenceMode;
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::namespaces::GraphNamespace;
use molly_knowledge::store::KnowledgeStore;
use molly_knowledge::work_graph::VerificationVerdict;
use molly_knowledge::work_graph::{
    CheckOutcome, VerificationReceipt, WorkItem, WorkItemStatus, WorkSnapshotInput,
    index_work_graph,
};
use serde_json::{Value, json};

/// Return a rich overview of all three graphs (`framework`, `application`, `work`) from the
/// SQLite knowledge store, including manifests, node/edge counts, code-symbol breakdown, and
/// a bounded visualizable graph slice.
#[must_use]
pub fn overview(store_path: &Path, workspace_filter: Option<&str>, limit: usize) -> Value {
    let limit = limit.clamp(10, 200);
    if !store_path.is_file() {
        return json!({
            "exists": false,
            "store_path": store_path.display().to_string(),
            "workspaces": [],
            "manifests": [],
            "namespaces": {
                "framework": {"nodes": 0, "edges": 0},
                "application": {"nodes": 0, "edges": 0},
                "work": {"nodes": 0, "edges": 0}
            },
            "symbol_kinds": {},
            "nodes": [],
            "edges": [],
            "truncated": false,
            "hint": "No knowledge store exists at this path yet. Click 'Index Workspace Code' to build the application code graph."
        });
    }

    let Ok(store) = KnowledgeStore::open(store_path) else {
        return json!({
            "exists": true,
            "store_path": store_path.display().to_string(),
            "error": "Could not open knowledge SQLite store.",
            "nodes": [],
            "edges": []
        });
    };

    // Discover namespaces & versions from snapshots/nodes via KnowledgeStore public API + SQLite manifests.
    // KnowledgeStore::open already migrated schema; query manifests for known workspaces.
    let workspaces = discover_workspaces(store_path);
    let active_workspace = workspace_filter
        .filter(|w| !w.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| workspaces.first().cloned());

    let mut manifests_json = Vec::new();
    let mut ns_counts: BTreeMap<String, (usize, usize)> = BTreeMap::from([
        ("framework".to_owned(), (0, 0)),
        ("application".to_owned(), (0, 0)),
        ("work".to_owned(), (0, 0)),
    ]);
    let mut all_nodes: Vec<Value> = Vec::new();
    let mut all_edges: Vec<Value> = Vec::new();
    let mut included_ids: HashSet<String> = HashSet::new();
    let mut symbol_kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut truncated = false;

    let mut scopes_to_load: Vec<(String, String, String)> = Vec::new();
    if let Some(ws) = &active_workspace {
        if let Ok(manifests) = store.list_manifests(ws) {
            for m in manifests {
                let ns_prefix = m.namespace.as_str().to_owned();
                let full_ns = format!("{ns_prefix}:{}", m.workspace_id);
                manifests_json.push(json!({
                    "workspace_id": m.workspace_id,
                    "namespace": ns_prefix,
                    "full_namespace": full_ns,
                    "scope_version": m.scope_version,
                    "revision": m.revision,
                    "status": format!("{:?}", m.status),
                    "observed_at": m.observed_at,
                    "manifest_sha256": m.manifest_sha256,
                }));
                scopes_to_load.push((ns_prefix, full_ns, m.scope_version));
            }
        }
    }

    // Also discover any raw (namespace, version) pairs stored without a manifest (e.g. legacy PHP project graph).
    for (full_ns, ver) in discover_raw_scopes(store_path) {
        if !scopes_to_load
            .iter()
            .any(|(_, n, v)| n == &full_ns && v == &ver)
        {
            let prefix = full_ns
                .split(':')
                .next()
                .map(|p| match p {
                    "framework" | "application" | "work" => p.to_owned(),
                    _ => "work".to_owned(),
                })
                .unwrap_or_else(|| "work".to_owned());
            scopes_to_load.push((prefix, full_ns, ver));
        }
    }

    let per_scope_cap = (limit / scopes_to_load.len().max(1)).clamp(15, 80);

    for (ns_kind, full_ns, ver) in &scopes_to_load {
        if let Ok(counts) = store.counts(full_ns, ver) {
            let entry = ns_counts.entry(ns_kind.clone()).or_insert((0, 0));
            entry.0 += counts.nodes;
            entry.1 += counts.edges;
        }
        if let Ok(Some(snapshot)) = store.load_snapshot(full_ns, ver) {
            let mut ranked = snapshot.nodes.clone();
            ranked.sort_by_key(|n| node_priority(n["type"].as_str().unwrap_or_default()));
            if ranked.len() > per_scope_cap {
                truncated = true;
            }
            for node in ranked.into_iter().take(per_scope_cap) {
                if all_nodes.len() >= limit {
                    truncated = true;
                    break;
                }
                let ty = node["type"].as_str().unwrap_or("unknown").to_owned();
                *symbol_kinds.entry(ty.clone()).or_insert(0) += 1;
                let key = node["key"].as_str().unwrap_or_default();
                let id = node["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        molly_knowledge::record_ids::node_id(full_ns, ver, &ty, key)
                    });
                if included_ids.insert(id.clone()) {
                    let mut enriched = node.clone();
                    if let Some(obj) = enriched.as_object_mut() {
                        obj.insert("id".to_owned(), json!(id));
                        obj.insert("graph_namespace".to_owned(), json!(ns_kind));
                        obj.insert("full_namespace".to_owned(), json!(full_ns));
                        obj.insert("scope_version".to_owned(), json!(ver));
                    }
                    all_nodes.push(enriched);
                }
            }
            for edge in snapshot.edges {
                let from = edge["from"].as_str().unwrap_or_default();
                let to = edge["to"].as_str().unwrap_or_default();
                if included_ids.contains(from) && included_ids.contains(to) {
                    let mut enriched = edge.clone();
                    if let Some(obj) = enriched.as_object_mut() {
                        obj.insert("graph_namespace".to_owned(), json!(ns_kind));
                    }
                    all_edges.push(enriched);
                }
            }
        }
    }

    let namespaces_obj: HashMap<String, Value> = ns_counts
        .into_iter()
        .map(|(k, (n, e))| (k, json!({"nodes": n, "edges": e})))
        .collect();

    json!({
        "exists": true,
        "store_path": store_path.display().to_string(),
        "workspaces": workspaces,
        "active_workspace": active_workspace,
        "manifests": manifests_json,
        "namespaces": namespaces_obj,
        "symbol_kinds": symbol_kinds,
        "nodes": all_nodes,
        "edges": all_edges,
        "truncated": truncated
    })
}

fn node_priority(ty: &str) -> u8 {
    match ty {
        "blocker" | "task" => 0,
        "file" => 1,
        "controller" | "model" | "struct" | "enum" | "trait" | "class" | "interface" => 2,
        "route" | "framework_seam" | "binding" => 3,
        "function" | "method" => 4,
        "run" | "verifier_evidence" => 5,
        _ => 6,
    }
}

fn discover_workspaces(store_path: &Path) -> Vec<String> {
    let Ok(conn) = rusqlite::Connection::open(store_path) else {
        return Vec::new();
    };
    let mut set = BTreeSet::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT DISTINCT workspace_id FROM source_manifests ORDER BY workspace_id")
    {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for row in rows.flatten() {
                set.insert(row);
            }
        }
    }
    set.into_iter().collect()
}

fn discover_raw_scopes(store_path: &Path) -> Vec<(String, String)> {
    let Ok(conn) = rusqlite::Connection::open(store_path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT DISTINCT namespace, version FROM nodes ORDER BY namespace, version LIMIT 30",
    ) {
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for row in rows.flatten() {
                out.push(row);
            }
        }
    }
    out
}

/// Index a workspace directory into the application code graph of `store_path`.
///
/// # Errors
///
/// Returns an error message when the directory cannot be read or indexing fails.
pub fn index_workspace(
    store_path: &Path,
    workspace_dir: &Path,
    workspace_id: &str,
) -> Result<Value, String> {
    if !workspace_dir.is_dir() {
        return Err(format!(
            "Workspace directory does not exist: {}",
            workspace_dir.display()
        ));
    }
    let workspace_id = if workspace_id.trim().is_empty() {
        workspace_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
            .to_owned()
    } else {
        workspace_id.trim().to_owned()
    };

    if let Some(parent) = store_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create store parent: {e}"))?;
    }
    let mut store = KnowledgeStore::open(store_path).map_err(|e| e.to_string())?;
    let revision = git_head(workspace_dir).unwrap_or_else(|| "working-tree".to_owned());
    let observed_at = format!("{}", molly_run::custom_steps::now_ms());
    let config = AppIndexConfig::default();

    let (report, skipped) = index_workspace_directory(
        &mut store,
        &workspace_id,
        &revision,
        workspace_dir,
        &config,
        &observed_at,
    )
    .map_err(|e| e.to_string())?;

    Ok(json!({
        "ok": true,
        "workspace_id": workspace_id,
        "revision": revision,
        "manifest_sha256": report.manifest.manifest_sha256,
        "stats": {
            "files_indexed": report.stats.files_indexed,
            "symbol_nodes": report.stats.symbols_indexed,
            "edge_count": report.stats.resolved_edges + report.stats.unresolved_edges,
            "skipped_files": skipped.len(),
        }
    }))
}

fn git_head(dir: &Path) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if output.status.success() {
        let sha = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !sha.is_empty() {
            return Some(sha);
        }
    }
    None
}

/// Compile a live three-graph evidence pack from the store for a user query in the UI.
///
/// # Errors
///
/// Returns an error message when the store cannot be opened or compilation fails.
pub fn compile_pack(store_path: &Path, body: &Value) -> Result<Value, String> {
    if !store_path.is_file() {
        return Err("Knowledge store does not exist yet. Index a workspace first.".to_owned());
    }
    let store = KnowledgeStore::open(store_path).map_err(|e| e.to_string())?;
    let workspaces = discover_workspaces(store_path);
    let workspace_id = body["workspace_id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| workspaces.first().cloned())
        .ok_or_else(|| "No indexed workspace found in knowledge store.".to_owned())?;

    let manifests = store.list_manifests(&workspace_id).unwrap_or_default();
    let app_rev = manifests
        .iter()
        .find(|m| m.namespace == GraphNamespace::Application)
        .map(|m| m.revision.clone())
        .unwrap_or_else(|| "working-tree".to_owned());

    let mode = match body["mode"].as_str().unwrap_or("ask") {
        "plan" => EvidenceMode::Plan,
        "execute" => EvidenceMode::Execute,
        _ => EvidenceMode::Ask,
    };

    let concept = body["concept"].as_str().unwrap_or_default().to_owned();
    let explicit_targets = str_list(&body["explicit_targets"]);
    let explicit_references = str_list(&body["explicit_references"]);
    let required_tests = str_list(&body["required_tests"]);
    let task_id = body["task_id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);

    let max_tokens = body["max_context_tokens"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(6000)
        .clamp(512, 64_000);

    let include_app = body["include_application"].as_bool().unwrap_or(true);
    let include_work = body["include_work"]
        .as_bool()
        .unwrap_or(mode != EvidenceMode::Ask);
    let mut allowed = vec![GraphNamespace::Framework];
    if include_app {
        allowed.push(GraphNamespace::Application);
    }
    if include_work {
        allowed.push(GraphNamespace::Work);
    }

    let request = CompileRequest {
        mode,
        workspace_id: workspace_id.clone(),
        account_id: "local-ui".to_owned(),
        base_revision: body["base_revision"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map_or(app_rev, str::to_owned),
        grant: ScopeGrant::active_for(workspace_id, "local-ui", allowed),
        task_id,
        work_scope_version: None,
        expected_work_revision: None,
        expected_work_watermark: None,
        composer_lock: None,
        framework_packages: str_list(&body["framework_packages"]),
        concept,
        explicit_targets,
        explicit_references,
        required_tests,
        include_application: Some(include_app),
        include_work: Some(include_work),
    };

    let policy = CompilePolicy {
        max_context_tokens: max_tokens,
        require_framework_docs: false,
        require_application_index: false,
        require_work_ready: false,
        ..CompilePolicy::default()
    };

    let result = compile_evidence(&store, &request, &policy).map_err(|e| e.to_string())?;
    let pack_json = serde_json::to_value(&result.pack).map_err(|e| e.to_string())?;
    Ok(json!({
        "ok": true,
        "pack_sha256": result.pack.pack_sha256,
        "pack": pack_json,
    }))
}

fn str_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Maximum frozen source payload size served by the dashboard source inspector (256 KiB).
const MAX_SOURCE_BYTES: usize = 256 * 1024;

/// Resolve a caller-supplied directory path and require it to stay inside `workspace_root`.
///
/// # Errors
///
/// Returns an error if `workspace_root` cannot be canonicalized, or if the requested directory
/// does not exist or resolves outside `workspace_root`.
pub fn resolve_within_workspace(
    workspace_root: &Path,
    requested: Option<&str>,
) -> Result<PathBuf, String> {
    let root = workspace_root
        .canonicalize()
        .map_err(|e| format!("Configured workspace directory unavailable: {e}"))?;
    let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(root);
    };
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        root.join(raw)
    };
    let resolved = candidate
        .canonicalize()
        .map_err(|_| format!("Directory does not exist inside configured workspace: {raw}"))?;
    if !resolved.starts_with(&root) {
        return Err("Requested directory resolves outside the configured workspace.".to_owned());
    }
    if !resolved.is_dir() {
        return Err(format!("Path is not a directory: {raw}"));
    }
    Ok(resolved)
}

fn contains_secret_assignment(text: &str) -> bool {
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") {
        return true;
    }
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        if let Some((lhs, rhs)) = trimmed.split_once('=') {
            let key = lhs.trim().to_ascii_uppercase();
            let val = rhs.trim().trim_matches('"').trim_matches('\'');
            if !val.is_empty()
                && !val.starts_with('$')
                && !val.contains("example")
                && !val.contains("placeholder")
                && (key.ends_with("_SECRET")
                    || key.ends_with("_TOKEN")
                    || key.ends_with("_PASSWORD")
                    || key.ends_with("_API_KEY")
                    || key == "APP_KEY"
                    || key == "DATABASE_URL")
                && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return true;
            }
        }
    }
    false
}

/// Return a verified, frozen source code excerpt strictly from an indexed node in the knowledge
/// store, tied to its `node_id`, manifest `revision`, and `content_sha256`.
///
/// Arbitrary workspace paths are never read from disk. Secret/sensitive paths, non-indexed nodes,
/// stale revisions, digest mismatches, oversized payloads, and excerpts that trigger secret
/// redaction are rejected/withheld so disclosed text always matches its `content_sha256`.
///
/// # Errors
///
/// Returns an error if the node is missing, unindexed, secret, stale, oversized, digest-mismatched,
/// or withheld by secret redaction.
pub fn node_source(
    store_path: &Path,
    node_id: &str,
    expected_revision: Option<&str>,
    expected_sha256: Option<&str>,
    line_start: Option<usize>,
    line_end: Option<usize>,
) -> Result<Value, String> {
    let wanted_id = node_id.trim();
    if wanted_id.is_empty() {
        return Err(
            "node_id is required; arbitrary file paths are not served by node-source.".to_owned(),
        );
    }
    if !store_path.is_file() {
        return Err("Knowledge store does not exist; index the workspace first.".to_owned());
    }
    let store = KnowledgeStore::open(store_path)
        .map_err(|e| format!("Could not open knowledge store: {e}"))?;

    let mut scopes: Vec<(String, String, Option<String>)> = Vec::new();
    for ws in discover_workspaces(store_path) {
        if let Ok(manifests) = store.list_manifests(&ws) {
            for m in manifests {
                let full_ns = format!("{}:{}", m.namespace.as_str(), m.workspace_id);
                let rev = (!m.revision.trim().is_empty()).then_some(m.revision);
                scopes.push((full_ns, m.scope_version, rev));
            }
        }
    }
    for (full_ns, ver) in discover_raw_scopes(store_path) {
        if !scopes.iter().any(|(n, v, _)| n == &full_ns && v == &ver) {
            scopes.push((full_ns, ver, None));
        }
    }

    let mut found: Option<(Value, Option<String>)> = None;
    for (full_ns, ver, manifest_rev) in scopes {
        let Ok(Some(snapshot)) = store.load_snapshot(&full_ns, &ver) else {
            continue;
        };
        for node in snapshot.nodes {
            let ty = node["type"].as_str().unwrap_or("unknown");
            let key = node["key"].as_str().unwrap_or_default();
            let id = node["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| molly_knowledge::record_ids::node_id(&full_ns, &ver, ty, key));
            if id == wanted_id {
                found = Some((node, manifest_rev));
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }

    let (node, manifest_rev) = found
        .ok_or_else(|| format!("Node '{wanted_id}' is not indexed in the knowledge store."))?;
    let meta = &node["metadata"];
    let rel_path = meta["file_path"]
        .as_str()
        .or_else(|| meta["url_or_path"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Indexed node '{wanted_id}' has no source file path."))?;

    if is_secret_or_sensitive_path(rel_path) {
        return Err(format!(
            "Refused: '{rel_path}' is a secret or sensitive path."
        ));
    }

    let content = meta["content"]
        .as_str()
        .ok_or_else(|| format!("Indexed node '{wanted_id}' has no frozen source content."))?;
    if content.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "Refused: indexed source exceeds the {MAX_SOURCE_BYTES}-byte limit."
        ));
    }

    let recorded_sha = meta["content_sha256"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Indexed node '{wanted_id}' is missing content_sha256."))?;
    let actual_sha = content_sha256(content);
    if actual_sha != recorded_sha {
        return Err("Refused: indexed node content_sha256 verification failed.".to_owned());
    }
    if let Some(exp_sha) = expected_sha256.map(str::trim).filter(|s| !s.is_empty())
        && exp_sha != recorded_sha
    {
        return Err("Refused: stale or mismatched content_sha256.".to_owned());
    }

    let node_rev = meta["revision"].as_str().map(str::trim).unwrap_or_default();
    if let Some(mrev) = manifest_rev.as_deref()
        && !node_rev.is_empty()
        && node_rev != mrev
    {
        return Err(
            "Refused: indexed node revision is stale relative to the active manifest.".to_owned(),
        );
    }
    if let Some(exp_rev) = expected_revision.map(str::trim).filter(|s| !s.is_empty())
        && node_rev != exp_rev
    {
        return Err("Refused: indexed node revision does not match requested revision.".to_owned());
    }

    let redactor = Redactor::of_process();
    let redacted_bytes = redactor.text(content.as_bytes());
    if redacted_bytes != content.as_bytes() || contains_secret_assignment(content) {
        return Err(
            "Source excerpt withheld: secret redaction matched the indexed content.".to_owned(),
        );
    }

    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len();
    let start = line_start.unwrap_or(1).max(1);
    let end = line_end
        .unwrap_or_else(|| (start + 45).min(total.max(1)))
        .min(start + 80)
        .min(total.max(1));
    let mut numbered = String::new();
    for idx in start..=end {
        if let Some(line) = lines.get(idx.saturating_sub(1)) {
            use std::fmt::Write as _;
            let _ = writeln!(numbered, "{idx:>4} | {line}");
        }
    }
    Ok(json!({
        "ok": true,
        "source_kind": "frozen_indexed_node",
        "node_id": wanted_id,
        "path": rel_path,
        "revision": node_rev,
        "content_sha256": recorded_sha,
        "line_start": start,
        "line_end": end,
        "total_lines": total,
        "snippet": numbered,
    }))
}

/// Index framework documentation entries for a locked Composer package directly from the UI.
///
/// # Errors
///
/// Returns an error if composer.lock is missing/invalid, the package is not locked, or no Markdown docs are found.
pub fn index_framework_docs_from_ui(
    store_path: &Path,
    workspace_dir: &Path,
    workspace_id: &str,
    package_name: &str,
    docs_dir: &Path,
) -> Result<Value, String> {
    if !workspace_dir.is_dir() {
        return Err(format!(
            "Workspace directory does not exist: {}",
            workspace_dir.display()
        ));
    }
    let lock_path = workspace_dir.join("composer.lock");
    let lock_contents = std::fs::read_to_string(&lock_path).map_err(|e| {
        format!(
            "Could not read composer.lock in {}: {e}",
            workspace_dir.display()
        )
    })?;
    let lock = summarize_detailed(&lock_contents)?;

    let chosen_pkg = if package_name.trim().is_empty() {
        [
            "laravel/framework",
            "illuminate/support",
            "livewire/livewire",
        ]
        .into_iter()
        .find(|p| lock.get(p).is_some())
        .map(str::to_owned)
        .or_else(|| lock.packages.first().map(|p| p.name.clone()))
        .ok_or_else(|| "composer.lock contains no packages.".to_owned())?
    } else {
        package_name.trim().to_owned()
    };

    let locked = lock
        .get(&chosen_pkg)
        .ok_or_else(|| format!("Package '{chosen_pkg}' was not found in composer.lock."))?;
    let version = locked.version.trim_start_matches('v');
    let major = version.split('.').next().unwrap_or("1").to_owned();
    let compat_prefix = format!("{major}.");
    let docs_release = format!("{major}.x");
    let docs_revision = git_head(workspace_dir).unwrap_or_else(|| "local-docs".to_owned());
    let observed_at = format!("{}", molly_run::custom_steps::now_ms());

    let mut md_files = Vec::new();
    collect_markdown_files(docs_dir, &mut md_files, 24);
    if md_files.is_empty() {
        let readme = workspace_dir.join("README.md");
        if readme.is_file() {
            md_files.push(readme);
        }
    }
    if md_files.is_empty() {
        return Err(format!(
            "No Markdown documentation files found in {}.",
            docs_dir.display()
        ));
    }

    let root_canon = workspace_dir
        .canonicalize()
        .unwrap_or_else(|_| workspace_dir.to_path_buf());
    let mut entries = Vec::new();
    for path in md_files {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .canonicalize()
            .ok()
            .and_then(|c| c.strip_prefix(&root_canon).ok().map(Path::to_path_buf))
            .unwrap_or_else(|| path.clone());
        let rel_str = rel.display().to_string();
        let title = raw
            .lines()
            .find_map(|l| l.trim().strip_prefix("# ").map(str::trim))
            .unwrap_or(&rel_str)
            .to_owned();
        let excerpt: String = raw.chars().take(1800).collect();
        let doc_key = rel_str.replace(['/', '\\', ' '], "_");
        entries.push(FrameworkDocEntry {
            doc_key,
            title,
            url_or_path: rel_str,
            span: "lines:1-60".to_owned(),
            content: excerpt,
            license: "MIT".to_owned(),
            acquired_at: observed_at.clone(),
            compatible_versions: vec![compat_prefix.clone(), version.to_owned()],
            symbols: vec![chosen_pkg.clone()],
        });
    }

    let ws_id = if workspace_id.trim().is_empty() {
        workspace_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("molly")
            .to_owned()
    } else {
        workspace_id.trim().to_owned()
    };

    if let Some(parent) = store_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create store parent: {e}"))?;
    }
    let mut store = KnowledgeStore::open(store_path).map_err(|e| e.to_string())?;
    let manifest = index_framework_docs(
        &mut store,
        &ws_id,
        &lock,
        &chosen_pkg,
        &docs_release,
        &docs_revision,
        &entries,
        &observed_at,
    )
    .map_err(|e| e.to_string())?;

    Ok(json!({
        "ok": true,
        "workspace_id": ws_id,
        "package_name": chosen_pkg,
        "package_version": locked.version,
        "docs_indexed": entries.len(),
        "manifest_sha256": manifest.manifest_sha256,
    }))
}

fn collect_markdown_files(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    if out.len() >= limit || !dir.is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if out.len() >= limit {
            break;
        }
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.starts_with('.')
                && name != "vendor"
                && name != "node_modules"
                && name != "target"
            {
                collect_markdown_files(&p, out, limit);
            }
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            out.push(p);
        }
    }
}

/// Index persisted runs and tasks from sources into the Work / TODO Graph.
///
/// # Errors
///
/// Returns an error if no runs/tasks are available or the SQLite knowledge store cannot be updated.
pub fn index_work_graph_from_ui(
    store_path: &Path,
    sources: &super::Sources,
    workspace_dir: &Path,
    workspace_id: &str,
) -> Result<Value, String> {
    let runs = crate::runs::list_runs_enriched(sources);
    let now = format!("{}", molly_run::custom_steps::now_ms());
    let revision = git_head(workspace_dir).unwrap_or_else(|| "local-state".to_owned());

    let mut work_items = Vec::new();
    let mut receipts = Vec::new();
    let mut seen_tasks = BTreeSet::new();

    for r in &runs {
        let run_id = r["run_id"].as_str().unwrap_or_default();
        if run_id.is_empty() {
            continue;
        }
        let view = crate::runs::run_view(sources, run_id);
        let task = view.as_ref().map(|v| &v["stages"]["task"]);
        let task_id = task
            .and_then(|t| t["id"].as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(run_id)
            .to_owned();
        let title = r["title"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&task_id)
            .to_owned();
        let summary = task
            .and_then(|t| t["description"].as_str())
            .unwrap_or("Persisted Molly run task")
            .to_owned();
        let verdict_str = r["verdict"].as_str().unwrap_or("");
        let status = match verdict_str {
            "PASS" => WorkItemStatus::Done,
            "FAIL" => WorkItemStatus::Blocked,
            _ => WorkItemStatus::InProgress,
        };
        let acceptance: Vec<String> = task
            .and_then(|t| t["acceptance"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let protected: Vec<String> = task
            .and_then(|t| t["protected"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let symbols: Vec<String> = task
            .and_then(|t| t["symbols"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();

        if seen_tasks.insert(task_id.clone()) {
            work_items.push(WorkItem {
                id: task_id.clone(),
                provider: "local".to_owned(),
                external_ref: Some(task_id.clone()),
                title,
                summary,
                status,
                priority: Some(2),
                parent_id: None,
                blocked_by: Vec::new(),
                depends_on: Vec::new(),
                acceptance_criteria: acceptance,
                affected_symbols: symbols,
                protected_tests: protected,
                updated_at: now.clone(),
                source_location: sources
                    .state
                    .join(run_id)
                    .join("task.json")
                    .display()
                    .to_string(),
            });
        }

        let v = match verdict_str {
            "PASS" => VerificationVerdict::Pass,
            "FAIL" => VerificationVerdict::Fail,
            _ => VerificationVerdict::NotRun,
        };
        let attempts_n = u32::try_from(r["attempts"].as_u64().unwrap_or(1).max(1)).unwrap_or(1);
        receipts.push(VerificationReceipt {
            receipt_id: format!("receipt-{run_id}"),
            work_item_id: task_id,
            run_id: run_id.to_owned(),
            attempt: attempts_n,
            verdict: v,
            commit_sha: revision.clone(),
            recorded_at: now.clone(),
            artifact_digest: molly_verify::sha256_hex(run_id.as_bytes()),
            checks: vec![CheckOutcome {
                name: "verifier".to_owned(),
                passed: verdict_str == "PASS",
                detail: format!("verdict={verdict_str}, attempts={attempts_n}"),
            }],
            source_location: sources
                .state
                .join(run_id)
                .join("journal.jsonl")
                .display()
                .to_string(),
        });
    }

    if work_items.is_empty() {
        return Err("No persisted runs or tasks found in state directory to index into the Work / TODO graph.".to_owned());
    }

    let ws_id = if workspace_id.trim().is_empty() {
        workspace_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("molly")
            .to_owned()
    } else {
        workspace_id.trim().to_owned()
    };

    if let Some(parent) = store_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create store parent: {e}"))?;
    }
    let mut store = KnowledgeStore::open(store_path).map_err(|e| e.to_string())?;
    let snapshot = WorkSnapshotInput {
        scope_version: "current".to_owned(),
        revision,
        observed_at: now,
        watermark: None,
        work_items: work_items.clone(),
        decisions: Vec::new(),
        receipts: receipts.clone(),
    };
    let manifest = index_work_graph(&mut store, &ws_id, &snapshot).map_err(|e| e.to_string())?;

    Ok(json!({
        "ok": true,
        "workspace_id": ws_id,
        "work_items": work_items.len(),
        "receipts": receipts.len(),
        "manifest_sha256": manifest.manifest_sha256,
    }))
}
