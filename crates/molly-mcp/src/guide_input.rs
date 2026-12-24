//! Input validation for `molly_guide`, ported from `MollyGuide::handle` in `src/Mcp/MollyGuide.php`.

use serde_json::Value;

use crate::guide::validate_input;

/// Validates the request the way Laravel's `$request->validate` does for these rules:
///
/// - `operation`: `required`, `in:graph,source`
/// - `id`: `required_if:operation,source`, `string`, `max:100`
///
/// `Ok(())` when every rule passes. Otherwise `Err` lists the failures as `"field:Rule"` strings
/// (Laravel's `failed()` names, such as `"id:RequiredIf"`, `"operation:In"`, `"id:Max"`), ordered by
/// the rule list above (field first, then rule order within the field).
pub fn validate_guide(input: &Value) -> Result<(), Vec<String>> {
    let failures = validate_input(input);
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.failed_rules())
    }
}
