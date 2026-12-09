//! Record ids, ported from `GraphNode::id`, `GraphSource::id` and `GraphEdge::id` in
//! `src/Knowledge`.
//!
//! PHP computes `hash('sha256', implode("\0", $parts))`: the parts joined with one NUL byte
//! between each pair, hashed with SHA-256 and written as 64 lowercase hex characters. Parts
//! that contain NUL can therefore collide, exactly as they do in PHP.

// sha2 is this crate's hashing dependency; the port of these functions uses it.
use sha2::{Digest, Sha256};

/// The id of a graph node: the hash of namespace, version, type and key.
pub fn node_id(namespace: &str, version: &str, node_type: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(namespace);
    hasher.update("\0");
    hasher.update(version);
    hasher.update("\0");
    hasher.update(node_type);
    hasher.update("\0");
    hasher.update(key);
    format!("{:x}", hasher.finalize())
}

/// The id of a graph source. It uses the same parts and formula as a node id.
pub fn source_id(namespace: &str, version: &str, source_type: &str, key: &str) -> String {
    node_id(namespace, version, source_type, key)
}

/// The id of a graph edge: the hash of namespace, version, relation, from and to.
pub fn edge_id(namespace: &str, version: &str, relation: &str, from: &str, to: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(namespace);
    hasher.update("\0");
    hasher.update(version);
    hasher.update("\0");
    hasher.update(relation);
    hasher.update("\0");
    hasher.update(from);
    hasher.update("\0");
    hasher.update(to);
    format!("{:x}", hasher.finalize())
}
