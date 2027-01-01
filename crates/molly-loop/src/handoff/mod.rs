//! Versioned documents for what each step receives and hands over, and the check at the step
//! boundary.
//!
//! Every step has an input and an output document, both with `schema_version`. The output
//! wraps the step's record from [`crate::steps`], so the records stay the one definition of
//! each field. [`read`] checks a document against the JSON Schema that `schemars` derives from
//! its type before serde builds it. A refusal names every wrong field at once, with a
//! suggestion for a misspelled field and the accepted values of an enum, and
//! [`format_repair_prompt`] turns it into a prompt for the model that wrote the document.
//!
//! The Tarpit check and the verifier are not steps of the loop. What they hand over has the same
//! envelope, in [`TarpitOutput`] and [`VerificationOutput`].
//!
//! The schemas are checked in under `resources/contracts/molly-loop/steps/`, where
//! `tests/dto_schema_drift.rs` compares them with [`schema_files`] and the PHP mirror in
//! `src/Loop/Handoff/` reads them. The two results are beside them in `results/`.

mod check;
mod dto;
mod entering;
mod group_context;
mod repair;
mod results;
mod upgrade;

pub use check::{ErrorKind, FieldError, check_against, schema_for, validate};
pub use dto::{
    CompareInput, CompareOutput, DraftsInput, DraftsOutput, EvidenceInput, EvidenceOutput,
    FixInput, FixOutput, FollowUpInput, FollowUpOutput, HypothesisInput, HypothesisOutput,
    InventoryInput, InventoryOutput, MonitorInput, MonitorOutput, PlanComparisonInput,
    PlanComparisonOutput, PublishInput, PublishOutput, StatementInput, StatementOutput, StepInput,
    StepOutput, SystemCheckInput, SystemCheckOutput,
};
pub(crate) use entering::read_record;
pub use entering::{Refusal, read_document};
pub use group_context::{CopiedField, GroupContext};
pub use repair::format_repair_prompt;
pub use results::{
    TarpitCheck, TarpitClassification, TarpitFinding, TarpitFindingSeverity, TarpitMeasured,
    TarpitOutput, TarpitReview, TarpitSeverity, TarpitStatus, TarpitStructure, Verification,
    VerificationCase, VerificationCaseStatus, VerificationCheck, VerificationCommand,
    VerificationExceeded, VerificationIsolation, VerificationLimits, VerificationOutcome,
    VerificationOutput, VerificationResult, VerificationSweep,
};
pub use upgrade::{read_step_record, upgrade_step_record};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::borrow::Cow;

/// The version of the step documents that this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;

/// The `schema_version` of a step document. It is always [`SCHEMA_VERSION`], and reading any
/// other number fails.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct SchemaVersion;

impl TryFrom<u32> for SchemaVersion {
    type Error = String;

    fn try_from(version: u32) -> Result<Self, String> {
        if version == SCHEMA_VERSION {
            Ok(Self)
        } else {
            Err(format!("schema_version {version} is not supported"))
        }
    }
}

impl From<SchemaVersion> for u32 {
    fn from(_: SchemaVersion) -> Self {
        SCHEMA_VERSION
    }
}

impl JsonSchema for SchemaVersion {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "SchemaVersion".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "integer", "const": SCHEMA_VERSION})
    }
}

/// Reads a step document: checks it against the schema of `T`, then lets serde build it.
///
/// # Errors
/// Every field that the schema refuses. When the schema takes the document, the one value
/// that the Rust type still refuses, such as a change record whose id does not match.
pub fn read<T: DeserializeOwned + JsonSchema>(document: &Value) -> Result<T, Vec<FieldError>> {
    let errors = validate::<T>(document);
    if !errors.is_empty() {
        return Err(errors);
    }
    serde_path_to_error::deserialize(document).map_err(|error| {
        let path = error.path().to_string();
        let path = if path == "." { String::new() } else { path };
        vec![FieldError {
            path,
            kind: ErrorKind::InvalidValue,
            message: error.into_inner().to_string(),
            suggestion: None,
            allowed_values: Vec::new(),
        }]
    })
}

/// Where the schemas are published.
const BASE: &str = "https://github.com/sifrious/molly/resources/contracts/molly-loop/";

/// The schemas in `resources/contracts/molly-loop/steps/`, by file name: the input and the
/// output of each step, and the two envelopes that take any step.
#[must_use]
pub fn schema_files() -> Vec<(String, Value)> {
    let files = [
        ("input.schema.json", schema_for::<StepInput>()),
        ("output.schema.json", schema_for::<StepOutput>()),
        (
            "hypothesis.input.schema.json",
            schema_for::<HypothesisInput>(),
        ),
        (
            "hypothesis.output.schema.json",
            schema_for::<HypothesisOutput>(),
        ),
        ("evidence.input.schema.json", schema_for::<EvidenceInput>()),
        (
            "evidence.output.schema.json",
            schema_for::<EvidenceOutput>(),
        ),
        (
            "statement.input.schema.json",
            schema_for::<StatementInput>(),
        ),
        (
            "statement.output.schema.json",
            schema_for::<StatementOutput>(),
        ),
        (
            "inventory.input.schema.json",
            schema_for::<InventoryInput>(),
        ),
        (
            "inventory.output.schema.json",
            schema_for::<InventoryOutput>(),
        ),
        ("fix.input.schema.json", schema_for::<FixInput>()),
        ("fix.output.schema.json", schema_for::<FixOutput>()),
        (
            "system_check.input.schema.json",
            schema_for::<SystemCheckInput>(),
        ),
        (
            "system_check.output.schema.json",
            schema_for::<SystemCheckOutput>(),
        ),
        (
            "plan_comparison.input.schema.json",
            schema_for::<PlanComparisonInput>(),
        ),
        (
            "plan_comparison.output.schema.json",
            schema_for::<PlanComparisonOutput>(),
        ),
        ("drafts.input.schema.json", schema_for::<DraftsInput>()),
        ("drafts.output.schema.json", schema_for::<DraftsOutput>()),
        ("publish.input.schema.json", schema_for::<PublishInput>()),
        ("publish.output.schema.json", schema_for::<PublishOutput>()),
        ("monitor.input.schema.json", schema_for::<MonitorInput>()),
        ("monitor.output.schema.json", schema_for::<MonitorOutput>()),
        ("compare.input.schema.json", schema_for::<CompareInput>()),
        ("compare.output.schema.json", schema_for::<CompareOutput>()),
        ("follow_up.input.schema.json", schema_for::<FollowUpInput>()),
        (
            "follow_up.output.schema.json",
            schema_for::<FollowUpOutput>(),
        ),
    ];
    let with_id = |(name, schema): (&str, Value)| {
        (
            name.to_owned(),
            identified(&format!("steps/{name}"), schema),
        )
    };
    files.into_iter().map(with_id).collect()
}

/// The schemas in `resources/contracts/molly-loop/results/`, by file name: what the Tarpit check
/// and the verifier hand over.
#[must_use]
pub fn result_schema_files() -> Vec<(String, Value)> {
    let files = [
        ("tarpit.schema.json", schema_for::<TarpitOutput>()),
        (
            "verification.schema.json",
            schema_for::<VerificationOutput>(),
        ),
    ];
    let with_id = |(name, schema): (&str, Value)| {
        let schema = identified(&format!("results/{name}"), schema);
        (name.to_owned(), schema)
    };
    files.into_iter().map(with_id).collect()
}

/// Adds `$id`, and orders the top as the other contract files have it: `$schema`, `$id`,
/// `title` and `description` first, `$defs` last.
fn identified(name: &str, schema: Value) -> Value {
    let Value::Object(mut fields) = schema else {
        return schema;
    };
    let mut ordered = Map::new();
    fields.insert("$id".to_owned(), format!("{BASE}{name}").into());
    for key in ["$schema", "$id", "title", "description"] {
        if let Some(value) = fields.remove(key) {
            ordered.insert(key.to_owned(), value);
        }
    }
    let defs = fields.remove("$defs");
    ordered.extend(fields);
    if let Some(defs) = defs {
        ordered.insert("$defs".to_owned(), defs);
    }
    Value::Object(ordered)
}
