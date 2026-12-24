//! Input validation for `molly_verify`, ported from `MollyVerify::handle` in `src/Mcp/MollyVerify.php`.
//!
//! The Rust server does not serve `molly_verify`; it runs checks, so it stays on the PHP server
//! until MOLLY-RUST-11. These rules are kept for that port.

use serde_json::Value;

use crate::validator::{Rule, Rules, validate};

fn rules() -> Rules {
    vec![
        (
            "operation",
            vec![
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
        ),
        (
            "evidence",
            vec![Rule::Sometimes, Rule::String, Rule::Max(500)],
        ),
        (
            "candidate",
            vec![Rule::Sometimes, Rule::Nullable, Rule::String, Rule::Max(40)],
        ),
        (
            "project",
            vec![
                Rule::Sometimes,
                Rule::Nullable,
                Rule::String,
                Rule::Max(500),
            ],
        ),
        (
            "task",
            vec![Rule::Sometimes, Rule::Nullable, Rule::String, Rule::Max(64)],
        ),
        (
            "run",
            vec![Rule::Sometimes, Rule::Nullable, Rule::String, Rule::Max(64)],
        ),
        (
            "check_id",
            vec![
                Rule::RequiredIf("operation", &["check_evidence"]),
                Rule::String,
                Rule::Max(20),
            ],
        ),
        (
            "attempt",
            vec![Rule::Sometimes, Rule::Integer, Rule::Min(1)],
        ),
    ]
}

/// Validates the request the way Laravel's `$request->validate` does for the rules in the PHP
/// method cited above. `Ok(())` when every rule passes. Otherwise `Err` lists the failures as
/// `"field:Rule"` strings (Laravel's `failed()` names), ordered by the rule list (field first,
/// then rule order within the field).
pub fn validate_verify(input: &Value) -> Result<(), Vec<String>> {
    let failures = validate(input, &rules());
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.failed_rules())
    }
}
