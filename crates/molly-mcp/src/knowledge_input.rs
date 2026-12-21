//! Input validation for `molly_knowledge`, ported from `MollyKnowledge::handle` in
//! `src/Mcp/MollyKnowledge.php`.

use serde_json::Value;

use crate::validation::{Field, Rule, ascii_digits, validate};

/// `\A(?:\d+|desktop-2|mobile-4|notes-\d{4}-\d{2}-\d{2})\z`
fn version(text: &str) -> bool {
    if ascii_digits(text) || text == "desktop-2" || text == "mobile-4" {
        return true;
    }
    let Some(date) = text.strip_prefix("notes-") else {
        return false;
    };
    let parts: Vec<&str> = date.split('-').collect();
    matches!(parts.as_slice(), [year, month, day]
        if year.len() == 4 && month.len() == 2 && day.len() == 2
            && [year, month, day].iter().all(|part| ascii_digits(part)))
}

/// `\A[a-z][a-z0-9_]{0,49}\z`
fn relation(text: &str) -> bool {
    let bytes = text.as_bytes();
    (1..=50).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

const FIELDS: &[Field] = &[
    Field {
        name: "concept",
        rules: &[Rule::Required, Rule::String, Rule::Max(200)],
        each: &[],
    },
    Field {
        name: "namespace",
        rules: &[
            Rule::Sometimes,
            Rule::String,
            Rule::In(&["laravel", "nativephp", "tarpit"]),
        ],
        each: &[],
    },
    Field {
        name: "version",
        rules: &[Rule::Sometimes, Rule::String, Rule::Regex(version)],
        each: &[],
    },
    Field {
        name: "depth",
        rules: &[Rule::Sometimes, Rule::Integer, Rule::Between(0, 3)],
        each: &[],
    },
    Field {
        name: "limit",
        rules: &[Rule::Sometimes, Rule::Integer, Rule::Between(1, 40)],
        each: &[],
    },
    Field {
        name: "relations",
        rules: &[Rule::Sometimes, Rule::Array, Rule::Max(20)],
        each: &[Rule::String, Rule::Regex(relation)],
    },
];

/// Validates the request the way Laravel's `$request->validate` does for these rules, in order:
///
/// - `concept`: `required`, `string`, `max:200`
/// - `namespace`: `sometimes`, `string`, `in:laravel,nativephp,tarpit`
/// - `version`: `sometimes`, `string`, `regex:/\A(?:\d+|desktop-2|mobile-4|notes-\d{4}-\d{2}-\d{2})\z/`
/// - `depth`: `sometimes`, `integer`, `between:0,3`
/// - `limit`: `sometimes`, `integer`, `between:1,40`
/// - `relations`: `sometimes`, `array`, `max:20`
/// - `relations.*` (each item, named `relations.0`, `relations.1`, ...): `string`,
///   `regex:/\A[a-z][a-z0-9_]{0,49}\z/`
///
/// `Ok(())` when everything passes. Otherwise `Err` lists failures as `"field:Rule"` strings
/// (`"concept:Required"`, `"depth:Between"`, `"relations.1:Regex"`, ...) in the order above, with
/// each field's rules in their order. A JSON object is a PHP array, so `relations` accepts one and
/// names its items by key (`"relations.k:Regex"`). The engine in `validation.rs` explains which
/// rules are skipped for blank, absent and null values.
pub fn validate_knowledge(input: &Value) -> Result<(), Vec<String>> {
    validate(input, FIELDS)
}
