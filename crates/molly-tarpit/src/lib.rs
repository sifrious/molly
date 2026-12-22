//! Tarpit: a model review of the files a change touches, against seven checks.
//!
//! The checks are the ones `src/Agents/TarpitReviewer.php` defines (contracts/wave0 DECISIONS.md
//! ruling 4), at PR #159's head:
//!
//! | Code | Check |
//! | --- | --- |
//! | A | Derivable stored data |
//! | B | Impure decisions |
//! | C | Decisions in transport code |
//! | D | Hidden ordering |
//! | E | Speculative generality |
//! | F | Volume: functions over 40 lines, files over 400, nesting over 3, duplicate blocks over 5 lines |
//! | G | Leaky caches and indexes |
//!
//! Check F is measured in code first, with no model (`molly_complexity::structure`, the port of
//! PR #158). The reviewer reads those measurements as facts.
//!
//! Tarpit runs twice per change:
//!
//! - [`baseline`] (lifecycle stage 8) reviews each target file as it is now, before any code is
//!   written, one request per file, cached by the file's bytes.
//! - [`delta`] (stage 12, critique) reviews the change and compares it with the baseline, so only
//!   accidental complexity the change added is reported as new.
//!
//! **A Tarpit result is a review, never a pass or a verdict.** Nothing here marks work verified,
//! approves a file or records a decision. Verification stays with `molly-verify` and the test
//! suites; decisions stay with a person.
//!
//! The model call goes through the provider trait of `molly-provider` (R1), re-exported here as
//! [`provider`]. `Request.system` reaches the model as the system prompt unchanged, and
//! `Reply.text` is the model's final answer only.

pub mod baseline;
pub mod cache;
pub mod decode;
pub mod delta;
pub mod input;
pub mod observations;
pub mod prompt;
pub use molly_provider as provider;
pub mod receipt;
pub mod review;
pub mod validate;

pub use baseline::{BaselineReceipt, BaselineStatus, baseline};
pub use cache::{CachedReview, DirCache, NoCache, ReviewCache};
pub use delta::{DeltaReceipt, delta};
pub use input::Files;
pub use prompt::{Framing, INSTRUCTIONS};
pub use review::{Review, ReviewError, Reviewer};

/// The seven check codes.
pub const CODES: [&str; 7] = ["A", "B", "C", "D", "E", "F", "G"];

/// One finding, field for field as `TarpitReviewer::schema()` asks for it. `observations` is
/// the list of check F observation ids it relies on (PR #159); `None` when the model left the
/// field out, which PHP accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub code: String,
    pub classification: String,
    pub severity: String,
    pub path: String,
    pub line: i64,
    pub problem: String,
    pub recommendation: String,
    pub observations: Option<Vec<String>>,
}

impl Finding {
    pub fn is_accidental(&self) -> bool {
        self.classification == "accidental"
    }

    /// The finding as the model wrote it, `observations` included when present.
    pub fn to_value(&self) -> serde_json::Value {
        let mut value = self.contract_value();
        if let (Some(ids), serde_json::Value::Object(map)) = (&self.observations, &mut value) {
            map.insert("observations".into(), serde_json::json!(ids));
        }
        value
    }

    /// The finding in `common.schema.json#/$defs/tarpit_finding`, which has no `observations`
    /// field (docs/rust/wave1/contract-issues/r4.md).
    pub fn contract_value(&self) -> serde_json::Value {
        serde_json::json!({
            "code": self.code,
            "classification": self.classification,
            "severity": self.severity,
            "path": self.path,
            "line": self.line,
            "problem": self.problem,
            "recommendation": self.recommendation,
        })
    }

    pub fn from_value(value: &serde_json::Value) -> Option<Finding> {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Some(Finding {
            code: text("code")?,
            classification: text("classification")?,
            severity: text("severity")?,
            path: text("path")?,
            line: value["line"].as_i64()?,
            problem: text("problem")?,
            recommendation: text("recommendation")?,
            observations: value["observations"].as_array().map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str().map(str::to_owned))
                    .collect()
            }),
        })
    }
}
