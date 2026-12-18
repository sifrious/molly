//! Input validation for `molly_guide`, ported from `MollyGuide::handle` in `src/Mcp/MollyGuide.php`.

use serde_json::Value;

/// Validates the request the way Laravel's `$request->validate` does for these rules:
///
/// - `operation`: `required`, `in:graph,source`
/// - `id`: `required_if:operation,source`, `string`, `max:100`
///
/// `Ok(())` when every rule passes. Otherwise `Err` lists the failures as `"field:Rule"` strings
/// (Laravel's `failed()` names, such as `"id:RequiredIf"`, `"operation:In"`, `"id:Max"`), ordered by
/// the rule list above (field first, then rule order within the field). A rule that fails is
/// listed once. `required` fails for a missing key, null and "" (after PHP `trim`). `max:100` on a
/// string counts characters. The cases in the tests show which rules run for odd types.
pub fn validate_guide(_input: &Value) -> Result<(), Vec<String>> {
    todo!("MME-9516: port MollyGuide validation")
}
