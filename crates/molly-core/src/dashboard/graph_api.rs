//! Three-graph retrieval and code representation API for the Molly dashboard.
//!
//! Wires `molly-core serve` directly to `molly-knowledge`:
//! - `GET /api/graph/overview` — reads namespaces, manifests, nodes, and edges from `.molly/knowledge.sqlite`
//! - `POST /api/graph/index` — runs `molly_knowledge::app_index::index_workspace_directory` on a workspace
//! - `POST /api/graph/pack` — compiles a live three-graph `EvidencePack` via `molly_knowledge::compiler::compile_evidence`

use molly_redaction::Redactor;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use molly_knowledge::app_index::{AppIndexConfig, index_workspace_directory};
use molly_knowledge::compiler::{CompilePolicy, CompileRequest, ScopeGrant, compile_evidence};
use molly_knowledge::evidence::EvidenceMode;
use molly_knowledge::namespaces::GraphNamespace;
use molly_knowledge::store::KnowledgeStore;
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

/// Return a redacted source code excerpt for a workspace file referenced by a graph node.
///
/// # Errors
///
/// Returns an error if the path is empty, escapes the workspace directory, or cannot be read.
pub fn node_source(
    workspace_dir: &Path,
    file_path: &str,
    line_start: Option<usize>,
    line_end: Option<usize>,
) -> Result<Value, String> {
    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return Err("file_path is required.".to_owned());
    }
    let root = workspace_dir
        .canonicalize()
        .map_err(|e| format!("workspace directory unavailable: {e}"))?;
    let mut candidates = Vec::new();
    if Path::new(trimmed).is_absolute() {
        candidates.push(PathBuf::from(trimmed));
    } else {
        candidates.push(root.join(trimmed));
        if let Ok(entries) = std::fs::read_dir(root.join("crates")) {
            for entry in entries.flatten() {
                let p = entry.path().join(trimmed);
                if p.is_file() {
                    candidates.push(p);
                }
            }
        }
    }
    let resolved = candidates
        .into_iter()
        .find_map(|c| c.canonicalize().ok())
        .ok_or_else(|| format!("source file not found ({trimmed})"))?;
    if !resolved.starts_with(&root) {
        return Err("source path escapes the configured workspace directory.".to_owned());
    }
    let raw = std::fs::read_to_string(&resolved)
        .map_err(|e| format!("could not read source file: {e}"))?;
    let lines: Vec<&str> = raw.lines().collect();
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
    let redactor = Redactor::of_process();
    let redacted = String::from_utf8_lossy(&redactor.text(numbered.as_bytes())).into_owned();
    let rel = resolved
        .strip_prefix(&root)
        .unwrap_or(&resolved)
        .display()
        .to_string();
    Ok(json!({
        "ok": true,
        "path": rel,
        "line_start": start,
        "line_end": end,
        "total_lines": total,
        "snippet": redacted,
    }))
}
