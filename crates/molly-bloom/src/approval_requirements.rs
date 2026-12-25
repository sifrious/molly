//! The approvals a task needs, ported from `src/Contracts/ApprovalRequirements.php`.

use serde_json::{Value, json};

use crate::json_scalars::boolean;

/// Which steps wait for a person's approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalRequirements {
    pub before_pull_request: bool,
    pub before_merge: bool,
    pub before_remote_dispatch: bool,
}

impl ApprovalRequirements {
    /// `ApprovalRequirements::defaults`: every step waits for approval.
    pub fn defaults() -> Self {
        Self {
            before_pull_request: true,
            before_merge: true,
            before_remote_dispatch: true,
        }
    }

    /// `ApprovalRequirements::fromArray`: three JSON booleans, read in this order.
    ///
    /// # Errors
    ///
    /// `CONTRACT_FIELD_INVALID: {key} must be a boolean.` for the first one that is not.
    pub fn from_value(data: &Value) -> Result<Self, String> {
        Ok(Self {
            before_pull_request: boolean(data, "before_pull_request")?,
            before_merge: boolean(data, "before_merge")?,
            before_remote_dispatch: boolean(data, "before_remote_dispatch")?,
        })
    }

    /// `ApprovalRequirements::toArray`.
    pub fn to_value(&self) -> Value {
        json!({
            "before_pull_request": self.before_pull_request,
            "before_merge": self.before_merge,
            "before_remote_dispatch": self.before_remote_dispatch,
        })
    }
}
