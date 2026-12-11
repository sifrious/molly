//! Just-in-time context packs for agent adapters, ported from
//! `src/Knowledge/ContextPack.php`. A pack is not raw graph storage.

use serde_json::{Value, json};

/// The schema name every pack carries.
pub const SCHEMA: &str = "molly.context_pack.v1";

/// A context pack for one prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct ContextPack {
    pub status: String,
    pub version: Option<String>,
    pub query: Value,
    pub items: Vec<Value>,
    pub reason: String,
}

impl ContextPack {
    /// Builds a pack. `status` must be exactly `advisory`, `empty` or `unavailable`;
    /// anything else gives
    /// `Err("CONTEXT_PACK_STATUS_INVALID: status must be advisory, empty, or unavailable.")`.
    pub fn new(
        status: &str,
        version: Option<&str>,
        query: Value,
        items: Vec<Value>,
        reason: &str,
    ) -> Result<Self, String> {
        if !["advisory", "empty", "unavailable"].contains(&status) {
            return Err(
                "CONTEXT_PACK_STATUS_INVALID: status must be advisory, empty, or unavailable."
                    .to_string(),
            );
        }
        Ok(ContextPack {
            status: status.to_string(),
            version: version.map(|v| v.to_string()),
            query,
            items,
            reason: reason.to_string(),
        })
    }

    /// The PHP `toArray` shape, with keys in this order: `schema`, `status`, `version`,
    /// `query`, `items` (as given), `concepts` (each item's `concept` string, in order),
    /// `neighborhoods` (one object per item with exactly `concept`, `matched`, `truncated`,
    /// `selection_reason`, `nodes`, `edges`, `sources`, in that order, copied from the item)
    /// and `reason`.
    pub fn to_value(&self) -> Value {
        let concepts = self
            .items
            .iter()
            .map(|item| item["concept"].as_str().unwrap_or_default().to_string())
            .collect::<Vec<_>>();
        let neighborhoods = self
            .items
            .iter()
            .map(|item| {
                json!({
                    "concept": item["concept"].as_str().unwrap_or_default(),
                    "matched": item["matched"],
                    "truncated": item["truncated"],
                    "selection_reason": item["selection_reason"],
                    "nodes": item["nodes"],
                    "edges": item["edges"],
                    "sources": item["sources"],
                })
            })
            .collect::<Vec<_>>();
        json!({
            "schema": SCHEMA,
            "status": self.status,
            "version": self.version,
            "query": self.query,
            "items": self.items,
            "concepts": concepts,
            "neighborhoods": neighborhoods,
            "reason": self.reason,
        })
    }
}
