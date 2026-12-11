//! Input validation for `molly_connections`, ported from `MollyConnections::handle` in
//! `src/Mcp/MollyConnections.php`.

use serde_json::Value;

/// Validates the request the way Laravel's `$request->validate` does for these rules:
///
/// - `task`: `required`, `string`, `max:100`
/// - `stored`: `sometimes`, `boolean`
///
/// `Ok(())` when every rule passes. Otherwise `Err` lists failures as `"field:Rule"` strings
/// (`"task:Required"`, `"task:String"`, `"task:Max"`, `"stored:Boolean"`), ordered by the rule list
/// above. Laravel's `boolean` accepts true, false, 0, 1, "0" and "1" only. `sometimes` skips the
/// field's rules when the key is absent (a present null still runs them).
pub fn validate_connections(_input: &Value) -> Result<(), Vec<String>> {
    todo!("MME-9516: port MollyConnections validation")
}
