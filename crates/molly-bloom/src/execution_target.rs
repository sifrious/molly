//! Where a task should run, ported from `src/Contracts/ExecutionTargetKind.php` and
//! `src/Contracts/ExecutionTargetRequest.php`.
//!
//! A local request names nothing. An Orb request names a registered Orb by name or ID in
//! `target_id`, or leaves `target_id` empty and requires a runtime, a model, or both.

use serde_json::{Map, Value};

use crate::json_ids::php_trim;
use crate::json_scalars::{optional_string, string};

/// `ExecutionTargetKind`, a PHP backed enum with the cases `local` and `orb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionTargetKind {
    Local,
    Orb,
}

impl ExecutionTargetKind {
    /// The backing string of the case (`->value` in PHP).
    pub fn as_str(self) -> &'static str {
        match self {
            ExecutionTargetKind::Local => "local",
            ExecutionTargetKind::Orb => "orb",
        }
    }

    /// `ExecutionTargetKind::tryFrom`: exact and case sensitive.
    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "local" => Some(ExecutionTargetKind::Local),
            "orb" => Some(ExecutionTargetKind::Orb),
            _ => None,
        }
    }
}

/// `ExecutionTargetRequest::RUNTIMES`.
pub const RUNTIMES: [&str; 2] = ["ollama", "amp"];

/// A request for where the task runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionTargetRequest {
    pub kind: ExecutionTargetKind,
    pub target_id: Option<String>,
    pub reason: Option<String>,
    pub runtime: Option<String>,
    pub model: Option<String>,
}

impl ExecutionTargetRequest {
    /// The PHP constructor.
    ///
    /// # Errors
    ///
    /// `CONTRACT_FIELD_INVALID` for an Orb request with no target, runtime or model, a local
    /// request that names a target, a runtime or a model, an unknown runtime, or a blank model.
    pub fn new(
        kind: ExecutionTargetKind,
        target_id: Option<String>,
        reason: Option<String>,
        runtime: Option<String>,
        model: Option<String>,
    ) -> Result<Self, String> {
        let local = kind == ExecutionTargetKind::Local;
        let no_target = target_id.as_deref().is_none_or(str::is_empty);
        if !local && no_target && runtime.is_none() && model.is_none() {
            return Err("CONTRACT_FIELD_INVALID: An Orb execution target needs a target_id. Name an Orb, or require a runtime or model.".to_owned());
        }
        if local && target_id.is_some() {
            return Err(
                "CONTRACT_FIELD_INVALID: A local execution target cannot name a remote target_id."
                    .to_owned(),
            );
        }
        if local && (runtime.is_some() || model.is_some()) {
            return Err("CONTRACT_FIELD_INVALID: A local execution target cannot require an Orb runtime or model.".to_owned());
        }
        if runtime
            .as_deref()
            .is_some_and(|runtime| !RUNTIMES.contains(&runtime))
        {
            return Err(
                "CONTRACT_FIELD_INVALID: execution_target.runtime must be ollama or amp."
                    .to_owned(),
            );
        }
        if model
            .as_deref()
            .is_some_and(|model| php_trim(model).is_empty())
        {
            return Err(
                "CONTRACT_FIELD_INVALID: execution_target.model cannot be empty.".to_owned(),
            );
        }

        Ok(Self {
            kind,
            target_id,
            reason,
            runtime,
            model,
        })
    }

    /// `ExecutionTargetRequest::local($reason)`: local execution, with
    /// `Local execution is the default.` when no reason is given.
    pub fn local(reason: Option<&str>) -> Self {
        Self {
            kind: ExecutionTargetKind::Local,
            target_id: None,
            reason: Some(
                reason
                    .unwrap_or("Local execution is the default.")
                    .to_owned(),
            ),
            runtime: None,
            model: None,
        }
    }

    /// `ExecutionTargetRequest::fromArray`: `kind`, then the optional `target_id`, `reason`,
    /// `runtime` and `model`.
    ///
    /// # Errors
    ///
    /// The field errors of `JsonDocument`,
    /// `CONTRACT_FIELD_INVALID: execution_target.kind must be local or orb.`, then those of
    /// [`ExecutionTargetRequest::new`].
    pub fn from_value(data: &Value) -> Result<Self, String> {
        let kind = ExecutionTargetKind::from_value(&string(data, "kind")?).ok_or_else(|| {
            "CONTRACT_FIELD_INVALID: execution_target.kind must be local or orb.".to_owned()
        })?;
        let target_id = optional_string(data, "target_id")?;
        let reason = optional_string(data, "reason")?;
        let runtime = optional_string(data, "runtime")?;
        let model = optional_string(data, "model")?;

        Self::new(kind, target_id, reason, runtime, model)
    }

    /// `ExecutionTargetRequest::toArray`: `runtime` and `model` only when they are set.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("kind".to_owned(), Value::from(self.kind.as_str()));
        map.insert("target_id".to_owned(), Value::from(self.target_id.clone()));
        map.insert("reason".to_owned(), Value::from(self.reason.clone()));
        if let Some(runtime) = &self.runtime {
            map.insert("runtime".to_owned(), Value::from(runtime.as_str()));
        }
        if let Some(model) = &self.model {
            map.insert("model".to_owned(), Value::from(model.as_str()));
        }

        Value::Object(map)
    }
}
