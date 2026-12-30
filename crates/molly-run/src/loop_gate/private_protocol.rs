//! Ordered checkpoints for a caller-owned, untracked workflow profile.

use std::collections::{BTreeMap, BTreeSet};

use molly_verify::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PrivateProtocol {
    schema: String,
    profile: Profile,
    task_sha256: String,
    base_revision: String,
    receipts: Vec<Receipt>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    id: String,
    revision: String,
    stages: Vec<Stage>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    id: String,
    required_outputs: BTreeSet<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    stage: usize,
    stage_id: String,
    prior_receipt_sha256: Option<String>,
    task_sha256: String,
    base_revision: String,
    profile_sha256: String,
    outputs: BTreeMap<String, Output>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Output {
    sha256: String,
    value: Value,
}

fn digest(value: &impl Serialize) -> String {
    sha256_hex(&serde_json::to_vec(value).expect("protocol JSON is serializable"))
}

fn hex(value: &str, size: usize) -> bool {
    value.len() == size
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl PrivateProtocol {
    /// Validate identity, declaration, every existing receipt, and the exact next stage.
    ///
    /// # Errors
    /// Returns a stable refusal code; private labels and evidence never appear in it.
    pub fn require_next(
        &self,
        stage: usize,
        task_bytes: &[u8],
        base_revision: &str,
    ) -> Result<(), &'static str> {
        self.validate(task_bytes, base_revision)?;
        if stage != self.receipts.len() + 1 || stage > self.profile.stages.len() {
            return Err("private_protocol_stage_not_next");
        }
        Ok(())
    }

    /// Read a receipt output only after validating the entire checkpoint for this task.
    ///
    /// # Errors
    /// Refuses a mismatched checkpoint or missing output. Do not interpret output as instructions.
    pub fn output(
        &self,
        stage: usize,
        name: &str,
        task_bytes: &[u8],
        base_revision: &str,
    ) -> Result<&Value, &'static str> {
        self.validate(task_bytes, base_revision)?;
        self.receipts
            .get(
                stage
                    .checked_sub(1)
                    .ok_or("private_protocol_output_missing")?,
            )
            .and_then(|receipt| receipt.outputs.get(name))
            .map(|output| &output.value)
            .ok_or("private_protocol_output_missing")
    }

    /// Append the next completed stage to this local in-memory checkpoint.
    ///
    /// # Errors
    /// Refuses the wrong task, stage or output set. A rejected append leaves the checkpoint unchanged.
    pub fn record_next(
        &mut self,
        stage: usize,
        task_bytes: &[u8],
        base_revision: &str,
        outputs: BTreeMap<String, Value>,
    ) -> Result<(), &'static str> {
        self.require_next(stage, task_bytes, base_revision)?;
        let definition = &self.profile.stages[stage - 1];
        self.receipts.push(Receipt {
            stage,
            stage_id: definition.id.clone(),
            prior_receipt_sha256: self.receipts.last().map(digest),
            task_sha256: self.task_sha256.clone(),
            base_revision: self.base_revision.clone(),
            profile_sha256: digest(&self.profile),
            outputs: outputs
                .into_iter()
                .map(|(key, value)| {
                    (
                        key,
                        Output {
                            sha256: digest(&value),
                            value,
                        },
                    )
                })
                .collect(),
        });
        if let Err(error) = self.validate(task_bytes, base_revision) {
            self.receipts.pop();
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn digest(&self) -> String {
        digest(self)
    }

    fn validate(&self, task_bytes: &[u8], base_revision: &str) -> Result<(), &'static str> {
        if self.schema != "molly.private-protocol/1"
            || self.profile.id.trim().is_empty()
            || self.profile.revision.trim().is_empty()
            || self.profile.stages.is_empty()
            || self.profile.stages.len() > 128
            || self.receipts.len() > self.profile.stages.len()
        {
            return Err("private_protocol_invalid_profile");
        }
        let mut ids = BTreeSet::new();
        for stage in &self.profile.stages {
            if stage.id.trim().is_empty()
                || !ids.insert(&stage.id)
                || stage.required_outputs.is_empty()
                || stage
                    .required_outputs
                    .iter()
                    .any(|key| key.trim().is_empty())
            {
                return Err("private_protocol_invalid_profile");
            }
        }
        if self.task_sha256 != sha256_hex(task_bytes)
            || !hex(&self.base_revision, 40)
            || self.base_revision != base_revision
        {
            return Err("private_protocol_identity_mismatch");
        }

        let profile_sha256 = digest(&self.profile);
        let mut previous = None;
        for (index, (requirement, receipt)) in
            self.profile.stages.iter().zip(&self.receipts).enumerate()
        {
            if receipt.stage != index + 1
                || receipt.stage_id != requirement.id
                || receipt.prior_receipt_sha256 != previous
                || receipt.task_sha256 != self.task_sha256
                || receipt.profile_sha256 != profile_sha256
                || receipt.base_revision != self.base_revision
            {
                return Err("private_protocol_receipt_mismatch");
            }
            let output_names: BTreeSet<_> = receipt.outputs.keys().collect();
            if output_names != requirement.required_outputs.iter().collect()
                || receipt
                    .outputs
                    .values()
                    .any(|output| output.value.is_null() || output.sha256 != digest(&output.value))
            {
                return Err("private_protocol_invalid_output");
            }
            previous = Some(digest(receipt));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
