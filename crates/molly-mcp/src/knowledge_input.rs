//! Input validation for `molly_knowledge`, ported from `MollyKnowledge::handle` in
//! `src/Mcp/MollyKnowledge.php`.

use serde_json::Value;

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
/// each field's rules in their order. Laravel's `integer` accepts a JSON integer or a string of
/// digits like "2" (PHP `FILTER_VALIDATE_INT`) but not 2.5. `\z` means a trailing newline fails the
/// regex. `between` and `max` on an integer compare its value; on a string, its character count;
/// on an array, its item count.
/// Which later rules still run after an earlier rule on the same field fails is Laravel's behavior;
/// the tests give the exact failure list for each input.
pub fn validate_knowledge(_input: &Value) -> Result<(), Vec<String>> {
    todo!("MME-9516: port MollyKnowledge validation")
}
