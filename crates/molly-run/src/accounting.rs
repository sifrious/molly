//! What became of a run's model requests and what they cost, worked out from its journal.

use serde_json::Value;

use crate::next::Conclusion;
use crate::plan::Plan;

/// Every model request of a concluded run in the order it was sent, with its outcome.
#[must_use]
pub fn attempts(_plan: &Plan, _entries: &[Value]) -> Vec<Value> {
    Vec::new()
}

/// What the journal's last entry says about the run.
#[must_use]
pub fn summary(_requests: &[Value], _conclusion: &Conclusion, _wall_ms: u64) -> Value {
    Value::Null
}

/// The evidence bundle's `accounting.json`.
#[must_use]
pub fn accounting(_requests: &[Value], _summary: &Value, _epoch: u64) -> Value {
    Value::Null
}
