//! One graph snapshot for a namespace and version, ported from
//! `src/Knowledge/GraphSnapshot.php` (with the records from `GraphSource`, `GraphNode` and
//! `GraphEdge`).

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::record_ids::{edge_id, node_id, source_id};

/// A canonical snapshot. Each row is kept as the normalized `toArray` object of its record, so
/// `to_value` can emit it unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphSnapshot {
    pub namespace: String,
    pub version: String,
    pub sources: Vec<Value>,
    pub nodes: Vec<Value>,
    pub edges: Vec<Value>,
}

fn is_array_or_object(v: &Value) -> bool {
    matches!(v, Value::Array(_) | Value::Object(_))
}

fn list_values(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    }
}

fn normalize_metadata(v: Option<&Value>) -> Value {
    match v {
        Some(val) if is_array_or_object(val) => val.clone(),
        _ => Value::Array(Vec::new()),
    }
}

fn opt_string_or_null(v: Option<&Value>) -> Value {
    match v.and_then(Value::as_str) {
        Some(s) => Value::String(s.to_string()),
        None => Value::Null,
    }
}

fn record_source_id(row: &Value) -> String {
    let ns = row.get("namespace").and_then(Value::as_str).unwrap_or("");
    let ver = row.get("version").and_then(Value::as_str).unwrap_or("");
    let ty = row.get("type").and_then(Value::as_str).unwrap_or("");
    let key = row.get("key").and_then(Value::as_str).unwrap_or("");
    source_id(ns, ver, ty, key)
}

fn record_node_id(row: &Value) -> String {
    let ns = row.get("namespace").and_then(Value::as_str).unwrap_or("");
    let ver = row.get("version").and_then(Value::as_str).unwrap_or("");
    let ty = row.get("type").and_then(Value::as_str).unwrap_or("");
    let key = row.get("key").and_then(Value::as_str).unwrap_or("");
    node_id(ns, ver, ty, key)
}

fn record_edge_id(row: &Value) -> String {
    let ns = row.get("namespace").and_then(Value::as_str).unwrap_or("");
    let ver = row.get("version").and_then(Value::as_str).unwrap_or("");
    let rel = row.get("relation").and_then(Value::as_str).unwrap_or("");
    let from = row.get("from").and_then(Value::as_str).unwrap_or("");
    let to = row.get("to").and_then(Value::as_str).unwrap_or("");
    edge_id(ns, ver, rel, from, to)
}

/// Canonical form of one record for digest purposes: object keys sorted, and `source_ids`
/// sorted and de-duplicated. The store keeps provenance links as an unordered set and loads
/// them ordered by source id, so the digest must not depend on `source_ids` order.
fn canonicalize_record(v: &Value) -> Value {
    let mut out = canonicalize_value(v);
    if let Some(Value::Array(ids)) = out.get_mut("source_ids") {
        ids.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        ids.dedup();
    }
    out
}

fn canonicalize_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut sorted: BTreeMap<&String, Value> = BTreeMap::new();
            for (k, val) in map {
                sorted.insert(k, canonicalize_value(val));
            }
            let mut out = Map::new();
            for (k, val) in sorted {
                out.insert(k.clone(), val);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_value).collect()),
        other => other.clone(),
    }
}

fn validate_snapshot(
    namespace: &str,
    version: &str,
    sources: &[Value],
    nodes: &[Value],
    edges: &[Value],
) -> Result<(), String> {
    // 1. Unique IDs per kind.
    let mut source_ids = HashSet::new();
    for s in sources {
        let id = record_source_id(s);
        if !source_ids.insert(id) {
            return Err("KNOWLEDGE_ID_DUPLICATE: Duplicate source id in the snapshot.".to_string());
        }
    }
    let mut node_ids = HashSet::new();
    for n in nodes {
        let id = record_node_id(n);
        if !node_ids.insert(id) {
            return Err("KNOWLEDGE_ID_DUPLICATE: Duplicate node id in the snapshot.".to_string());
        }
    }
    let mut edge_ids = HashSet::new();
    for e in edges {
        let id = record_edge_id(e);
        if !edge_ids.insert(id) {
            return Err("KNOWLEDGE_ID_DUPLICATE: Duplicate edge id in the snapshot.".to_string());
        }
    }

    // 2. Scope check across all records.
    for row in sources.iter().chain(nodes.iter()).chain(edges.iter()) {
        let ns = row.get("namespace").and_then(Value::as_str).unwrap_or("");
        let ver = row.get("version").and_then(Value::as_str).unwrap_or("");
        if ns != namespace || ver != version {
            return Err(
                "KNOWLEDGE_SCOPE_INVALID: Snapshot records must use one namespace and version."
                    .to_string(),
            );
        }
    }

    // 3. Provenance on nodes.
    for n in nodes {
        let sids = n
            .get("source_ids")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if sids.is_empty() {
            return Err(
                "KNOWLEDGE_PROVENANCE_REQUIRED: Every node and edge needs a source.".to_string(),
            );
        }
        for sid in sids {
            let s = sid.as_str().unwrap_or("");
            if !source_ids.contains(s) {
                return Err(
                    "KNOWLEDGE_SOURCE_INVALID: A node or edge refers to a source outside its snapshot."
                        .to_string(),
                );
            }
        }
    }

    // 4. Provenance and endpoints on edges.
    for e in edges {
        let sids = e
            .get("source_ids")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if sids.is_empty() {
            return Err(
                "KNOWLEDGE_PROVENANCE_REQUIRED: Every node and edge needs a source.".to_string(),
            );
        }
        for sid in sids {
            let s = sid.as_str().unwrap_or("");
            if !source_ids.contains(s) {
                return Err(
                    "KNOWLEDGE_SOURCE_INVALID: A node or edge refers to a source outside its snapshot."
                        .to_string(),
                );
            }
        }
        let from = e.get("from").and_then(Value::as_str).unwrap_or("");
        let to = e.get("to").and_then(Value::as_str).unwrap_or("");
        if !node_ids.contains(from) || !node_ids.contains(to) {
            return Err(
                "KNOWLEDGE_EDGE_INVALID: Every edge must connect nodes in the same snapshot."
                    .to_string(),
            );
        }
    }

    Ok(())
}

impl GraphSnapshot {
    /// Constructs and validates a `GraphSnapshot` directly from normalized record rows.
    pub fn new(
        namespace: impl Into<String>,
        version: impl Into<String>,
        sources: Vec<Value>,
        nodes: Vec<Value>,
        edges: Vec<Value>,
    ) -> Result<Self, String> {
        let namespace = namespace.into();
        let version = version.into();
        validate_snapshot(&namespace, &version, &sources, &nodes, &edges)?;
        Ok(Self {
            namespace,
            version,
            sources,
            nodes,
            edges,
        })
    }

    /// Mirrors `GraphSnapshot::fromArray`, then the constructor checks.
    pub fn from_value(payload: &Value) -> Result<GraphSnapshot, String> {
        let obj = match payload.as_object() {
            Some(m) => m,
            None => {
                return Err(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Cached snapshot is missing namespace.".to_string(),
                );
            }
        };

        for key in ["namespace", "version", "sources", "nodes", "edges"] {
            if !obj.contains_key(key) {
                return Err(format!(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Cached snapshot is missing {key}."
                ));
            }
        }

        let Some(namespace) = obj.get("namespace").and_then(Value::as_str) else {
            return Err(
                "KNOWLEDGE_SNAPSHOT_INVALID: namespace and version must be strings.".to_string(),
            );
        };
        let Some(version) = obj.get("version").and_then(Value::as_str) else {
            return Err(
                "KNOWLEDGE_SNAPSHOT_INVALID: namespace and version must be strings.".to_string(),
            );
        };

        let raw_sources = &obj["sources"];
        let raw_nodes = &obj["nodes"];
        let raw_edges = &obj["edges"];
        if !is_array_or_object(raw_sources)
            || !is_array_or_object(raw_nodes)
            || !is_array_or_object(raw_edges)
        {
            return Err(
                "KNOWLEDGE_SNAPSHOT_INVALID: sources, nodes, and edges must be lists.".to_string(),
            );
        }

        let mut sources = Vec::new();
        for row in list_values(raw_sources) {
            if !is_array_or_object(row) {
                return Err(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Each source must be an object.".to_string()
                );
            }
            for required in ["namespace", "version", "type", "key", "title"] {
                if !matches!(row.get(required), Some(Value::String(_))) {
                    return Err(format!(
                        "KNOWLEDGE_SNAPSHOT_INVALID: Source field {required} must be a string."
                    ));
                }
            }
            if let Some(meta) = row.get("metadata")
                && !meta.is_null()
                && !is_array_or_object(meta)
            {
                return Err(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Source metadata must be an object.".to_string(),
                );
            }
            let mut m = Map::new();
            m.insert("namespace".to_string(), row["namespace"].clone());
            m.insert("version".to_string(), row["version"].clone());
            m.insert("type".to_string(), row["type"].clone());
            m.insert("key".to_string(), row["key"].clone());
            m.insert("title".to_string(), row["title"].clone());
            m.insert(
                "location".to_string(),
                opt_string_or_null(row.get("location")),
            );
            m.insert(
                "revision".to_string(),
                opt_string_or_null(row.get("revision")),
            );
            m.insert("digest".to_string(), opt_string_or_null(row.get("digest")));
            m.insert(
                "metadata".to_string(),
                normalize_metadata(row.get("metadata")),
            );
            sources.push(Value::Object(m));
        }

        let mut nodes = Vec::new();
        for row in list_values(raw_nodes) {
            let Some(raw_sids) = row.get("source_ids").filter(|v| is_array_or_object(v)) else {
                return Err(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Each node needs string fields and source_ids list."
                        .to_string(),
                );
            };
            if !is_array_or_object(row) {
                return Err(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Each node needs string fields and source_ids list."
                        .to_string(),
                );
            }
            for required in ["namespace", "version", "type", "key", "label"] {
                if !matches!(row.get(required), Some(Value::String(_))) {
                    return Err(format!(
                        "KNOWLEDGE_SNAPSHOT_INVALID: Node field {required} must be a string."
                    ));
                }
            }
            let mut sids = Vec::new();
            for sid in list_values(raw_sids) {
                let Some(s) = sid.as_str() else {
                    return Err(
                        "KNOWLEDGE_SNAPSHOT_INVALID: Node source_ids must be strings.".to_string(),
                    );
                };
                sids.push(Value::String(s.to_string()));
            }
            let mut m = Map::new();
            m.insert("namespace".to_string(), row["namespace"].clone());
            m.insert("version".to_string(), row["version"].clone());
            m.insert("type".to_string(), row["type"].clone());
            m.insert("key".to_string(), row["key"].clone());
            m.insert("label".to_string(), row["label"].clone());
            m.insert("source_ids".to_string(), Value::Array(sids));
            m.insert(
                "metadata".to_string(),
                normalize_metadata(row.get("metadata")),
            );
            nodes.push(Value::Object(m));
        }

        let mut edges = Vec::new();
        for row in list_values(raw_edges) {
            let Some(raw_sids) = row.get("source_ids").filter(|v| is_array_or_object(v)) else {
                return Err(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Each edge needs string fields and source_ids list."
                        .to_string(),
                );
            };
            if !is_array_or_object(row) {
                return Err(
                    "KNOWLEDGE_SNAPSHOT_INVALID: Each edge needs string fields and source_ids list."
                        .to_string(),
                );
            }
            for required in ["namespace", "version", "relation", "from", "to"] {
                if !matches!(row.get(required), Some(Value::String(_))) {
                    return Err(format!(
                        "KNOWLEDGE_SNAPSHOT_INVALID: Edge field {required} must be a string."
                    ));
                }
            }
            let mut sids = Vec::new();
            for sid in list_values(raw_sids) {
                let Some(s) = sid.as_str() else {
                    return Err(
                        "KNOWLEDGE_SNAPSHOT_INVALID: Edge source_ids must be strings.".to_string(),
                    );
                };
                sids.push(Value::String(s.to_string()));
            }
            let mut m = Map::new();
            m.insert("namespace".to_string(), row["namespace"].clone());
            m.insert("version".to_string(), row["version"].clone());
            m.insert("relation".to_string(), row["relation"].clone());
            m.insert("from".to_string(), row["from"].clone());
            m.insert("to".to_string(), row["to"].clone());
            m.insert("source_ids".to_string(), Value::Array(sids));
            m.insert(
                "metadata".to_string(),
                normalize_metadata(row.get("metadata")),
            );
            edges.push(Value::Object(m));
        }

        validate_snapshot(namespace, version, &sources, &nodes, &edges)?;

        Ok(GraphSnapshot {
            namespace: namespace.to_string(),
            version: version.to_string(),
            sources,
            nodes,
            edges,
        })
    }

    /// Mirrors `GraphSnapshot::toArray`.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "namespace".to_string(),
            Value::String(self.namespace.clone()),
        );
        map.insert("version".to_string(), Value::String(self.version.clone()));
        map.insert("sources".to_string(), Value::Array(self.sources.clone()));
        map.insert("nodes".to_string(), Value::Array(self.nodes.clone()));
        map.insert("edges".to_string(), Value::Array(self.edges.clone()));
        Value::Object(map)
    }

    /// Mirrors `GraphSnapshot::merge`.
    pub fn merge(&self, other: &GraphSnapshot) -> Result<GraphSnapshot, String> {
        if other.namespace != self.namespace || other.version != self.version {
            return Err(
                "KNOWLEDGE_SCOPE_INVALID: Snapshot records must use one namespace and version."
                    .to_string(),
            );
        }

        let sources = merge_records(&self.sources, &other.sources, "source", record_source_id)?;
        let nodes = merge_records(&self.nodes, &other.nodes, "node", record_node_id)?;
        let edges = merge_records(&self.edges, &other.edges, "edge", record_edge_id)?;

        GraphSnapshot::new(
            self.namespace.clone(),
            self.version.clone(),
            sources,
            nodes,
            edges,
        )
    }

    /// Computes a deterministic SHA-256 hex digest over the snapshot's canonical records,
    /// independent of input record insertion order.
    pub fn snapshot_digest(&self) -> String {
        let mut sources_by_id: BTreeMap<String, Value> = BTreeMap::new();
        for s in &self.sources {
            sources_by_id.insert(record_source_id(s), canonicalize_record(s));
        }
        let mut nodes_by_id: BTreeMap<String, Value> = BTreeMap::new();
        for n in &self.nodes {
            nodes_by_id.insert(record_node_id(n), canonicalize_record(n));
        }
        let mut edges_by_id: BTreeMap<String, Value> = BTreeMap::new();
        for e in &self.edges {
            edges_by_id.insert(record_edge_id(e), canonicalize_record(e));
        }

        let mut canonical = Map::new();
        canonical.insert(
            "namespace".to_string(),
            Value::String(self.namespace.clone()),
        );
        canonical.insert("version".to_string(), Value::String(self.version.clone()));
        canonical.insert(
            "sources".to_string(),
            Value::Array(sources_by_id.into_values().collect()),
        );
        canonical.insert(
            "nodes".to_string(),
            Value::Array(nodes_by_id.into_values().collect()),
        );
        canonical.insert(
            "edges".to_string(),
            Value::Array(edges_by_id.into_values().collect()),
        );

        let bytes = serde_json::to_vec(&Value::Object(canonical))
            .expect("canonical snapshot serialization cannot fail");
        let mut hasher = Sha256::new();
        hasher.update(b"molly.graph_snapshot.v1\0");
        hasher.update(&bytes);
        format!("{:x}", hasher.finalize())
    }
}

fn merge_records(
    left: &[Value],
    right: &[Value],
    kind: &str,
    id_fn: fn(&Value) -> String,
) -> Result<Vec<Value>, String> {
    let mut by_id: BTreeMap<String, Value> = BTreeMap::new();
    for rec in left.iter().chain(right.iter()) {
        let id = id_fn(rec);
        if let Some(existing) = by_id.get(&id) {
            if existing != rec {
                return Err(format!(
                    "KNOWLEDGE_ID_CONFLICT: Conflicting {kind} records share id {id}."
                ));
            }
            continue;
        }
        by_id.insert(id, rec.clone());
    }
    Ok(by_id.into_values().collect())
}
