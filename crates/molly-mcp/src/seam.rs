//! `molly_seam` and `molly_seam_read`, ported from `src/Mcp/MollySeam.php`,
//! `src/Mcp/MollySeamRead.php` and `src/Actions/SeamWorkflow.php`.
//!
//! Both tools validate the request the way `SeamWorkflow::handle` does, then run one operation.
//! Operations that start, write or change a run (`plan`, `write`, `advance`, `cancel`,
//! `acknowledge`, `resume`) are not ported and fail closed with `SEAM_OPERATION_UNAVAILABLE`.
//! `molly_seam` keeps PHP's `#[IsDestructive]` flag in its listing; Rust never mutates.

use molly_redaction::Redactor;
use molly_seams::SeamError;
use molly_seams::packs;
use serde_json::{Value, json};

use crate::seam_error::answered;
use crate::server::{MollyConfig, ToolOutcome};
use crate::validator::{Rule, Rules, validate};
use crate::{seam_coverage, seam_graph, seam_preview, seam_runs};

/// `SeamWorkflow::OPERATIONS`.
pub const OPERATIONS: [&str; 15] = [
    "list",
    "inspect",
    "compare",
    "validate",
    "plan",
    "preview",
    "write",
    "advance",
    "status",
    "report",
    "cancel",
    "acknowledge",
    "resume",
    "graph",
    "coverage",
];

/// `MollySeamRead::OPERATIONS`.
pub const READ_OPERATIONS: [&str; 9] = [
    "list", "inspect", "compare", "validate", "preview", "status", "report", "graph", "coverage",
];

const ALLOWED: [&str; 14] = [
    "operation",
    "workspace",
    "seam",
    "family",
    "contract",
    "plan",
    "revision",
    "digest",
    "step",
    "key",
    "actor",
    "candidate_digest",
    "evidence_digest",
    "recipient",
];

const DIGEST: &str = r"^[a-f0-9]{64}\z";

fn workflow_rules() -> Rules {
    vec![
        ("operation", vec![Rule::Required, Rule::In(&OPERATIONS)]),
        (
            "workspace",
            vec![
                Rule::RequiredIf(
                    "operation",
                    &["list", "inspect", "compare", "validate", "plan", "graph"],
                ),
                Rule::String,
            ],
        ),
        (
            "seam",
            vec![
                Rule::RequiredIf("operation", &["inspect", "compare", "validate", "plan"]),
                Rule::String,
                Rule::Max(160),
            ],
        ),
        (
            "family",
            vec![Rule::Sometimes, Rule::String, Rule::Max(100)],
        ),
        (
            "contract",
            vec![
                Rule::RequiredIf("operation", &["validate", "plan"]),
                Rule::Array,
            ],
        ),
        (
            "plan",
            vec![Rule::RequiredIf("operation", &["plan"]), Rule::Uuid],
        ),
        (
            "revision",
            vec![
                Rule::RequiredIf(
                    "operation",
                    &[
                        "preview",
                        "write",
                        "advance",
                        "status",
                        "report",
                        "cancel",
                        "acknowledge",
                        "resume",
                    ],
                ),
                Rule::Uuid,
            ],
        ),
        (
            "digest",
            vec![
                Rule::RequiredIf("operation", &["write", "advance", "acknowledge"]),
                Rule::Regex(DIGEST),
            ],
        ),
        (
            "step",
            vec![
                Rule::RequiredIf("operation", &["advance"]),
                Rule::String,
                Rule::Max(100),
            ],
        ),
        (
            "key",
            vec![
                Rule::RequiredIf("operation", &["advance"]),
                Rule::String,
                Rule::Max(100),
            ],
        ),
        (
            "actor",
            vec![
                Rule::Sometimes,
                Rule::In(&["author", "implementer", "verifier", "coordinator"]),
            ],
        ),
        (
            "candidate_digest",
            vec![
                Rule::RequiredIf("operation", &["acknowledge"]),
                Rule::Regex(DIGEST),
            ],
        ),
        (
            "evidence_digest",
            vec![
                Rule::RequiredIf("operation", &["acknowledge"]),
                Rule::Regex(DIGEST),
            ],
        ),
        (
            "recipient",
            vec![
                Rule::RequiredIf("operation", &["acknowledge"]),
                Rule::String,
                Rule::Max(100),
            ],
        ),
    ]
}

/// `SeamWorkflow::handle` for the operations Rust serves.
pub fn workflow(config: &MollyConfig, input: &Value) -> Result<Value, SeamError> {
    let failures = validate(input, &workflow_rules());
    let unknown_key = input
        .as_object()
        .is_some_and(|map| map.keys().any(|key| !ALLOWED.contains(&key.as_str())));
    if !failures.is_empty() || unknown_key {
        return Err(SeamError::new(
            "INPUT_INVALID",
            "Supply the documented fields for this seam operation. Clients cannot submit verification results.",
            "request",
        )
        .expected(json!(ALLOWED))
        .observed(failures.to_value()));
    }
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    let operation = text("operation");
    match operation {
        "list" => Ok(json!({
            "packs": packs::list(&config.package_root, text("workspace"))?,
            "catalogue": packs::catalogue(&config.package_root)?,
        })),
        "inspect" => packs::inspect(&config.package_root, text("workspace"), text("seam"), true),
        "compare" => packs::compare(&config.package_root, text("workspace"), text("seam")),
        "validate" => Ok(json!({
            "valid": true,
            "preview": seam_preview::validate(config, text("workspace"), text("seam"), &input["contract"])?,
        })),
        "preview" | "status" | "report" => seam_runs::read(config, operation, text("revision")),
        "graph" => seam_graph::graph(
            config,
            text("workspace"),
            input.get("revision").and_then(Value::as_str),
        ),
        "coverage" => seam_coverage::coverage(
            config,
            input.get("seam").and_then(Value::as_str),
            input.get("family").and_then(Value::as_str),
        ),
        other => Err(SeamError::unavailable(
            other,
            "it starts or changes a run, and runs stay on the PHP server until MOLLY-RUST-11.",
        )),
    }
}

/// The `catch (\Throwable)` of the seam tools: redacted error text plus the error as structured content.
pub fn failure_outcome(failure: &SeamError) -> ToolOutcome {
    let error = Redactor::of_process().value(&answered(failure.clone()).to_value());
    let message = error["message"].as_str().unwrap_or_default().to_owned();
    ToolOutcome::ErrorWithStructured(message, json!({"error": error}))
}

/// `MollySeam::handle`.
pub fn call(config: &MollyConfig, arguments: &Value) -> ToolOutcome {
    match workflow(config, arguments) {
        Ok(value) => ToolOutcome::Structured(value),
        Err(failure) => failure_outcome(&failure),
    }
}

/// `MollySeamRead::handle`.
pub fn call_read(config: &MollyConfig, arguments: &Value) -> ToolOutcome {
    let operation = arguments.get("operation");
    let allowed = operation
        .and_then(Value::as_str)
        .is_some_and(|operation| READ_OPERATIONS.contains(&operation));
    if !allowed {
        return failure_outcome(
            &SeamError::new(
                "PLAN_STEP_NOT_ALLOWED",
                "This read-only tool cannot change a seam plan.",
                "operation",
            )
            .expected(json!(READ_OPERATIONS))
            .observed(operation.cloned().unwrap_or(Value::Null)),
        );
    }
    call(config, arguments)
}
