//! Graph query results, ported from `src/Knowledge/GraphResult.php`.

use serde_json::{Map, Value};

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
        let mut map = Map::new();
        map.insert(
            "namespace".to_string(),
            Value::String(self.namespace.clone()),
        );
        map.insert("version".to_string(), Value::String(self.version.clone()));
        map.insert("concept".to_string(), Value::String(self.concept.clone()));
        map.insert("nodes".to_string(), Value::Array(self.nodes.clone()));
        map.insert("edges".to_string(), Value::Array(self.edges.clone()));
        map.insert("truncated".to_string(), Value::Bool(self.truncated));
        Value::Object(map)
    }
}
