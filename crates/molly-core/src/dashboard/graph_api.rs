//! Three-graph retrieval and code representation API for the Molly dashboard.
//!
//! Wires `molly-core serve` directly to `molly-knowledge`:
//! - `GET /api/graph/overview` — reads namespaces, manifests, nodes, and edges from `.molly/knowledge.sqlite`
//! - `POST /api/graph/index` — runs `molly_knowledge::app_index::index_workspace_directory_from` on a workspace
//! - `POST /api/graph/pack` — compiles a live three-graph `EvidencePack` via `molly_knowledge::compiler::compile_evidence`

use molly_redaction::Redactor;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use molly_knowledge::app_index::{
    AppIndexConfig, AppIndexOrigin, index_workspace_directory_from, is_secret_or_sensitive_path,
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

/// Read-only statement attached to graph exploration answers.
const READ_MODEL_NOTE: &str = "Graph exploration is a read model over the persisted knowledge store. It does not change task state, file scope, protected tests, approvals, or completion.";

/// Maximum nodes any single exploration answer carries.
const MAX_NODES_PER_ANSWER: usize = 200;
/// Maximum edges any single exploration answer carries.
const MAX_EDGES_PER_ANSWER: usize = 400;

/// One persisted `(graph namespace, scope version)` slice that exploration reads.
struct Scope {
    kind: String,
    full_ns: String,
    version: String,
    revision: Option<String>,
}

/// Every node and edge of the selected scopes, enriched with provenance, kept in
/// deterministic store order. Built per request and never written back.
struct GraphModel {
    nodes: Vec<Value>,
    edges: Vec<Value>,
    node_index: HashMap<String, usize>,
    counts: BTreeMap<String, (usize, usize)>,
}

struct ScopeSelection {
    workspaces: Vec<String>,
    active_workspace: Option<String>,
    manifests: Vec<Value>,
    scopes: Vec<Scope>,
}

fn select_scopes(
    store: &KnowledgeStore,
    store_path: &Path,
    workspace_filter: Option<&str>,
) -> ScopeSelection {
    let workspaces = discover_workspaces(store_path);
    let active_workspace = workspace_filter
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .or_else(|| workspaces.first().cloned());

    let mut manifests = Vec::new();
    let mut scopes: Vec<Scope> = Vec::new();
    if let Some(ws) = &active_workspace
        && let Ok(listed) = store.list_manifests(ws)
    {
        for m in listed {
            let kind = m.namespace.as_str().to_owned();
            let full_ns = format!("{kind}:{}", m.workspace_id);
            manifests.push(json!({
                "workspace_id": m.workspace_id,
                "namespace": kind,
                "full_namespace": full_ns,
                "scope_version": m.scope_version,
                "revision": m.revision,
                "status": format!("{:?}", m.status),
                "observed_at": m.observed_at,
                "manifest_sha256": m.manifest_sha256,
            }));
            scopes.push(Scope {
                kind,
                full_ns,
                version: m.scope_version,
                revision: (!m.revision.trim().is_empty()).then_some(m.revision),
            });
        }
    }

    // Raw (namespace, version) pairs stored without a manifest, e.g. a legacy PHP project graph.
    for (full_ns, ver) in discover_raw_scopes(store_path) {
        if scopes
            .iter()
            .any(|s| s.full_ns == full_ns && s.version == ver)
        {
            continue;
        }
        let kind = match full_ns.split(':').next() {
            Some(p @ ("framework" | "application" | "work")) => p.to_owned(),
            _ => "work".to_owned(),
        };
        scopes.push(Scope {
            kind,
            full_ns,
            version: ver,
            revision: None,
        });
    }
    ScopeSelection {
        workspaces,
        active_workspace,
        manifests,
        scopes,
    }
}

fn meta_str<'a>(meta: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| meta[*k].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn meta_line(meta: &Value) -> Option<u64> {
    ["line_start", "start_line", "line"]
        .iter()
        .find_map(|k| meta[*k].as_u64())
}

fn node_path(ty: &str, label: &str, meta: &Value) -> Option<String> {
    meta_str(meta, &["file_path", "path", "url_or_path"])
        .map(str::to_owned)
        .or_else(|| (ty == "file" && !label.is_empty()).then(|| label.to_owned()))
}

/// Deterministic group for a node: graph namespace plus the first two segments of the parent
/// directory of its file path, or the node type when it has no path.
fn group_for(kind: &str, ty: &str, path: Option<&str>) -> (String, String) {
    let container = match path {
        Some(p) => {
            let segments: Vec<&str> = p
                .split('/')
                .filter(|s| !s.is_empty() && *s != ".")
                .collect();
            let dirs = &segments[..segments.len().saturating_sub(1)];
            if dirs.is_empty() {
                "(root)".to_owned()
            } else {
                dirs[..dirs.len().min(2)].join("/")
            }
        }
        None => format!("({ty})"),
    };
    (format!("{kind}:{container}"), container)
}

fn build_model(store: &KnowledgeStore, scopes: &[Scope]) -> GraphModel {
    let mut model = GraphModel {
        nodes: Vec::new(),
        edges: Vec::new(),
        node_index: HashMap::new(),
        counts: BTreeMap::from([
            ("framework".to_owned(), (0, 0)),
            ("application".to_owned(), (0, 0)),
            ("work".to_owned(), (0, 0)),
        ]),
    };
    for scope in scopes {
        if let Ok(counts) = store.counts(&scope.full_ns, &scope.version) {
            let entry = model.counts.entry(scope.kind.clone()).or_insert((0, 0));
            entry.0 += counts.nodes;
            entry.1 += counts.edges;
        }
        let Ok(Some(snapshot)) = store.load_snapshot(&scope.full_ns, &scope.version) else {
            continue;
        };
        for node in snapshot.nodes {
            let ty = node["type"].as_str().unwrap_or("unknown").to_owned();
            let key = node["key"].as_str().unwrap_or_default();
            let id = node["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    molly_knowledge::record_ids::node_id(&scope.full_ns, &scope.version, &ty, key)
                });
            if model.node_index.contains_key(&id) {
                continue;
            }
            let label = node["label"].as_str().unwrap_or_default().to_owned();
            let path = node_path(&ty, &label, &node["metadata"]);
            let (group_id, group_label) = group_for(&scope.kind, &ty, path.as_deref());
            let revision = scope
                .revision
                .clone()
                .or_else(|| meta_str(&node["metadata"], &["revision"]).map(str::to_owned));
            let mut enriched = node;
            if let Some(obj) = enriched.as_object_mut() {
                obj.insert("id".to_owned(), json!(id));
                obj.insert("graph_namespace".to_owned(), json!(scope.kind));
                obj.insert("full_namespace".to_owned(), json!(scope.full_ns));
                obj.insert("scope_version".to_owned(), json!(scope.version));
                obj.insert("revision".to_owned(), json!(revision));
                obj.insert("path".to_owned(), json!(path));
                obj.insert("group_id".to_owned(), json!(group_id));
                obj.insert("group_label".to_owned(), json!(group_label));
            }
            model.node_index.insert(id, model.nodes.len());
            model.nodes.push(enriched);
        }
        for edge in snapshot.edges {
            let from = edge["from"].as_str().unwrap_or_default().to_owned();
            let to = edge["to"].as_str().unwrap_or_default().to_owned();
            let relation = edge["relation"].as_str().unwrap_or("related").to_owned();
            let (Some(&fi), Some(&ti)) = (model.node_index.get(&from), model.node_index.get(&to))
            else {
                continue;
            };
            let (source, target) = (&model.nodes[fi], &model.nodes[ti]);
            let revision = scope
                .revision
                .clone()
                .or_else(|| source["revision"].as_str().map(str::to_owned));
            let id = molly_knowledge::record_ids::edge_id(
                &scope.full_ns,
                &scope.version,
                &relation,
                &from,
                &to,
            );
            let provenance = json!({
                "id": id,
                "source_id": from,
                "target_id": to,
                "edge_type": relation,
                "graph_namespace": scope.kind,
                "scope_version": scope.version,
                "revision": revision,
                "source_node_path": source["path"],
                "source_node_line": meta_line(&source["metadata"]),
                "target_node_path": target["path"],
                "target_node_line": meta_line(&target["metadata"]),
                "source_node_label": source["label"],
                "target_node_label": target["label"],
                "evidence_ref": {
                    "source_ids": edge["source_ids"],
                    "metadata": edge["metadata"],
                },
            });
            let mut enriched = edge;
            if let (Some(obj), Some(extra)) = (enriched.as_object_mut(), provenance.as_object()) {
                for (k, v) in extra {
                    obj.insert(k.clone(), v.clone());
                }
            }
            model.edges.push(enriched);
        }
    }
    model
}

/// A node as exploration answers carry it: provenance and the content digest, without the
/// frozen source text. The source is read through `node_source`.
fn light_node(node: &Value) -> Value {
    let mut out = node.clone();
    if let Some(meta) = out["metadata"].as_object_mut()
        && let Some(content) = meta.remove("content")
    {
        let bytes = content.as_str().map_or(0, str::len);
        meta.insert("content_omitted_bytes".to_owned(), json!(bytes));
    }
    out
}

fn open_model(
    store_path: &Path,
    workspace_filter: Option<&str>,
) -> Result<(GraphModel, ScopeSelection), String> {
    if !store_path.is_file() {
        return Err("Knowledge store does not exist yet. Index a workspace first.".to_owned());
    }
    let store = KnowledgeStore::open(store_path)
        .map_err(|e| format!("Could not open knowledge SQLite store: {e}"))?;
    let selection = select_scopes(&store, store_path, workspace_filter);
    let model = build_model(&store, &selection.scopes);
    Ok((model, selection))
}

/// Sorted adjacency: node id to `(neighbor id, edge index, traversed forward)`.
type Adjacency = HashMap<String, Vec<(String, usize, bool)>>;

fn adjacency(model: &GraphModel, directed: bool) -> Adjacency {
    let mut adj: Adjacency = HashMap::new();
    for (idx, edge) in model.edges.iter().enumerate() {
        let from = edge["source_id"].as_str().unwrap_or_default();
        let to = edge["target_id"].as_str().unwrap_or_default();
        adj.entry(from.to_owned())
            .or_default()
            .push((to.to_owned(), idx, true));
        if !directed {
            adj.entry(to.to_owned())
                .or_default()
                .push((from.to_owned(), idx, false));
        }
    }
    for list in adj.values_mut() {
        list.sort_by(|a, b| {
            a.0.cmp(&b.0).then_with(|| {
                model.edges[a.1]["id"]
                    .as_str()
                    .cmp(&model.edges[b.1]["id"].as_str())
                    .then(b.2.cmp(&a.2))
            })
        });
    }
    adj
}

/// `((from group, to group), (edge count, edge types))`.
type GroupEdgeAgg = ((String, String), (usize, BTreeSet<String>));

fn group_summary(model: &GraphModel, collapse: bool) -> (Vec<Value>, Vec<Value>, bool, bool) {
    struct Acc {
        label: String,
        kind: String,
        count: usize,
        kinds: BTreeMap<String, usize>,
    }
    let mut groups: BTreeMap<String, Acc> = BTreeMap::new();
    for n in &model.nodes {
        let gid = n["group_id"].as_str().unwrap_or_default().to_owned();
        let acc = groups.entry(gid).or_insert_with(|| Acc {
            label: n["group_label"].as_str().unwrap_or_default().to_owned(),
            kind: n["graph_namespace"].as_str().unwrap_or_default().to_owned(),
            count: 0,
            kinds: BTreeMap::new(),
        });
        acc.count += 1;
        *acc.kinds
            .entry(n["type"].as_str().unwrap_or("unknown").to_owned())
            .or_insert(0) += 1;
    }
    let mut ordered: Vec<(String, Acc)> = groups.into_iter().collect();
    ordered.sort_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| a.0.cmp(&b.0)));
    let groups_truncated = ordered.len() > 200;
    ordered.truncate(200);
    let kept: HashSet<&str> = ordered.iter().map(|(id, _)| id.as_str()).collect();

    let mut agg: BTreeMap<(String, String), (usize, BTreeSet<String>)> = BTreeMap::new();
    for e in &model.edges {
        let group_of = |key: &str| {
            model
                .node_index
                .get(e[key].as_str().unwrap_or_default())
                .and_then(|i| model.nodes[*i]["group_id"].as_str())
                .unwrap_or_default()
        };
        let (a, b) = (group_of("source_id"), group_of("target_id"));
        if a == b || !kept.contains(a) || !kept.contains(b) {
            continue;
        }
        let entry = agg.entry((a.to_owned(), b.to_owned())).or_default();
        entry.0 += 1;
        entry
            .1
            .insert(e["edge_type"].as_str().unwrap_or("related").to_owned());
    }
    let mut group_edges: Vec<GroupEdgeAgg> = agg.into_iter().collect();
    group_edges.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
    let group_edges_truncated = group_edges.len() > 300;
    group_edges.truncate(300);

    let groups_json = ordered
        .into_iter()
        .map(|(id, acc)| {
            let mut kinds: Vec<(String, usize)> = acc.kinds.into_iter().collect();
            kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            json!({
                "id": id,
                "label": acc.label,
                "namespace": acc.kind,
                "node_count": acc.count,
                "sample_kinds": kinds.into_iter().take(5).map(|(k, _)| k).collect::<Vec<_>>(),
                "collapsed_by_default": collapse,
            })
        })
        .collect();
    let edges_json = group_edges
        .into_iter()
        .map(|((from, to), (count, types))| {
            json!({
                "id": format!("{from}->{to}"),
                "from_group_id": from,
                "to_group_id": to,
                "count": count,
                "edge_types": types.into_iter().collect::<Vec<_>>(),
            })
        })
        .collect();
    (
        groups_json,
        edges_json,
        groups_truncated,
        group_edges_truncated,
    )
}

/// Return a rich overview of all three graphs (`framework`, `application`, `work`) from the
/// SQLite knowledge store: manifests, node/edge counts, a code-symbol breakdown, a bounded
/// visualizable slice (never more than `limit` nodes), and a deterministic group hierarchy
/// with aggregated group-to-group edges so a large graph can be opened without drawing every
/// child node.
#[must_use]
pub fn overview(store_path: &Path, workspace_filter: Option<&str>, limit: usize) -> Value {
    let limit = limit.clamp(10, MAX_NODES_PER_ANSWER);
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
            "groups": [],
            "group_edges": [],
            "total_nodes": 0,
            "total_edges": 0,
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
            "edges": [],
            "groups": [],
            "group_edges": []
        });
    };
    let selection = select_scopes(&store, store_path, workspace_filter);
    let model = build_model(&store, &selection.scopes);

    let per_scope_cap = (limit / selection.scopes.len().max(1)).clamp(15, 80);
    let mut all_nodes: Vec<Value> = Vec::new();
    let mut included: HashSet<String> = HashSet::new();
    let mut symbol_kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut truncated = false;
    for scope in &selection.scopes {
        let mut ranked: Vec<&Value> = model
            .nodes
            .iter()
            .filter(|n| {
                n["full_namespace"].as_str() == Some(scope.full_ns.as_str())
                    && n["scope_version"].as_str() == Some(scope.version.as_str())
            })
            .collect();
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
            *symbol_kinds.entry(ty).or_insert(0) += 1;
            included.insert(node["id"].as_str().unwrap_or_default().to_owned());
            all_nodes.push(node.clone());
        }
    }
    let all_edges: Vec<Value> = model
        .edges
        .iter()
        .filter(|e| {
            included.contains(e["source_id"].as_str().unwrap_or_default())
                && included.contains(e["target_id"].as_str().unwrap_or_default())
        })
        .take(MAX_EDGES_PER_ANSWER)
        .cloned()
        .collect();

    let total_nodes = model.nodes.len();
    let (groups, group_edges, groups_truncated, group_edges_truncated) =
        group_summary(&model, total_nodes > limit);
    let namespaces_obj: HashMap<String, Value> = model
        .counts
        .iter()
        .map(|(k, (n, e))| (k.clone(), json!({"nodes": n, "edges": e})))
        .collect();

    json!({
        "exists": true,
        "store_path": store_path.display().to_string(),
        "workspaces": selection.workspaces,
        "active_workspace": selection.active_workspace,
        "manifests": selection.manifests,
        "namespaces": namespaces_obj,
        "symbol_kinds": symbol_kinds,
        "nodes": all_nodes,
        "edges": all_edges,
        "truncated": truncated,
        "limit": limit,
        "total_nodes": total_nodes,
        "total_edges": model.edges.len(),
        "groups": groups,
        "group_edges": group_edges,
        "groups_truncated": groups_truncated,
        "group_edges_truncated": group_edges_truncated,
        "authority_note": READ_MODEL_NOTE,
    })
}

fn clamp_u64(value: &Value, default: usize, min: usize, max: usize) -> usize {
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(default)
        .clamp(min, max)
}

fn required_str<'a>(body: &'a Value, key: &str) -> Result<&'a str, String> {
    body[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is required."))
}

/// Expand one group deterministically: a page of its nodes, the edges among those nodes, and
/// the boundary edges that leave the page, each with full provenance. Nothing is written.
///
/// # Errors
///
/// Returns an error when `group_id` is missing or unknown, or the store cannot be read.
pub fn group_detail(store_path: &Path, body: &Value) -> Result<Value, String> {
    let group_id = required_str(body, "group_id")?;
    let offset = clamp_u64(&body["offset"], 0, 0, usize::MAX / 2);
    let limit = clamp_u64(&body["limit"], 100, 1, MAX_NODES_PER_ANSWER);
    let (model, _) = open_model(store_path, body["workspace_id"].as_str())?;

    let mut members: Vec<&Value> = model
        .nodes
        .iter()
        .filter(|n| n["group_id"].as_str() == Some(group_id))
        .collect();
    if members.is_empty() {
        return Err(format!("Group '{group_id}' is not in the knowledge store."));
    }
    members.sort_by(|a, b| {
        node_priority(a["type"].as_str().unwrap_or_default())
            .cmp(&node_priority(b["type"].as_str().unwrap_or_default()))
            .then_with(|| a["label"].as_str().cmp(&b["label"].as_str()))
            .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
    });
    let total = members.len();
    let page: Vec<&Value> = members.iter().skip(offset).take(limit).copied().collect();
    let page_ids: HashSet<&str> = page.iter().filter_map(|n| n["id"].as_str()).collect();

    let mut intra = Vec::new();
    let mut boundary = Vec::new();
    for e in &model.edges {
        let from_in = page_ids.contains(e["source_id"].as_str().unwrap_or_default());
        let to_in = page_ids.contains(e["target_id"].as_str().unwrap_or_default());
        match (from_in, to_in) {
            (true, true) => intra.push(e.clone()),
            (true, false) | (false, true) => {
                let other = if from_in { "target_id" } else { "source_id" };
                let mut edge = e.clone();
                if let Some(i) = model.node_index.get(e[other].as_str().unwrap_or_default()) {
                    let n = &model.nodes[*i];
                    edge["other_node"] = json!({
                        "id": n["id"], "label": n["label"], "type": n["type"],
                        "group_id": n["group_id"], "path": n["path"],
                    });
                }
                boundary.push(edge);
            }
            (false, false) => {}
        }
    }
    let intra_truncated = intra.len() > MAX_EDGES_PER_ANSWER;
    intra.truncate(MAX_EDGES_PER_ANSWER);
    let boundary_truncated = boundary.len() > MAX_EDGES_PER_ANSWER;
    boundary.truncate(MAX_EDGES_PER_ANSWER);

    let first = members[0];
    Ok(json!({
        "ok": true,
        "group": {
            "id": group_id,
            "label": first["group_label"],
            "namespace": first["graph_namespace"],
            "node_count": total,
        },
        "offset": offset,
        "limit": limit,
        "has_more": offset + page.len() < total,
        "nodes": page.iter().map(|n| light_node(n)).collect::<Vec<_>>(),
        "edges": intra,
        "boundary_edges": boundary,
        "edges_truncated": intra_truncated,
        "boundary_edges_truncated": boundary_truncated,
        "authority_note": READ_MODEL_NOTE,
    }))
}

/// Expand a bounded neighborhood around one node: breadth-first to `depth` (1 to 3) over
/// persisted edges, optionally limited to some edge types. Nothing is written.
///
/// # Errors
///
/// Returns an error when `node_id` is missing or not indexed, or the store cannot be read.
pub fn neighborhood(store_path: &Path, body: &Value) -> Result<Value, String> {
    let node_id = required_str(body, "node_id")?;
    let depth = clamp_u64(&body["depth"], 1, 1, 3);
    let node_cap = clamp_u64(&body["limit"], 120, 10, MAX_NODES_PER_ANSWER);
    let types: BTreeSet<String> = str_list(&body["edge_types"]).into_iter().collect();
    let (model, _) = open_model(store_path, body["workspace_id"].as_str())?;
    if !model.node_index.contains_key(node_id) {
        return Err(format!(
            "Node '{node_id}' is not indexed in the knowledge store."
        ));
    }
    let adj = adjacency(&model, false);
    let allowed = |idx: usize| {
        types.is_empty() || types.contains(model.edges[idx]["edge_type"].as_str().unwrap_or(""))
    };

    let mut order: Vec<String> = vec![node_id.to_owned()];
    let mut seen: HashSet<String> = HashSet::from([node_id.to_owned()]);
    let mut frontier = vec![node_id.to_owned()];
    let mut truncated = false;
    'levels: for _ in 0..depth {
        let mut next = Vec::new();
        for current in &frontier {
            for (neighbor, idx, _) in adj.get(current).into_iter().flatten() {
                if !allowed(*idx) || seen.contains(neighbor) {
                    continue;
                }
                if order.len() >= node_cap {
                    truncated = true;
                    break 'levels;
                }
                seen.insert(neighbor.clone());
                order.push(neighbor.clone());
                next.push(neighbor.clone());
            }
        }
        frontier = next;
    }

    let mut available: BTreeSet<String> = BTreeSet::new();
    for id in &order {
        for (_, idx, _) in adj.get(id).into_iter().flatten() {
            available.insert(
                model.edges[*idx]["edge_type"]
                    .as_str()
                    .unwrap_or("related")
                    .to_owned(),
            );
        }
    }
    let mut edges: Vec<Value> = model
        .edges
        .iter()
        .enumerate()
        .filter(|(idx, e)| {
            allowed(*idx)
                && seen.contains(e["source_id"].as_str().unwrap_or_default())
                && seen.contains(e["target_id"].as_str().unwrap_or_default())
        })
        .map(|(_, e)| e.clone())
        .collect();
    let edges_truncated = edges.len() > MAX_EDGES_PER_ANSWER;
    edges.truncate(MAX_EDGES_PER_ANSWER);

    Ok(json!({
        "ok": true,
        "center_node_id": node_id,
        "depth": depth,
        "edge_types": types.into_iter().collect::<Vec<_>>(),
        "available_edge_types": available.into_iter().collect::<Vec<_>>(),
        "nodes": order.iter().filter_map(|id| model.node_index.get(id)).map(|i| light_node(&model.nodes[*i])).collect::<Vec<_>>(),
        "edges": edges,
        "truncated": truncated,
        "edges_truncated": edges_truncated,
        "authority_note": READ_MODEL_NOTE,
    }))
}

/// Find the shortest persisted path between two nodes with a deterministic breadth-first
/// search over sorted adjacency. Returns every node and edge on the path with provenance, or
/// `found: false` with an explicit message. Nothing is written.
///
/// # Errors
///
/// Returns an error when `from_node_id` or `to_node_id` is missing, or the store cannot be read.
pub fn find_path(store_path: &Path, body: &Value) -> Result<Value, String> {
    let from = required_str(body, "from_node_id")?;
    let to = required_str(body, "to_node_id")?;
    let max_depth = clamp_u64(&body["max_depth"], 8, 1, 16);
    let directed = body["directed"].as_bool().unwrap_or(false);
    let (model, _) = open_model(store_path, body["workspace_id"].as_str())?;
    let none = |depth_limited: bool, reason: &str| {
        let within = if depth_limited {
            format!(" within {max_depth} hops")
        } else {
            String::new()
        };
        json!({
            "ok": true,
            "found": false,
            "from_node_id": from,
            "to_node_id": to,
            "directed": directed,
            "max_depth": max_depth,
            "depth_limited": depth_limited,
            "reason": reason,
            "message": format!("No persisted path exists between {from} and {to}{within}."),
            "authority_note": READ_MODEL_NOTE,
        })
    };
    if !model.node_index.contains_key(from) || !model.node_index.contains_key(to) {
        return Ok(none(false, "unknown_node"));
    }

    let adj = adjacency(&model, directed);
    // node id -> (previous node id, edge index, traversed forward)
    let mut parent: HashMap<String, (String, usize, bool)> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::from([from.to_owned()]);
    let mut frontier = vec![from.to_owned()];
    let mut depth = 0;
    let mut found = from == to;
    // The search runs until it finds `to` or runs out of nodes, so "no path" means the nodes
    // are not connected at all, and a path longer than `max_depth` is reported as such.
    while !found && !frontier.is_empty() {
        depth += 1;
        let mut next = Vec::new();
        for current in &frontier {
            for (neighbor, idx, forward) in adj.get(current).into_iter().flatten() {
                if !seen.insert(neighbor.clone()) {
                    continue;
                }
                parent.insert(neighbor.clone(), (current.clone(), *idx, *forward));
                if neighbor == to {
                    found = true;
                }
                next.push(neighbor.clone());
            }
            if found {
                break;
            }
        }
        frontier = next;
    }
    if !found {
        return Ok(none(false, "no_path"));
    }
    if depth > max_depth {
        return Ok(none(true, "longer_than_max_depth"));
    }

    let mut hops: Vec<(String, String, usize, bool)> = Vec::new();
    let mut cursor = to.to_owned();
    while cursor != from {
        let (prev, idx, forward) = parent[&cursor].clone();
        hops.push((prev.clone(), cursor.clone(), idx, forward));
        cursor = prev;
    }
    hops.reverse();
    let mut path_nodes = vec![light_node(&model.nodes[model.node_index[from]])];
    let mut path_edges = Vec::new();
    for (hop, (prev, next, idx, forward)) in hops.iter().enumerate() {
        let mut edge = model.edges[*idx].clone();
        edge["hop"] = json!(hop + 1);
        edge["traversed_from"] = json!(prev);
        edge["traversed_to"] = json!(next);
        edge["direction"] = json!(if *forward { "forward" } else { "reverse" });
        path_edges.push(edge);
        path_nodes.push(light_node(&model.nodes[model.node_index[next]]));
    }
    Ok(json!({
        "ok": true,
        "found": true,
        "from_node_id": from,
        "to_node_id": to,
        "directed": directed,
        "max_depth": max_depth,
        "hop_count": path_edges.len(),
        "path_nodes": path_nodes,
        "path_edges": path_edges,
        "authority_note": READ_MODEL_NOTE,
    }))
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

/// The id of a workspace in the store: the given one, or else the name of its directory.
pub fn workspace_id_of(workspace_dir: &Path, given: &str) -> String {
    let given = given.trim();
    if !given.is_empty() {
        return given.to_owned();
    }
    workspace_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("workspace")
        .to_owned()
}

/// Index the files on disk of a workspace directory into the application code graph of
/// `store_path`. The revision is the commit that is checked out, and the manifest records that the
/// files came from the working tree and whether Git saw a difference.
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
    let workspace_id = workspace_id_of(workspace_dir, workspace_id);

    if let Some(parent) = store_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create store parent: {e}"))?;
    }
    let mut store = KnowledgeStore::open(store_path).map_err(|e| e.to_string())?;
    let dirty = git_dirty(workspace_dir);
    let revision = git_head(workspace_dir).unwrap_or_else(|| "working-tree".to_owned());
    let observed_at = format!("{}", molly_run::custom_steps::now_ms());
    let config = AppIndexConfig::default();

    let (report, skipped) = index_workspace_directory_from(
        &mut store,
        &workspace_id,
        &revision,
        workspace_dir,
        &config,
        &observed_at,
        &AppIndexOrigin::WorkingTree { dirty },
    )
    .map_err(|e| e.to_string())?;

    Ok(json!({
        "ok": true,
        "workspace_id": workspace_id,
        "revision": revision,
        "source": "working_tree",
        "dirty": dirty,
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
    let sha = git_answer(dir, &["rev-parse", "HEAD"])?.trim().to_owned();
    (!sha.is_empty()).then_some(sha)
}

/// Whether `git status` lists a changed or untracked file in `dir`, or `None` when Git cannot
/// tell. Files that Git ignores do not count. The command does not refresh the index file.
fn git_dirty(dir: &Path) -> Option<bool> {
    git_answer(
        dir,
        &["--no-optional-locks", "status", "--porcelain", "--", "."],
    )
    .map(|listed| !listed.is_empty())
}

fn git_answer(dir: &Path, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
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

/// Statement returned with every work-graph index so a reader knows what the data can and cannot
/// show.
const WORK_GRAPH_AUTHORITY_NOTE: &str = "These work items and receipts are view-only observations read from persisted run records. They do not decide completion, approve work, widen file scope, or replace independent verification.";

/// A run's persisted `repo`/`workspace` declaration, if the frozen task has one.
fn declared_workspace(task: &Value) -> Option<String> {
    ["repo", "workspace", "workspace_dir", "repo_path"]
        .iter()
        .find_map(|key| task[*key].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// True when the declared repo resolves to exactly the canonical workspace directory.
fn declared_matches_workspace(declared: &str, canonical_workspace: &Path) -> bool {
    let path = Path::new(declared);
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        canonical_workspace.join(path)
    };
    candidate
        .canonicalize()
        .is_ok_and(|resolved| resolved == canonical_workspace)
}

fn is_hex_digest(text: &str, lengths: &[usize]) -> bool {
    lengths.contains(&text.len()) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn read_task_file(run_dir: &Path) -> Value {
    let path = run_dir.join("task.json");
    let too_large = std::fs::metadata(&path).map_or(true, |m| m.len() > 1024 * 1024);
    if too_large {
        return Value::Null;
    }
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(Value::is_object)
        .unwrap_or(Value::Null)
}

fn verdict_from_outcome(outcome: &str) -> VerificationVerdict {
    match outcome {
        "PASS" => VerificationVerdict::Pass,
        "FAIL" => VerificationVerdict::Fail,
        "REVIEW_REQUIRED" => VerificationVerdict::ReviewRequired,
        "ERROR" => VerificationVerdict::Error,
        _ => VerificationVerdict::NotRun,
    }
}

/// The last verifier result in a run journal that is bound to a real revision and a real
/// artifact digest, or `None`. Both are read from the journal: the revision from the last
/// `base_frozen` entry, the digest from the verified diff, which is hashed again here.
fn revision_bound_receipt(
    entries: &[Value],
    run_id: &str,
    work_item_id: &str,
    source_location: &str,
) -> Option<VerificationReceipt> {
    use molly_run::command::Command;
    let (base, _) = molly_run::view::base(entries)?;
    if !is_hex_digest(base, &[40, 64]) {
        return None;
    }
    let entry = entries.iter().rev().find(|entry| {
        entry["phase"].as_str() == Some("result")
            && matches!(Command::parse(entry), Some(Command::Verify { .. }))
    })?;
    let Some(Command::Verify {
        attempt,
        diff_sha256,
    }) = Command::parse(entry)
    else {
        return None;
    };
    let diff = entry["result"]["diff"].as_str()?;
    if !is_hex_digest(&diff_sha256, &[64])
        || molly_verify::sha256_hex(diff.as_bytes()) != diff_sha256
    {
        return None;
    }
    let recorded_at = entry["at_ms"].as_u64()?;
    let verdict = &entry["result"]["verdict"];
    let outcome = verdict["outcome"].as_str().unwrap_or_default();
    let mut checks: Vec<CheckOutcome> = verdict["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|check| {
            let name = check["check"].as_str()?;
            let result = check["result"].as_str().unwrap_or("unknown");
            Some(CheckOutcome {
                name: name.to_owned(),
                passed: result == "pass",
                detail: format!("result={result}"),
            })
        })
        .collect();
    if checks.is_empty() {
        checks.push(CheckOutcome {
            name: "verifier".to_owned(),
            passed: outcome == "PASS",
            detail: format!("outcome={outcome}"),
        });
    }
    Some(VerificationReceipt {
        receipt_id: format!("receipt-{run_id}"),
        work_item_id: work_item_id.to_owned(),
        run_id: run_id.to_owned(),
        attempt: u32::try_from(attempt).unwrap_or(u32::MAX).max(1),
        verdict: verdict_from_outcome(outcome),
        commit_sha: base.to_owned(),
        recorded_at: recorded_at.to_string(),
        artifact_digest: diff_sha256,
        checks,
        source_location: source_location.to_owned(),
    })
}

/// Index persisted runs and tasks from sources into the Work / TODO Graph as view-only
/// observations.
///
/// Only runs that belong to the canonical `workspace_dir` are read. A run becomes a
/// `VerificationReceipt` only when its journal holds a real commit SHA (the frozen base
/// revision) and a real artifact digest (the SHA-256 of the verified diff). Raw run verdicts
/// never produce `WorkItemStatus::Done`.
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
    let canonical_workspace = workspace_dir
        .canonicalize()
        .map_err(|e| format!("Workspace directory unavailable: {e}"))?;
    let runs = crate::runs::list_runs_enriched(sources);

    let mut work_items = Vec::new();
    let mut receipts = Vec::new();
    let mut observation_only: Vec<String> = Vec::new();
    let mut seen_tasks = BTreeSet::new();
    let mut skipped_other_workspace = 0usize;
    let mut skipped_unverified_receipts = 0usize;
    let mut undeclared_workspace_runs = 0usize;
    let mut newest_ms = 0u64;

    for r in &runs {
        let run_id = r["run_id"].as_str().unwrap_or_default();
        if run_id.is_empty() {
            continue;
        }
        let run_dir = sources.state.join(run_id);
        let task_file = read_task_file(&run_dir);
        let declared = declared_workspace(&task_file);
        if let Some(declared) = &declared
            && !declared_matches_workspace(declared, &canonical_workspace)
        {
            skipped_other_workspace += 1;
            continue;
        }
        if declared.is_none() {
            undeclared_workspace_runs += 1;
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
        let status = task_file["status"]
            .as_str()
            .and_then(WorkItemStatus::parse)
            .unwrap_or(match verdict_str {
                "FAIL" => WorkItemStatus::Blocked,
                "" => WorkItemStatus::InProgress,
                // PASS, REVIEW_REQUIRED and anything unknown wait for a person.
                _ => WorkItemStatus::InReview,
            });
        let strings = |key: &str| -> Vec<String> {
            task.and_then(|t| t[key].as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        };

        let journal_path = run_dir.join("journal.jsonl").display().to_string();
        let receipt = if declared.is_some() {
            molly_run::journal::read(&run_dir, run_id)
                .ok()
                .and_then(|entries| {
                    revision_bound_receipt(&entries, run_id, &task_id, &journal_path)
                })
        } else {
            None
        };

        let updated_ms = task_file["updated_at"]
            .as_u64()
            .or_else(|| r["updated_at_ms"].as_u64());
        let updated_at = task_file["updated_at"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| updated_ms.map(|ms| ms.to_string()));
        if let Some(ms) = updated_ms {
            newest_ms = newest_ms.max(ms);
        }

        if seen_tasks.insert(task_id.clone()) {
            let mut summary = summary;
            if receipt.is_none() {
                summary.push_str(
                    " [View-only observation: no revision-bound verified receipt, not independent evidence.]",
                );
                observation_only.push(task_id.clone());
            }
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
                acceptance_criteria: strings("acceptance"),
                affected_symbols: strings("symbols"),
                protected_tests: strings("protected"),
                updated_at: updated_at.unwrap_or_default(),
                source_location: run_dir.join("task.json").display().to_string(),
            });
        }
        match receipt {
            Some(receipt) => {
                if let Ok(ms) = receipt.recorded_at.parse::<u64>() {
                    newest_ms = newest_ms.max(ms);
                }
                receipts.push(receipt);
            }
            None => skipped_unverified_receipts += 1,
        }
    }

    if work_items.is_empty() {
        return Err("No persisted runs or tasks found in state directory for this workspace to index into the Work / TODO graph.".to_owned());
    }

    let now = format!("{}", molly_run::custom_steps::now_ms());
    let observed_at = if newest_ms > 0 {
        newest_ms.to_string()
    } else {
        now.clone()
    };
    for item in &mut work_items {
        if item.updated_at.is_empty() {
            item.updated_at.clone_from(&now);
        }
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
        revision: git_head(&canonical_workspace).unwrap_or_else(|| "local-state".to_owned()),
        observed_at,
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
        "skipped_other_workspace": skipped_other_workspace,
        "skipped_unverified_receipts": skipped_unverified_receipts,
        "undeclared_workspace_runs": undeclared_workspace_runs,
        "observation_only_items": observation_only,
        "authority_note": WORK_GRAPH_AUTHORITY_NOTE,
        "manifest_sha256": manifest.manifest_sha256,
    }))
}
