//! The typed commands of a run, and what identifies one.
//!
//! A command's key, the digest of its inputs and its receipt name are functions of the
//! run id, the command and its inputs. A journal entry stores the command and its inputs.

use molly_verify::sha256_hex;
use serde_json::{Value, json};

/// One typed, idempotent step of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ask the local model for a patch. `prompt_sha256` pins exactly what is asked.
    ModelRequest {
        attempt: usize,
        stage: String,
        prompt_sha256: String,
    },
    /// Run the independent verifier over one exact diff.
    Verify { attempt: usize, diff_sha256: String },
    /// Conclude the run and write its final receipt.
    Conclude,
}

impl Command {
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Command::ModelRequest { .. } => "model_request",
            Command::Verify { .. } => "verify",
            Command::Conclude => "conclude",
        }
    }

    /// The typed inputs; they are what the idempotency key is made from.
    #[must_use]
    pub fn inputs(&self) -> Value {
        match self {
            Command::ModelRequest {
                attempt,
                stage,
                prompt_sha256,
            } => json!({"attempt": attempt, "stage": stage, "prompt_sha256": prompt_sha256}),
            Command::Verify {
                attempt,
                diff_sha256,
            } => json!({"attempt": attempt, "diff_sha256": diff_sha256}),
            Command::Conclude => json!({}),
        }
    }

    #[must_use]
    pub fn inputs_sha256(&self) -> String {
        sha256_hex(self.inputs().to_string().as_bytes())
    }

    /// The same command in the same run always has the same key.
    #[must_use]
    pub fn key(&self, run_id: &str) -> String {
        sha256_hex(format!("{run_id}|{}|{}", self.kind(), self.inputs_sha256()).as_bytes())
    }

    /// The receipt file this command's result is projected to.
    #[must_use]
    pub fn receipt_name(&self) -> String {
        match self {
            Command::ModelRequest { attempt, .. } => format!("model-{attempt:03}"),
            Command::Verify { attempt, .. } => format!("verify-{attempt:03}"),
            Command::Conclude => "finalize".to_owned(),
        }
    }

    pub(crate) fn attempt(&self) -> Option<usize> {
        match self {
            Command::ModelRequest { attempt, .. } | Command::Verify { attempt, .. } => {
                Some(*attempt)
            }
            Command::Conclude => None,
        }
    }
}
