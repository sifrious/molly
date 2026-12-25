//! `Sifrious\Molly\Seams\SeamGraphRecords`: graph sources, nodes and edges collected by stable ID
//! and emitted sorted. Each row has the shape `GraphSnapshot::toArray` gives it, without the
//! namespace and version, and with its `id` first.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::seam_error::SeamFailure;
use crate::seam_packs::encode_plain;

/// `hash('sha256', ...)` as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// `SeamGraphRecords::digest`: the SHA-256 of the value written with `json_encode` and
/// `JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION`.
pub fn digest(value: &Value) -> Result<String, SeamFailure> {
    Ok(sha256_hex(encode_plain(value)?.as_bytes()))
}

/// A metadata array: an empty one is `[]`, as in PHP.
pub fn metadata(map: Map<String, Value>) -> Value {
    if map.is_empty() {
        Value::Array(Vec::new())
    } else {
        Value::Object(map)
    }
}

fn unique(sources: &[String]) -> Vec<Value> {
    let mut kept: Vec<&String> = Vec::new();
    for source in sources {
        if !kept.contains(&source) {
            kept.push(source);
        }
    }
    kept.into_iter().map(|id| json!(id)).collect()
}

/// The records of one projection.
pub struct Records {
    namespace: &'static str,
    version: &'static str,
    sources: BTreeMap<String, Value>,
    nodes: BTreeMap<String, Value>,
    edges: BTreeMap<String, Value>,
}

/// The sorted records of a projection.
pub struct Serialized {
    pub sources: Vec<Value>,
    pub nodes: Vec<Value>,
    pub edges: Vec<Value>,
}

/// PHP compares `serialize()` text, so key order and number types count as differences.
fn same_record(left: &Value, right: &Value) -> bool {
    serde_json::to_string(left).ok() == serde_json::to_string(right).ok()
}

fn keep(
    records: &mut BTreeMap<String, Value>,
    id: &str,
    row: Value,
) -> Result<String, SeamFailure> {
    if let Some(existing) = records.get(id)
        && !same_record(existing, &row)
    {
        return Err(SeamFailure::new(
            "GRAPH_RECORD_CONFLICT",
            "Two different graph records share one ID.",
            id,
        ));
    }
    records.insert(id.to_owned(), row);
    Ok(id.to_owned())
}

impl Records {
    pub fn new(namespace: &'static str, version: &'static str) -> Self {
        Self {
            namespace,
            version,
            sources: BTreeMap::new(),
            nodes: BTreeMap::new(),
            edges: BTreeMap::new(),
        }
    }

    fn id(&self, parts: &[&str]) -> String {
        let mut all = vec![self.namespace, self.version];
        all.extend_from_slice(parts);
        sha256_hex(all.join("\0").as_bytes())
    }

    /// `SeamGraphRecords::source`. `location` defaults to the key.
    pub fn source(
        &mut self,
        kind: &str,
        key: &str,
        title: &str,
        digest: Option<&str>,
        meta: Value,
        location: Option<&str>,
    ) -> Result<String, SeamFailure> {
        let id = self.id(&[kind, key]);
        let row = json!({
            "id": id, "type": kind, "key": key, "title": title, "location": location.unwrap_or(key),
            "revision": null, "digest": digest, "metadata": meta,
        });
        keep(&mut self.sources, &id, row)
    }

    /// `SeamGraphRecords::node`.
    pub fn node(
        &mut self,
        kind: &str,
        key: &str,
        label: &str,
        sources: &[String],
        meta: Map<String, Value>,
    ) -> Result<String, SeamFailure> {
        let id = self.id(&[kind, key]);
        let row = json!({
            "id": id, "type": kind, "key": key, "label": label, "source_ids": unique(sources),
            "metadata": metadata(meta),
        });
        keep(&mut self.nodes, &id, row)
    }

    /// `SeamGraphRecords::edge`.
    pub fn edge(
        &mut self,
        relation: &str,
        from: &str,
        to: &str,
        sources: &[String],
        meta: Map<String, Value>,
    ) -> Result<(), SeamFailure> {
        let id = self.id(&[relation, from, to]);
        let row = json!({
            "id": id, "relation": relation, "from": from, "to": to, "source_ids": unique(sources),
            "metadata": metadata(meta),
        });
        keep(&mut self.edges, &id, row).map(|_| ())
    }

    /// `SeamGraphRecords::serialize`: each kind sorted by ID with `ksort(SORT_STRING)`.
    pub fn serialize(self) -> Serialized {
        Serialized {
            sources: self.sources.into_values().collect(),
            nodes: self.nodes.into_values().collect(),
            edges: self.edges.into_values().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(pairs: &[(&str, Value)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn ids_hash_namespace_version_type_and_key() {
        let records = Records::new("seams", "seam-graph-1");
        assert_eq!(
            records.id(&["pack", "a/b"]),
            sha256_hex(b"seams\0seam-graph-1\0pack\0a/b")
        );
    }

    #[test]
    fn the_same_record_twice_is_kept_once_and_a_different_one_conflicts() {
        let mut records = Records::new("seams", "seam-graph-1");
        let source = records
            .source("pack", "a", "A", None, metadata(Map::new()), None)
            .unwrap();
        for _ in 0..2 {
            records
                .node(
                    "pack",
                    "a",
                    "a",
                    &[source.clone(), source.clone()],
                    meta(&[("x", json!(1))]),
                )
                .unwrap();
        }
        let conflict = records
            .node("pack", "a", "a", &[source], meta(&[("x", json!(2))]))
            .unwrap_err();
        assert_eq!(conflict.code, "GRAPH_RECORD_CONFLICT");
        let rows = records.serialize();
        assert_eq!(rows.nodes.len(), 1);
        assert_eq!(rows.nodes[0]["source_ids"].as_array().unwrap().len(), 1);
        assert_eq!(rows.sources[0]["location"], "a");
        assert_eq!(rows.sources[0]["metadata"], json!([]));
    }

    #[test]
    fn rows_are_sorted_by_id() {
        let mut records = Records::new("seams", "seam-graph-1");
        let source = records
            .source("pack", "a", "A", None, metadata(Map::new()), None)
            .unwrap();
        for key in ["c", "a", "b", "d"] {
            records
                .node(
                    "pack",
                    key,
                    key,
                    std::slice::from_ref(&source),
                    meta(&[("k", json!(key))]),
                )
                .unwrap();
        }
        let ids: Vec<String> = records
            .serialize()
            .nodes
            .iter()
            .map(|node| node["id"].as_str().unwrap().to_owned())
            .collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
    }

    #[test]
    fn the_digest_covers_the_php_json_text() {
        assert_eq!(digest(&json!({"a": {}, "b": 1.0})).unwrap(), {
            sha256_hex(br#"{"a":[],"b":1.0}"#)
        });
    }
}
