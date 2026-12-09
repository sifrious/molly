//! Record ids, ported from `GraphNode::id`, `GraphSource::id` and `GraphEdge::id` in
//! `src/Knowledge`.
//!
//! PHP computes `hash('sha256', implode("\0", $parts))`: the parts joined with one NUL byte
//! between each pair, hashed with SHA-256 and written as 64 lowercase hex characters. Parts
//! that contain NUL can therefore collide, exactly as they do in PHP.

// sha2 is this crate's hashing dependency; the port of these functions uses it.
use sha2 as _;

/// The id of a graph node: the hash of namespace, version, type and key.
pub fn node_id(_namespace: &str, _version: &str, _node_type: &str, _key: &str) -> String {
    todo!("MME-9513: port GraphNode::id")
}

/// The id of a graph source. It uses the same parts and formula as a node id.
pub fn source_id(_namespace: &str, _version: &str, _source_type: &str, _key: &str) -> String {
    todo!("MME-9513: port GraphSource::id")
}

/// The id of a graph edge: the hash of namespace, version, relation, from and to.
pub fn edge_id(
    _namespace: &str,
    _version: &str,
    _relation: &str,
    _from: &str,
    _to: &str,
) -> String {
    todo!("MME-9513: port GraphEdge::id")
}
