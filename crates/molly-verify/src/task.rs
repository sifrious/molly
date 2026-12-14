//! The frozen task, as the verifier reads it.

use serde::Deserialize;

/// What a verification command is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Its output has to report every protected test as run and `ok`.
    #[default]
    Test,
    /// It only has to exit 0, and it says nothing about the tests.
    Gate,
}

/// One project-native verification command from the task manifest.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationCommand {
    pub cmd: Vec<String>,
    pub timeout_s: u64,
    #[serde(default)]
    pub kind: Kind,
}

/// The frozen task, as the verifier reads it. Fields the verifier does not use are ignored.
#[derive(Debug, Clone, Deserialize)]
pub struct Task {
    pub id: String,
    pub authorized_files: Vec<String>,
    /// The files that a candidate must not change.
    pub protected: Vec<String>,
    /// The protected files whose tests have to run. `None` stands for all of them.
    #[serde(default)]
    pub required_tests: Option<Vec<String>>,
    pub verification: Vec<VerificationCommand>,
}
