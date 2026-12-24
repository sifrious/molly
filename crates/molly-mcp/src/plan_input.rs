//! Input validation for `molly_plan`, ported from `MollyPlan::handle` in `src/Mcp/MollyPlan.php`.
//!
//! The Rust server does not serve `molly_plan`; it creates and changes plans, so it stays on the
//! PHP server until MOLLY-RUST-11. These rules are kept for that port.

use serde_json::Value;

use crate::validator::{Rule, Rules, validate};

fn rules() -> Rules {
    vec![
        (
            "operation",
            vec![
                Rule::Required,
                Rule::In(&["create", "show", "answer", "suggest"]),
            ],
        ),
        (
            "description",
            vec![
                Rule::RequiredIf("operation", &["create"]),
                Rule::String,
                Rule::Max(1500),
            ],
        ),
        ("guided", vec![Rule::Sometimes, Rule::Boolean]),
        (
            "id",
            vec![
                Rule::RequiredIf("operation", &["show", "answer", "suggest"]),
                Rule::String,
                Rule::Max(100),
            ],
        ),
        (
            "step",
            vec![
                Rule::RequiredIf("operation", &["answer"]),
                Rule::In(&["outcome", "state", "laravel", "boundaries", "verification"]),
            ],
        ),
        (
            "answer",
            vec![
                Rule::RequiredIf("operation", &["answer"]),
                Rule::String,
                Rule::Max(600),
            ],
        ),
    ]
}

/// Validates the request the way Laravel's `$request->validate` does for the rules in the PHP
/// method cited above. `Ok(())` when every rule passes. Otherwise `Err` lists the failures as
/// `"field:Rule"` strings (Laravel's `failed()` names), ordered by the rule list (field first,
/// then rule order within the field).
pub fn validate_plan(input: &Value) -> Result<(), Vec<String>> {
    let failures = validate(input, &rules());
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.failed_rules())
    }
}
