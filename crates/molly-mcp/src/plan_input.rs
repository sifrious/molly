//! Input validation for `molly_plan`, ported from `MollyPlan::handle` in `src/Mcp/MollyPlan.php`.
//!
//! The Molly server behind `molly-core mcp` does not serve `molly_plan`; it creates and changes
//! plans, so it stays on the PHP server until MOLLY-RUST-11. `molly-mcp --read-tools` serves its
//! `show` operation alone and refuses the rest after these rules ran (`readonly.rs`).

use serde_json::Value;

use crate::validation::{Field, Rule, validate};

const FIELDS: &[Field] = &[
    Field {
        name: "operation",
        rules: &[
            Rule::Required,
            Rule::In(&["create", "show", "answer", "suggest"]),
        ],
        each: &[],
    },
    Field {
        name: "description",
        rules: &[
            Rule::RequiredIf("operation", &["create"]),
            Rule::String,
            Rule::Max(1500),
        ],
        each: &[],
    },
    Field {
        name: "guided",
        rules: &[Rule::Sometimes, Rule::Boolean],
        each: &[],
    },
    Field {
        name: "id",
        rules: &[
            Rule::RequiredIf("operation", &["show", "answer", "suggest"]),
            Rule::String,
            Rule::Max(100),
        ],
        each: &[],
    },
    Field {
        name: "step",
        rules: &[
            Rule::RequiredIf("operation", &["answer"]),
            Rule::In(&["outcome", "state", "laravel", "boundaries", "verification"]),
        ],
        each: &[],
    },
    Field {
        name: "answer",
        rules: &[
            Rule::RequiredIf("operation", &["answer"]),
            Rule::String,
            Rule::Max(600),
        ],
        each: &[],
    },
];

/// Validates the request the way Laravel's `$request->validate` does for the rules in
/// `MollyPlan::handle`:
///
/// - `operation`: `required`, `in:create,show,answer,suggest`
/// - `description`: `required_if:operation,create`, `string`, `max:1500`
/// - `guided`: `sometimes`, `boolean`
/// - `id`: `required_if:operation,show,answer,suggest`, `string`, `max:100`
/// - `step`: `required_if:operation,answer`, `in:outcome,state,laravel,boundaries,verification`
/// - `answer`: `required_if:operation,answer`, `string`, `max:600`
///
/// `Ok(())` when every rule passes. Otherwise `Err` lists the failures as `"field:Rule"` strings
/// (Laravel's `failed()` names), ordered by the rule list (field first, then rule order within
/// the field). A rule that fails is listed once. This checks the whole PHP rule set, including
/// the write operations; the read-only server refuses those after validation (`readonly.rs`).
pub fn validate_plan(input: &Value) -> Result<(), Vec<String>> {
    validate(input, FIELDS)
}
