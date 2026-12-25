//! Input validation for `molly_verify`, ported from `MollyVerify::handle` in `src/Mcp/MollyVerify.php`.
//!
//! The Molly server behind `molly-core mcp` does not serve `molly_verify`; it runs checks, so it
//! stays on the PHP server until MOLLY-RUST-11. `molly-mcp --read-tools` serves `latest` and
//! `check_evidence` alone and refuses the rest after these rules ran (`readonly.rs`).

use serde_json::Value;

use crate::validation::{Field, Rule, validate};

const FIELDS: &[Field] = &[
    Field {
        name: "operation",
        rules: &[
            Rule::Required,
            Rule::In(&[
                "inspect_permissions",
                "run",
                "run_permissionless",
                "retry_native_ui",
                "latest",
                "check_evidence",
            ]),
        ],
        each: &[],
    },
    Field {
        name: "evidence",
        rules: &[Rule::Sometimes, Rule::String, Rule::Max(500)],
        each: &[],
    },
    Field {
        name: "candidate",
        rules: &[Rule::Sometimes, Rule::Nullable, Rule::String, Rule::Max(40)],
        each: &[],
    },
    Field {
        name: "project",
        rules: &[
            Rule::Sometimes,
            Rule::Nullable,
            Rule::String,
            Rule::Max(500),
        ],
        each: &[],
    },
    Field {
        name: "task",
        rules: &[Rule::Sometimes, Rule::Nullable, Rule::String, Rule::Max(64)],
        each: &[],
    },
    Field {
        name: "run",
        rules: &[Rule::Sometimes, Rule::Nullable, Rule::String, Rule::Max(64)],
        each: &[],
    },
    Field {
        name: "check_id",
        rules: &[
            Rule::RequiredIf("operation", &["check_evidence"]),
            Rule::String,
            Rule::Max(20),
        ],
        each: &[],
    },
    Field {
        name: "attempt",
        rules: &[Rule::Sometimes, Rule::Integer, Rule::Min(1)],
        each: &[],
    },
];

/// Validates the request the way Laravel's `$request->validate` does for the rules in
/// `MollyVerify::handle`:
///
/// - `operation`: `required`, `in:inspect_permissions,run,run_permissionless,retry_native_ui,latest,check_evidence`
/// - `evidence`: `sometimes`, `string`, `max:500`
/// - `candidate`, `project`, `task`, `run`: `sometimes`, `nullable`, `string`, `max:40`, `500`, `64`, `64`
/// - `check_id`: `required_if:operation,check_evidence`, `string`, `max:20`
/// - `attempt`: `sometimes`, `integer`, `min:1`
///
/// `Ok(())` when every rule passes. Otherwise `Err` lists the failures as `"field:Rule"` strings
/// (Laravel's `failed()` names), ordered by the rule list (field first, then rule order within
/// the field). A rule that fails is listed once. This checks the whole PHP rule set, including
/// the operations that run a verification; the read-only server refuses those after validation
/// (`readonly.rs`).
pub fn validate_verify(input: &Value) -> Result<(), Vec<String>> {
    validate(input, FIELDS)
}
