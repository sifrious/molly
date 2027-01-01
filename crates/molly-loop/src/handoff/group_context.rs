//! What the supervisor of a group adds to the input of a step.

use crate::step::Step;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Context and guidance that the supervisor of a group wrote for one step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GroupContext {
    /// What the supervisor wants the step to know.
    pub guidance: Option<String>,
    /// Fields of earlier records that the step does not receive otherwise.
    pub copied: Vec<CopiedField>,
}

/// One field of an earlier record, and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CopiedField {
    /// The step whose record it is.
    pub from: Step,
    /// The digest of that record.
    pub sha256: String,
    /// Where the field is in the record, such as `plan.files`.
    pub field: String,
    /// The value, as the record has it.
    pub value: Value,
}
