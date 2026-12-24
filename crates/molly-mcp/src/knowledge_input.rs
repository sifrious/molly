//! Input validation for `molly_knowledge`, ported from `MollyKnowledge::handle` in
//! `src/Mcp/MollyKnowledge.php`.

use serde_json::Value;

use crate::knowledge::validate_input;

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
/// each field's rules in their order. The server uses the same rules through
/// [`crate::validator`], so this function and `tools/call molly_knowledge` agree.
pub fn validate_knowledge(input: &Value) -> Result<(), Vec<String>> {
    let failures = validate_input(input);
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.failed_rules())
    }
}
