//! Graph query results, ported from `src/Knowledge/GraphResult.php`.

use serde_json::Value;

/// The nodes and edges a graph query returned.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphResult {
    pub namespace: String,
    pub version: String,
    pub concept: String,
    pub nodes: Vec<Value>,
    pub edges: Vec<Value>,
    pub truncated: bool,
}

impl GraphResult {
    /// The PHP `toArray` shape, with keys in this order: `namespace`, `version`, `concept`,
    /// `nodes`, `edges`, `truncated`.
    pub fn to_value(&self) -> Value {
        todo!("MME-9513: port GraphResult::toArray")
    }
}
