//! A single dispatch of Burdgen's `molly.atomic-workflow.v1` (MME-9861): the `workflow` section of
//! `task.json`, and the consent that approves its frozen contract at a human boundary.
//!
//! Burdgen writes the section with `MollyWorkflowContract::taskSection()`:
//!
//! ```json
//! {"id": "wf-…", "mode": "red-to-green", "contract_sha256": "…", "source_revision": "<base>",
//!  "stages": ["red", "freeze", "approve", "implement", "green", "receipt"],
//!  "approval_boundary": "human", "protected_tests": [{"path": "tests/…", "sha256": "…"}],
//!  "red": {"expect": "fail", "required_tests": ["tests/…"]}}
//! ```
//!
//! `revision` in the task is the verification revision: the original source with the protected
//! tests. `source_revision` is the original source. Consent is never part of the task, so granting
//! it does not change the task: it arrives as `--consent <file>`, as
//! `MollyWorkflowContract::consentDocument()` writes it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use molly_verify::{has_to_run, matches_entry, sha256_hex};
use serde::Deserialize;

use crate::{RunError, Task, wrong_path};

/// The stages of one dispatch, in order.
pub const STAGES: [&str; 6] = ["red", "freeze", "approve", "implement", "green", "receipt"];

/// The only mode of a dispatch: RED on the original source, then GREEN on the candidate.
pub const MODE: &str = "red-to-green";

/// The `workflow` section of a task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dispatch {
    /// The canonical workflow id: 8 to 128 of `a-z`, `0-9`, `.`, `:`, `_` and `-`.
    pub id: String,
    pub mode: String,
    /// The digest of the contract that Burdgen dispatched. Molly binds it and never computes it.
    pub contract_sha256: String,
    /// The original source revision. RED runs the protected tests against its source.
    pub source_revision: String,
    pub stages: Vec<String>,
    pub approval_boundary: Boundary,
    /// Every protected test with the SHA-256 of the bytes that the contract pins.
    pub protected_tests: Vec<PinnedTest>,
    pub red: RedExpectation,
}

/// Who approves the frozen contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Boundary {
    /// Only explicit consent for exactly this contract digest approves it.
    Human,
    /// Molly records its own approval. For test fixtures.
    Fixture,
}

impl Boundary {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Boundary::Human => "human",
            Boundary::Fixture => "fixture",
        }
    }
}

/// One protected test and the digest of its pinned bytes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedTest {
    pub path: String,
    pub sha256: String,
}

/// What RED has to show.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RedExpectation {
    pub expect: String,
    pub required_tests: Vec<String>,
}

impl Dispatch {
    /// The pinned digest of each protected test, by its path.
    #[must_use]
    pub fn pinned(&self) -> BTreeMap<String, String> {
        self.protected_tests
            .iter()
            .map(|test| (test.path.clone(), test.sha256.clone()))
            .collect()
    }
}

/// Why a run cannot work with the `workflow` section of this task, if it cannot.
pub(crate) fn problem(task: &Task) -> Option<String> {
    let dispatch = task.workflow.as_ref()?;
    if !is_workflow_id(&dispatch.id) {
        return Some(format!(
            "workflow.id is {:?}. A workflow id is 8 to 128 lowercase letters, digits, dots, colons, dashes or underscores, and starts with a letter or a digit.",
            dispatch.id
        ));
    }
    if dispatch.mode != MODE {
        return Some(format!(
            "workflow.mode is {:?}. The only mode is {MODE}.",
            dispatch.mode
        ));
    }
    if dispatch.stages != STAGES {
        return Some(format!(
            "workflow.stages is {:?}. A dispatch runs exactly these stages in this order: {}.",
            dispatch.stages,
            STAGES.join(", ")
        ));
    }
    if !is_sha256(&dispatch.contract_sha256) {
        return Some(
            "workflow.contract_sha256 is not a SHA-256. A digest is 64 lowercase hex characters."
                .to_owned(),
        );
    }
    if !crate::revision::is_full_id(&dispatch.source_revision) {
        return Some(format!(
            "workflow.source_revision is {:?}. Give the full id of the commit with the original source.",
            dispatch.source_revision
        ));
    }
    if task.revision.is_none() {
        return Some(
            "A task with a workflow names its verification revision in revision: the original source with the protected tests."
                .to_owned(),
        );
    }
    if task.test_contract.is_some() {
        return Some(
            "A task with a workflow approves its protected tests at the approve stage. Leave out test_contract."
                .to_owned(),
        );
    }
    if dispatch.red.expect != "fail" {
        return Some(format!(
            "workflow.red.expect is {:?}. RED expects the protected tests to fail.",
            dispatch.red.expect
        ));
    }
    if task.required_tests.as_ref() != Some(&dispatch.red.required_tests) {
        return Some(
            "workflow.red.required_tests is not the task's required_tests. RED runs the tests that the task runs."
                .to_owned(),
        );
    }
    pinned_problem(task, dispatch)
}

/// Why the protected tests of a dispatch cannot be pinned, if they cannot.
fn pinned_problem(task: &Task, dispatch: &Dispatch) -> Option<String> {
    if dispatch.protected_tests.is_empty() {
        return Some(
            "workflow.protected_tests is empty. Pin every protected test that RED has to fail."
                .to_owned(),
        );
    }
    let mut seen = BTreeSet::new();
    for test in &dispatch.protected_tests {
        if let Some(message) = wrong_path(&test.path) {
            return Some(message);
        }
        if !seen.insert(test.path.as_str()) {
            return Some(format!(
                "workflow.protected_tests names {} twice.",
                test.path
            ));
        }
        if !task
            .protected
            .iter()
            .any(|entry| matches_entry(entry, &test.path))
        {
            return Some(format!(
                "workflow.protected_tests names {}, and no entry of protected covers it. A pinned test must be protected, so that no patch can change it.",
                test.path
            ));
        }
        if !has_to_run(&task.protected, task.required_tests.as_deref(), &test.path) {
            return Some(format!(
                "workflow.protected_tests names {}, and required_tests does not run it. RED has to run every pinned test.",
                test.path
            ));
        }
        if !is_sha256(&test.sha256) {
            return Some(format!(
                "workflow.protected_tests gives {} the digest {:?}. A digest is 64 lowercase hex characters.",
                test.path, test.sha256
            ));
        }
    }
    None
}

/// Whether `text` is a canonical workflow id, as `MollyWorkflowContract::fromRun` accepts it.
fn is_workflow_id(text: &str) -> bool {
    let bytes = text.as_bytes();
    (8..=128).contains(&bytes.len())
        && bytes
            .first()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._:-".contains(byte)
        })
}

/// Whether `text` is 64 lowercase hex characters.
pub(crate) fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Explicit consent for one frozen contract, as `MollyWorkflowContract::consentDocument()`
/// writes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    pub workflow_id: String,
    pub boundary: String,
    pub approval_ref: String,
    pub contract_sha256: String,
    pub granted_by: String,
    pub granted_at: String,
    /// Burdgen leaves it out. When it is there, it says `granted`.
    #[serde(default)]
    pub state: Option<String>,
    /// The SHA-256 of the consent file, as it was read.
    #[serde(skip)]
    pub file_sha256: String,
}

/// The longest approval reference, grantor or time that a consent may name, as in Burdgen.
const MAX_CONSENT_FIELD: usize = 200;

/// Read the consent file and check that it approves exactly the contract of this task. Nothing
/// else is read or written first, so a refused consent leaves the run as it was.
///
/// # Errors
///
/// [`RunError::Consent`] with `consent_invalid` for a file that is not a granted consent with
/// every field, and with `consent_mismatch` for a consent about another workflow or contract.
pub fn read_consent(path: &Path, task: &Task) -> Result<Consent, RunError> {
    let invalid = |message: String| RunError::Consent {
        code: "consent_invalid",
        message,
    };
    let Some(dispatch) = task.workflow.as_ref() else {
        return Err(invalid(
            "--consent approves the frozen contract of a workflow, and this task has no workflow section."
                .to_owned(),
        ));
    };
    if dispatch.approval_boundary == Boundary::Fixture {
        return Err(invalid(
            "The workflow approves at a fixture boundary, which carries no human consent. Leave out --consent."
                .to_owned(),
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|error| invalid(format!("--consent {}: {error}", path.display())))?;
    let mut consent: Consent = serde_json::from_slice(&bytes).map_err(|error| {
        invalid(format!(
            "--consent {} is not a consent document: {error}",
            path.display()
        ))
    })?;
    consent.file_sha256 = sha256_hex(&bytes);
    if consent
        .state
        .as_deref()
        .is_some_and(|state| state != "granted")
    {
        return Err(invalid(
            "The consent was not granted: its state is not granted.".to_owned(),
        ));
    }
    for (field, value) in [
        ("approval_ref", &consent.approval_ref),
        ("granted_by", &consent.granted_by),
        ("granted_at", &consent.granted_at),
    ] {
        if value.trim().is_empty() || value.len() > MAX_CONSENT_FIELD {
            return Err(invalid(format!(
                "The consent names no {field}. It names its {field} in 1 to {MAX_CONSENT_FIELD} bytes."
            )));
        }
    }
    if consent.boundary != Boundary::Human.as_str() {
        return Err(invalid(format!(
            "The consent is for the {:?} boundary, and only a human boundary takes consent.",
            consent.boundary
        )));
    }
    let mismatch = |message: String| RunError::Consent {
        code: "consent_mismatch",
        message,
    };
    if consent.workflow_id != dispatch.id {
        return Err(mismatch(format!(
            "The consent was given for workflow {}, and this task dispatches workflow {}.",
            consent.workflow_id, dispatch.id
        )));
    }
    if consent.contract_sha256 != dispatch.contract_sha256 {
        return Err(mismatch(format!(
            "The consent was given for contract {}, and it does not approve contract {}.",
            consent.contract_sha256, dispatch.contract_sha256
        )));
    }
    Ok(consent)
}
