//! The typed commands of a run, and what identifies one.
//!
//! A command's key, the digest of its inputs and its receipt name are functions of the
//! run id, the command and its inputs. A journal entry stores the command and its inputs.

use molly_verify::sha256_hex;
use serde_json::{Value, json};

/// One typed, idempotent step of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ask the model for a patch. `prompt_sha256` pins exactly what is asked. `tier` is the
    /// tier `route.json` chose for a routed attempt; `None` for the stage model of a workflow
    /// without a route, whose journal keeps the shape it always had.
    ModelRequest {
        attempt: usize,
        stage: String,
        prompt_sha256: String,
        tier: Option<String>,
    },
    /// Run the independent verifier over one exact diff.
    Verify { attempt: usize, diff_sha256: String },
    /// Review every authorized file at the base before the first attempt (Tarpit baseline,
    /// lifecycle stage 8).
    TarpitBaseline,
    /// Route one attempt (lifecycle stage 9): write `route-<attempt>.json`.
    Route { attempt: usize },
    /// Review the change of a verified candidate against the baseline (Tarpit delta, stage 12).
    TarpitDelta { attempt: usize, diff_sha256: String },
    /// Conclude the run and write its final receipt.
    Conclude,
}

impl Command {
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Command::ModelRequest { .. } => "model_request",
            Command::Verify { .. } => "verify",
            Command::TarpitBaseline => "tarpit_baseline",
            Command::Route { .. } => "route",
            Command::TarpitDelta { .. } => "tarpit_delta",
            Command::Conclude => "conclude",
        }
    }

    /// The workflow stage type a loop command carries out: `tarpit.baseline` (lifecycle stage
    /// 8), `route.select` (9) or `tarpit.delta` (12). `None` for the others.
    #[must_use]
    pub fn uses(&self) -> Option<&'static str> {
        match self {
            Command::TarpitBaseline => Some("tarpit.baseline"),
            Command::Route { .. } => Some("route.select"),
            Command::TarpitDelta { .. } => Some("tarpit.delta"),
            Command::ModelRequest { .. } | Command::Verify { .. } | Command::Conclude => None,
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
                tier,
            } => {
                let mut inputs =
                    json!({"attempt": attempt, "stage": stage, "prompt_sha256": prompt_sha256});
                if let Some(tier) = tier {
                    inputs["tier"] = json!(tier);
                }
                inputs
            }
            Command::Verify {
                attempt,
                diff_sha256,
            }
            | Command::TarpitDelta {
                attempt,
                diff_sha256,
            } => json!({"attempt": attempt, "diff_sha256": diff_sha256}),
            Command::TarpitBaseline => json!({}),
            Command::Route { attempt } => json!({"attempt": attempt}),
            Command::Conclude => json!({}),
        }
    }

    /// Read the command back from a journal entry. `None` when the entry names no
    /// command or its inputs are not complete.
    #[must_use]
    pub fn parse(entry: &Value) -> Option<Self> {
        let attempt = || {
            entry["inputs"]["attempt"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
        };
        let text = |name: &str| entry["inputs"][name].as_str().map(str::to_owned);
        match entry["command"].as_str()? {
            "model_request" => Some(Command::ModelRequest {
                attempt: attempt()?,
                stage: text("stage")?,
                prompt_sha256: text("prompt_sha256")?,
                tier: text("tier"),
            }),
            "verify" => Some(Command::Verify {
                attempt: attempt()?,
                diff_sha256: text("diff_sha256")?,
            }),
            "tarpit_baseline" => Some(Command::TarpitBaseline),
            "route" => Some(Command::Route {
                attempt: attempt()?,
            }),
            "tarpit_delta" => Some(Command::TarpitDelta {
                attempt: attempt()?,
                diff_sha256: text("diff_sha256")?,
            }),
            "conclude" => Some(Command::Conclude),
            _ => None,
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

    /// The name of the receipt that holds this command's result.
    #[must_use]
    pub fn receipt_name(&self) -> String {
        match self {
            Command::ModelRequest { attempt, .. } => format!("model-{attempt:03}"),
            Command::Verify { attempt, .. } => format!("verify-{attempt:03}"),
            Command::TarpitBaseline => "tarpit-baseline".to_owned(),
            Command::Route { attempt } => format!("route-{attempt:03}"),
            Command::TarpitDelta { attempt, .. } => format!("tarpit-delta-{attempt:03}"),
            Command::Conclude => "finalize".to_owned(),
        }
    }

    /// The name of the receipt for a request that was lost with the process of
    /// `lost_epoch`.
    #[must_use]
    pub fn interrupted_receipt_name(&self, lost_epoch: u64) -> String {
        format!(
            "interrupted-{:03}-e{}",
            self.attempt().unwrap_or(0),
            lost_epoch
        )
    }

    pub(crate) fn attempt(&self) -> Option<usize> {
        match self {
            Command::ModelRequest { attempt, .. } | Command::Verify { attempt, .. } => {
                Some(*attempt)
            }
            Command::TarpitBaseline
            | Command::Route { .. }
            | Command::TarpitDelta { .. }
            | Command::Conclude => None,
        }
    }
}
