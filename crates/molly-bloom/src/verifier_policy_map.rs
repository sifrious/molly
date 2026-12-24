//! The verifier policies of a task, ported from `src/Contracts/VerifierPolicyMap.php`,
//! `src/Verification/VerifierPolicy.php` and `src/Verification/FailureAction.php`.

use molly_phpjson::{Key, key_from_str};
use serde_json::{Map, Value, json};

use crate::json_lists::is_list;
use crate::json_scalars::string;

/// `VerifierPolicy`: whether a verifier's result can block the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifierPolicy {
    Required,
    Advisory,
}

impl VerifierPolicy {
    /// The backing string of the case (`->value` in PHP).
    pub fn as_str(self) -> &'static str {
        match self {
            VerifierPolicy::Required => "required",
            VerifierPolicy::Advisory => "advisory",
        }
    }

    /// `VerifierPolicy::tryFrom`: exact and case sensitive.
    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "required" => Some(VerifierPolicy::Required),
            "advisory" => Some(VerifierPolicy::Advisory),
            _ => None,
        }
    }
}

/// `FailureAction`: what a failing verifier does to the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureAction {
    Retry,
    Fail,
    Warn,
}

impl FailureAction {
    /// The backing string of the case (`->value` in PHP).
    pub fn as_str(self) -> &'static str {
        match self {
            FailureAction::Retry => "retry",
            FailureAction::Fail => "fail",
            FailureAction::Warn => "warn",
        }
    }

    /// `FailureAction::tryFrom`: exact and case sensitive.
    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "retry" => Some(FailureAction::Retry),
            "fail" => Some(FailureAction::Fail),
            "warn" => Some(FailureAction::Warn),
            _ => None,
        }
    }
}

/// Verifier names, in order, each with its policy and failure action. A name is unique and is
/// never a string PHP would turn into an integer array key, such as `"7"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifierPolicyMap {
    entries: Vec<(String, VerifierPolicy, FailureAction)>,
}

impl VerifierPolicyMap {
    /// `VerifierPolicyMap::defaults`.
    pub fn defaults() -> Self {
        use FailureAction::{Fail, Retry, Warn};
        use VerifierPolicy::{Advisory, Required};

        let entries = [
            ("pest", Required, Retry),
            ("protected_test_integrity", Required, Fail),
            ("allowed_file_integrity", Required, Fail),
            ("sandbox_integrity", Required, Fail),
            ("parallel_join", Required, Retry),
            ("tarpit", Required, Retry),
            ("clever", Advisory, Warn),
            ("typesafe", Advisory, Warn),
        ];

        Self {
            entries: entries
                .into_iter()
                .map(|(name, policy, action)| (name.to_owned(), policy, action))
                .collect(),
        }
    }

    /// The entries in order.
    pub fn entries(&self) -> &[(String, VerifierPolicy, FailureAction)] {
        &self.entries
    }

    /// `VerifierPolicyMap::fromArray`: every key names a policy object with a known `policy` and
    /// `failure_action`.
    ///
    /// # Errors
    ///
    /// `CONTRACT_FIELD_INVALID: verifier_policies must map names to policy objects.` for an
    /// empty name, a name PHP holds as an integer key, or an entry that is not an object; the
    /// field errors of `JsonDocument` for `policy` and `failure_action`; and
    /// `CONTRACT_FIELD_INVALID: verifier_policies.{name} needs a known policy and failure_action.`
    pub fn from_value(data: &Value) -> Result<Self, String> {
        let empty = Map::new();
        let map = data.as_object().unwrap_or(&empty);
        let mut entries = Vec::new();
        for (name, entry) in map {
            let string_key = matches!(key_from_str(name), Key::Str(_));
            if !string_key || name.is_empty() || !entry.is_object() || is_list(entry) {
                return Err(
                    "CONTRACT_FIELD_INVALID: verifier_policies must map names to policy objects."
                        .to_owned(),
                );
            }

            let policy = VerifierPolicy::from_value(&string(entry, "policy")?);
            let action = FailureAction::from_value(&string(entry, "failure_action")?);
            let (Some(policy), Some(action)) = (policy, action) else {
                return Err(format!(
                    "CONTRACT_FIELD_INVALID: verifier_policies.{name} needs a known policy and failure_action."
                ));
            };
            entries.push((name.clone(), policy, action));
        }

        Ok(Self { entries })
    }

    /// `VerifierPolicyMap::toArray`. With no entries this is PHP's empty array, which
    /// `JsonDocument::encode` prints as `[]`.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (name, policy, action) in &self.entries {
            map.insert(
                name.clone(),
                json!({"policy": policy.as_str(), "failure_action": action.as_str()}),
            );
        }

        Value::Object(map)
    }
}
