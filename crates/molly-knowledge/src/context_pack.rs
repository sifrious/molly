//! Just-in-time context packs for agent adapters, ported from
//! `src/Knowledge/ContextPack.php`. A pack is not raw graph storage.

use serde_json::Value;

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
        _status: &str,
        _version: Option<&str>,
        _query: Value,
        _items: Vec<Value>,
        _reason: &str,
    ) -> Result<Self, String> {
        todo!("MME-9513: port ContextPack::__construct")
    }

    /// The PHP `toArray` shape, with keys in this order: `schema`, `status`, `version`,
    /// `query`, `items` (as given), `concepts` (each item's `concept` string, in order),
    /// `neighborhoods` (one object per item with exactly `concept`, `matched`, `truncated`,
    /// `selection_reason`, `nodes`, `edges`, `sources`, in that order, copied from the item)
    /// and `reason`.
    pub fn to_value(&self) -> Value {
        todo!("MME-9513: port ContextPack::toArray")
    }
}
