//! Graphs beyond framework, application and work (MME-9525).
//!
//! A workspace registers a further graph by publishing a snapshot under the namespace
//! `<name>:<workspace_id>` with [`register_graph`]. The snapshot goes through the same checks as
//! every other graph: one namespace and version, unique record ids, and a source for every node
//! and edge. [`registered_graphs`] reads back which graphs a workspace registered, and
//! [`retrieve_registered_graph`] runs the bounded graph query of the store over one of them.
//!
//! `compiler::compile_evidence_all_graphs` reads every registered graph of the workspace, so a
//! new graph needs a snapshot in the store and no change to the compiler, the evidence pack or
//! `molly-run`. Its items carry the namespace `registered` and an id that starts with the graph's
//! name, and the pack lists its state in `sources.registered`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::evidence::{EvidenceItem, EvidenceSourceRef, RegisteredSourceState};
use crate::graph_query::GraphQuery;
use crate::graph_snapshot::GraphSnapshot;
use crate::namespaces::{GraphNamespace, SourceStatus};
use crate::store::{KnowledgeStore, SnapshotCounts, StoreError};

/// Names that a registered graph cannot take: the canonical graphs and the namespace of
/// registered items.
const RESERVED_NAMES: [&str; 4] = ["framework", "application", "work", "registered"];

/// One graph that a workspace registered, by name and snapshot version.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegisteredGraph {
    pub name: String,
    pub version: String,
}

/// What one registered graph gave for a set of seeds: its state, and each item with the seed
/// that found it first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredRetrieval {
    pub state: RegisteredSourceState,
    pub items: Vec<(EvidenceItem, String)>,
}

/// Why `name` cannot name a registered graph, if it cannot. A name is 1 to 40 characters of
/// lowercase letters, digits, `_` and `-`, starts with a letter, and is not a canonical graph.
///
/// # Errors
///
/// `KNOWLEDGE_GRAPH_NAME_INVALID` with the reason.
pub fn check_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= 40
        && name.as_bytes()[0].is_ascii_lowercase()
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        });
    if !valid {
        return Err(format!(
            "KNOWLEDGE_GRAPH_NAME_INVALID: '{name}' is not a graph name. Use 1 to 40 lowercase letters, digits, '_' or '-', starting with a letter."
        ));
    }
    if RESERVED_NAMES.contains(&name) {
        return Err(format!(
            "KNOWLEDGE_GRAPH_NAME_INVALID: '{name}' is a canonical graph. Register a further graph under another name."
        ));
    }
    Ok(())
}

/// The store namespace of the registered graph `name` in `workspace_id`: `<name>:<workspace_id>`.
///
/// # Errors
///
/// As [`check_name`].
pub fn registered_namespace(name: &str, workspace_id: &str) -> Result<String, String> {
    check_name(name)?;
    Ok(format!("{name}:{workspace_id}"))
}

/// Publish the snapshot of the registered graph `name` for `workspace_id`, replacing the one of
/// the same version. Every record must use [`registered_namespace`] and `version`, and every node
/// and edge must name a source of the snapshot.
///
/// # Errors
///
/// [`StoreError`] for an invalid name, a snapshot that fails the store's checks, or SQLite.
pub fn register_graph(
    store: &mut KnowledgeStore,
    workspace_id: &str,
    name: &str,
    version: &str,
    sources: Vec<Value>,
    nodes: Vec<Value>,
    edges: Vec<Value>,
) -> Result<SnapshotCounts, StoreError> {
    if workspace_id.trim().is_empty() || version.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_GRAPH_SCOPE_INVALID: A registered graph needs a workspace id and a version."
                .to_owned(),
        ));
    }
    let namespace = registered_namespace(name, workspace_id)?;
    let snapshot = GraphSnapshot::new(namespace, version, sources, nodes, edges)?;
    store.replace_snapshot(&snapshot)
}

/// The graphs that `workspace_id` registered, ordered by name and version. A namespace counts
/// when it is `<name>:<workspace_id>` for a valid name that is not a canonical graph.
///
/// # Errors
///
/// [`StoreError`] when SQLite cannot be read.
pub fn registered_graphs(
    store: &KnowledgeStore,
    workspace_id: &str,
) -> Result<Vec<RegisteredGraph>, StoreError> {
    if workspace_id.trim().is_empty() {
        return Ok(Vec::new());
    }
    let suffix = format!(":{workspace_id}");
    let graphs: BTreeSet<RegisteredGraph> = store
        .graph_scopes()?
        .into_iter()
        .filter_map(|(namespace, version)| {
            let name = namespace.strip_suffix(&suffix)?;
            check_name(name).ok()?;
            Some(RegisteredGraph {
                name: name.to_owned(),
                version,
            })
        })
        .collect();
    Ok(graphs.into_iter().collect())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// The evidence item of one node that a graph query returned, or `None` for a node without a
/// source. The content is the node's `metadata.content` when it is a string, else its label.
fn node_item(graph: &RegisteredGraph, node: &Value) -> Option<EvidenceItem> {
    let kind = node["type"].as_str().unwrap_or_default();
    let key = node["key"].as_str().unwrap_or_default();
    let source = node["sources"].as_array()?.first()?;
    let content = node["metadata"]["content"]
        .as_str()
        .or_else(|| node["label"].as_str())
        .unwrap_or_default()
        .to_owned();
    let span = source["location"]
        .as_str()
        .filter(|location| !location.is_empty())
        .or_else(|| source["key"].as_str())
        .unwrap_or_default();
    Some(EvidenceItem {
        id: format!("{}:{kind}:{key}", graph.name),
        namespace: GraphNamespace::Registered,
        kind: kind.to_owned(),
        mandatory: false,
        source: EvidenceSourceRef {
            id: source["id"].as_str().unwrap_or_default().to_owned(),
            revision: source["revision"]
                .as_str()
                .filter(|revision| !revision.is_empty())
                .unwrap_or(&graph.version)
                .to_owned(),
            span: span.to_owned(),
            sha256: sha256_hex(content.as_bytes()),
        },
        selection_reason: String::new(),
        content,
    })
}

/// Query the registered graph `graph` of `workspace_id` once for each seed, with the store's
/// bounded traversal (`depth` 0 to 3, `limit` 1 to 40 nodes a seed). The state pins the snapshot
/// by its digest. A graph without a snapshot is `missing`. Items are ordered by id, and each keeps
/// the first seed, in seed order, that found it.
///
/// # Errors
///
/// [`StoreError`] when the store cannot be read.
pub fn retrieve_registered_graph(
    store: &KnowledgeStore,
    workspace_id: &str,
    graph: &RegisteredGraph,
    seeds: &BTreeSet<String>,
    depth: i64,
    limit: i64,
) -> Result<RegisteredRetrieval, StoreError> {
    store.with_consistent_read(|pinned| -> Result<RegisteredRetrieval, StoreError> {
        let namespace = registered_namespace(&graph.name, workspace_id)?;
        let Some(snapshot) = pinned.load_snapshot(&namespace, &graph.version)? else {
            return Ok(RegisteredRetrieval {
                state: RegisteredSourceState {
                    name: graph.name.clone(),
                    version: graph.version.clone(),
                    status: SourceStatus::Missing,
                    snapshot_sha256: None,
                },
                items: Vec::new(),
            });
        };
        let mut items: BTreeMap<String, (EvidenceItem, String)> = BTreeMap::new();
        for seed in seeds {
            let seed = seed.trim();
            if seed.is_empty() {
                continue;
            }
            let query = GraphQuery::new(
                &namespace,
                &graph.version,
                seed,
                depth.clamp(0, 3),
                limit.clamp(1, 40),
                &[],
            )?;
            for node in pinned.query(&query)?.nodes {
                if let Some(item) = node_item(graph, &node) {
                    items
                        .entry(item.id.clone())
                        .or_insert_with(|| (item, seed.to_owned()));
                }
            }
        }
        Ok(RegisteredRetrieval {
            state: RegisteredSourceState {
                name: graph.name.clone(),
                version: graph.version.clone(),
                status: SourceStatus::Available,
                snapshot_sha256: Some(snapshot.snapshot_digest()),
            },
            items: items.into_values().collect(),
        })
    })
}
