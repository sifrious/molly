//! One graph snapshot for a namespace and version, ported from
//! `src/Knowledge/GraphSnapshot.php` (with the records from `GraphSource`, `GraphNode` and
//! `GraphEdge`).

use serde_json::Value;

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

impl GraphSnapshot {
    /// Mirrors `GraphSnapshot::fromArray`, then the constructor checks. The `Err` text is the PHP
    /// exception message. Checks run in this order and the first failure wins:
    ///
    /// 1. Each of `namespace`, `version`, `sources`, `nodes`, `edges` must be present (a null value
    ///    counts as present): `KNOWLEDGE_SNAPSHOT_INVALID: Cached snapshot is missing <key>.`
    ///    A payload that is not an object (for example `[]`) reports `namespace` missing.
    /// 2. `namespace` and `version` must be strings: `KNOWLEDGE_SNAPSHOT_INVALID: namespace and
    ///    version must be strings.`
    /// 3. `sources`, `nodes` and `edges` must be arrays or objects: `KNOWLEDGE_SNAPSHOT_INVALID:
    ///    sources, nodes, and edges must be lists.` A JSON object is accepted and its values are
    ///    read in order, like a PHP array.
    /// 4. Sources, then nodes, then edges are read row by row. Messages: `Each source must be an
    ///    object.`, `Source field <name> must be a string.` (checked for namespace, version, type,
    ///    key, title in that order), `Source metadata must be an object.` (when `metadata` is set
    ///    and not null and not an array/object), `Each node needs string fields and source_ids
    ///    list.`, `Node field <name> must be a string.` (namespace, version, type, key, label),
    ///    `Node source_ids must be strings.`, and the same three for edges (relation, from, to) with
    ///    `Each edge needs string fields and source_ids list.` and `Edge source_ids must be
    ///    strings.` All are prefixed `KNOWLEDGE_SNAPSHOT_INVALID: `.
    /// 5. `location`, `revision` and `digest` of a source are kept only when they are strings,
    ///    otherwise they become null. `metadata` of a source, a node or an edge is kept when it is
    ///    an array or object, otherwise it becomes the empty array (nodes and edges never reject a
    ///    non-array `metadata`).
    /// 6. The constructor checks, in this order: duplicate ids per kind (sources, nodes, edges):
    ///    `KNOWLEDGE_ID_DUPLICATE: Duplicate <source|node|edge> id in the snapshot.`; every record
    ///    must share the snapshot namespace and version: `KNOWLEDGE_SCOPE_INVALID: Snapshot records
    ///    must use one namespace and version.`; then for each node (in order) and then each edge:
    ///    an empty `source_ids` gives `KNOWLEDGE_PROVENANCE_REQUIRED: Every node and edge needs a
    ///    source.`, an unknown source id gives `KNOWLEDGE_SOURCE_INVALID: A node or edge refers to a
    ///    source outside its snapshot.`, and for an edge an endpoint that is not a node id gives
    ///    `KNOWLEDGE_EDGE_INVALID: Every edge must connect nodes in the same snapshot.`
    ///
    /// Record ids come from `crate::record_ids`.
    #[allow(unused_variables)]
    pub fn from_value(payload: &Value) -> Result<GraphSnapshot, String> {
        todo!("MME-9513: port GraphSnapshot::fromArray")
    }

    /// Mirrors `GraphSnapshot::toArray`: keys `namespace`, `version`, `sources`, `nodes`, `edges`;
    /// source rows have keys `namespace`, `version`, `type`, `key`, `title`, `location`,
    /// `revision`, `digest`, `metadata`; node rows `namespace`, `version`, `type`, `key`, `label`,
    /// `source_ids`, `metadata`; edge rows `namespace`, `version`, `relation`, `from`, `to`,
    /// `source_ids`, `metadata`. An empty `metadata` is the empty JSON array `[]`.
    pub fn to_value(&self) -> Value {
        todo!("MME-9513: port GraphSnapshot::toArray")
    }

    /// Mirrors `GraphSnapshot::merge`. A different namespace or version gives
    /// `KNOWLEDGE_SCOPE_INVALID: Snapshot records must use one namespace and version.` Records of
    /// each kind are combined left then right by id. Two records with one id must be identical
    /// (PHP compares their serialized form), otherwise `KNOWLEDGE_ID_CONFLICT: Conflicting <kind>
    /// records share id <id>.` The result is sorted by id ascending (byte order of the hex
    /// string) and then checked by the same constructor checks as `from_value`.
    #[allow(unused_variables)]
    pub fn merge(&self, other: &GraphSnapshot) -> Result<GraphSnapshot, String> {
        todo!("MME-9513: port GraphSnapshot::merge")
    }
}
