//! Input validation for `molly_plan`, ported from `MollyPlan::handle` in `src/Mcp/MollyPlan.php`.

use serde_json::Value;

/// Validates the request the way Laravel's `$request->validate` does for the rules in the PHP
/// method cited above. `Ok(())` when every rule passes. Otherwise `Err` lists the failures as
/// `"field:Rule"` strings (Laravel's `failed()` names), ordered by the rule list (field first,
/// then rule order within the field). A rule that fails is listed once.
pub fn validate_plan(_input: &Value) -> Result<(), Vec<String>> {
    todo!("MME-9516: port MollyPlan validation")
}
