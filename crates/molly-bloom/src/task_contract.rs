//! The versioned task contract Bloom reads, ported from `src/Contracts/TaskContract.php`.

use serde_json::{Value, json};

use crate::acceptance_test::AcceptanceTest;
use crate::approval_requirements::ApprovalRequirements;
use crate::execution_target::ExecutionTargetRequest;
use crate::json_codec::{decode, encode, require_schema};
use crate::json_ids::{assert_uuid, is_hex_groups, php_trim, relative_path, uuid};
use crate::json_lists::{object, object_list, string_list};
use crate::json_scalars::{integer, string};
use crate::repository_identity::RepositoryIdentity;
use crate::verifier_policy_map::VerifierPolicyMap;

/// One task for one existing Bloom workspace. Build it with a struct literal and
/// [`TaskContract::validated`], which runs the checks of the PHP constructor, or read it with
/// [`TaskContract::from_json`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskContract {
    pub task_id: String,
    pub request: String,
    pub repository: RepositoryIdentity,
    pub bloom_workspace_id: String,
    pub workspace_path: String,
    pub branch: String,
    pub base_sha: String,
    pub allowed_write_paths: Vec<String>,
    pub protected_paths: Vec<String>,
    pub acceptance_tests: Vec<AcceptanceTest>,
    pub attempt_budget: i64,
    pub verifier_policies: VerifierPolicyMap,
    pub execution_target: ExecutionTargetRequest,
    pub approval: ApprovalRequirements,
}

impl TaskContract {
    /// `TaskContract::SCHEMA`.
    pub const SCHEMA: &'static str = "molly.task_contract.v1";

    /// The checks of the PHP constructor, in its order. The IDs are checked but kept as given.
    ///
    /// # Errors
    ///
    /// The first `CONTRACT_FIELD_INVALID` message the PHP constructor would throw.
    pub fn validated(self) -> Result<Self, String> {
        assert_uuid(&self.task_id, "task_id")?;
        assert_uuid(&self.bloom_workspace_id, "bloom_workspace_id")?;
        if php_trim(&self.request).is_empty() || self.request.len() > 8192 {
            return Err("CONTRACT_FIELD_INVALID: request must be 1 to 8192 bytes.".to_owned());
        }
        if self.workspace_path.is_empty() || self.branch.is_empty() {
            return Err(
                "CONTRACT_FIELD_INVALID: workspace_path and branch are required.".to_owned(),
            );
        }
        if !is_hex_groups(&self.base_sha, &[40], true) {
            return Err(
                "CONTRACT_FIELD_INVALID: base_sha must be a 40-character Git SHA.".to_owned(),
            );
        }
        if !(1..=10).contains(&self.attempt_budget) {
            return Err(
                "CONTRACT_FIELD_INVALID: attempt_budget must be between 1 and 10.".to_owned(),
            );
        }
        if self.allowed_write_paths.is_empty() || self.allowed_write_paths.len() > 8 {
            return Err(
                "CONTRACT_FIELD_INVALID: allowed_write_paths must contain 1 to 8 paths.".to_owned(),
            );
        }
        if self.acceptance_tests.is_empty() {
            return Err(
                "CONTRACT_FIELD_INVALID: At least one acceptance test is required.".to_owned(),
            );
        }

        assert_paths(&self.allowed_write_paths, "allowed_write_paths")?;
        assert_paths(&self.protected_paths, "protected_paths")?;
        for test in &self.acceptance_tests {
            if !self.protected_paths.contains(&test.path) {
                return Err(
                    "CONTRACT_FIELD_INVALID: Each acceptance test path must also be protected."
                        .to_owned(),
                );
            }
            if self.allowed_write_paths.contains(&test.path) {
                return Err(
                    "CONTRACT_FIELD_INVALID: An acceptance test cannot also be writable."
                        .to_owned(),
                );
            }
        }
        if self
            .allowed_write_paths
            .iter()
            .any(|path| self.protected_paths.contains(path))
        {
            return Err(
                "CONTRACT_FIELD_INVALID: Allowed write paths and protected paths cannot overlap."
                    .to_owned(),
            );
        }

        Ok(self)
    }

    /// `TaskContract::fromArray`: the schema, then each field in the order PHP reads them, then
    /// the constructor's checks. The IDs are lowercased.
    ///
    /// # Errors
    ///
    /// `CONTRACT_SCHEMA_INVALID`, or the first `CONTRACT_FIELD_INVALID` message PHP would throw.
    pub fn from_value(data: &Value) -> Result<Self, String> {
        require_schema(data, Self::SCHEMA)?;

        let relative_paths = |key: &str| -> Result<Vec<String>, String> {
            string_list(data, key)?
                .iter()
                .map(|path| relative_path(path, key))
                .collect()
        };
        let task_id = uuid(data, "task_id")?;
        let request = string(data, "request")?;
        let repository = RepositoryIdentity::from_value(&object(data, "repository")?)?;
        let bloom_workspace_id = uuid(data, "bloom_workspace_id")?;
        let workspace_path = string(data, "workspace_path")?;
        let branch = string(data, "branch")?;
        let base_sha = string(data, "base_sha")?;
        let allowed_write_paths = relative_paths("allowed_write_paths")?;
        let protected_paths = relative_paths("protected_paths")?;
        let acceptance_tests = object_list(data, "acceptance_tests")?
            .iter()
            .map(AcceptanceTest::from_value)
            .collect::<Result<_, _>>()?;
        let attempt_budget = integer(data, "attempt_budget", 1, 10)?;
        let verifier_policies = VerifierPolicyMap::from_value(&object(data, "verifier_policies")?)?;
        let execution_target =
            ExecutionTargetRequest::from_value(&object(data, "execution_target")?)?;
        let approval = ApprovalRequirements::from_value(&object(data, "approval")?)?;

        Self {
            task_id,
            request,
            repository,
            bloom_workspace_id,
            workspace_path,
            branch,
            base_sha,
            allowed_write_paths,
            protected_paths,
            acceptance_tests,
            attempt_budget,
            verifier_policies,
            execution_target,
            approval,
        }
        .validated()
    }

    /// `TaskContract::fromJson`.
    ///
    /// # Errors
    ///
    /// The errors of [`decode`] and [`TaskContract::from_value`].
    pub fn from_json(json: &str) -> Result<Self, String> {
        Self::from_value(&decode(json)?)
    }

    /// `TaskContract::toArray`, with the `schema` first.
    pub fn to_value(&self) -> Value {
        json!({
            "schema": Self::SCHEMA,
            "task_id": self.task_id,
            "request": self.request,
            "repository": self.repository.to_value(),
            "bloom_workspace_id": self.bloom_workspace_id,
            "workspace_path": self.workspace_path,
            "branch": self.branch,
            "base_sha": self.base_sha,
            "allowed_write_paths": self.allowed_write_paths,
            "protected_paths": self.protected_paths,
            "acceptance_tests": self.acceptance_tests.iter().map(AcceptanceTest::to_value).collect::<Vec<_>>(),
            "attempt_budget": self.attempt_budget,
            "verifier_policies": self.verifier_policies.to_value(),
            "execution_target": self.execution_target.to_value(),
            "approval": self.approval.to_value(),
        })
    }

    /// `TaskContract::toJson`: the bytes `JsonDocument::encode` gives for [`TaskContract::to_value`].
    pub fn to_json(&self) -> String {
        encode(&self.to_value())
    }
}

/// `TaskContract::assertPaths`: no duplicates, then every path relative.
fn assert_paths(paths: &[String], key: &str) -> Result<(), String> {
    let duplicated = paths
        .iter()
        .enumerate()
        .any(|(index, path)| paths[..index].contains(path));
    if duplicated {
        return Err(format!(
            "CONTRACT_FIELD_INVALID: {key} cannot contain duplicates."
        ));
    }
    for path in paths {
        relative_path(path, key)?;
    }

    Ok(())
}
