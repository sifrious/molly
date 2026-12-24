//! The nine workflows Molly ships, embedded in the binary from `crates/molly-run/workflows/`.
//!
//! Each one is an ordinary workflow file: copy it, change it, and load the copy with
//! [`super::load_flow`]. The mandatory policy applies to these exactly as to any other file.

use super::FlowError;
use super::loader::{Flow, load_flow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PredefinedWorkflow {
    BugRepair,
    Feature,
    Refactor,
    TestGeneration,
    ArchitectureReview,
    SecurityReview,
    Documentation,
    IndependentVerification,
    Research,
}

const ALL: [PredefinedWorkflow; 9] = [
    PredefinedWorkflow::BugRepair,
    PredefinedWorkflow::Feature,
    PredefinedWorkflow::Refactor,
    PredefinedWorkflow::TestGeneration,
    PredefinedWorkflow::ArchitectureReview,
    PredefinedWorkflow::SecurityReview,
    PredefinedWorkflow::Documentation,
    PredefinedWorkflow::IndependentVerification,
    PredefinedWorkflow::Research,
];

impl PredefinedWorkflow {
    /// Every predefined workflow, in the order above.
    #[must_use]
    pub const fn all() -> &'static [PredefinedWorkflow] {
        &ALL
    }

    /// The workflow's `name`, which is also its file name without `.yaml`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            PredefinedWorkflow::BugRepair => "bug-repair",
            PredefinedWorkflow::Feature => "feature",
            PredefinedWorkflow::Refactor => "refactor",
            PredefinedWorkflow::TestGeneration => "test-generation",
            PredefinedWorkflow::ArchitectureReview => "architecture-review",
            PredefinedWorkflow::SecurityReview => "security-review",
            PredefinedWorkflow::Documentation => "documentation",
            PredefinedWorkflow::IndependentVerification => "independent-verification",
            PredefinedWorkflow::Research => "research",
        }
    }

    /// The embedded YAML bytes.
    #[must_use]
    pub const fn yaml(self) -> &'static [u8] {
        match self {
            PredefinedWorkflow::BugRepair => include_bytes!("../../workflows/bug-repair.yaml"),
            PredefinedWorkflow::Feature => include_bytes!("../../workflows/feature.yaml"),
            PredefinedWorkflow::Refactor => include_bytes!("../../workflows/refactor.yaml"),
            PredefinedWorkflow::TestGeneration => {
                include_bytes!("../../workflows/test-generation.yaml")
            }
            PredefinedWorkflow::ArchitectureReview => {
                include_bytes!("../../workflows/architecture-review.yaml")
            }
            PredefinedWorkflow::SecurityReview => {
                include_bytes!("../../workflows/security-review.yaml")
            }
            PredefinedWorkflow::Documentation => {
                include_bytes!("../../workflows/documentation.yaml")
            }
            PredefinedWorkflow::IndependentVerification => {
                include_bytes!("../../workflows/independent-verification.yaml")
            }
            PredefinedWorkflow::Research => include_bytes!("../../workflows/research.yaml"),
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        ALL.into_iter()
            .find(|workflow| workflow.name() == name.trim())
    }

    /// Parse and check the embedded workflow.
    ///
    /// # Errors
    ///
    /// The errors of [`load_flow`]. A shipped workflow that fails here is a bug.
    pub fn load(self) -> Result<Flow, FlowError> {
        load_flow(self.yaml())
    }
}

/// Load a predefined workflow by name.
///
/// # Errors
///
/// [`FlowError::NotFound`] for an unknown name, and the errors of [`load_flow`].
pub fn load_predefined(name: &str) -> Result<Flow, FlowError> {
    let workflow = PredefinedWorkflow::from_name(name).ok_or_else(|| {
        let names: Vec<&str> = ALL.iter().map(|workflow| workflow.name()).collect();
        FlowError::NotFound(format!(
            "no predefined workflow is named {name:?}. Predefined workflows: {}",
            names.join(", ")
        ))
    })?;
    workflow.load()
}
