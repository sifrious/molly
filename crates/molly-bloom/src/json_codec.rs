//! Document encode, decode and schema check, ported from `src/Contracts/JsonDocument.php`.

use serde_json::Value;

/// `JsonDocument::decode`: parse `json` and require a JSON object.
/// - Invalid JSON (including "") gives `Err("Syntax error")`.
/// - A scalar, a JSON array, or an object that PHP treats as a list (the empty object `{}` and
///   objects whose keys are exactly "0", "1", ... in order) gives
///   `Err("CONTRACT_JSON_INVALID: A contract document must be a JSON object.")`.
/// - Leading and trailing whitespace is allowed; trailing text is a syntax error.
/// - For a repeated key the last value wins.
pub fn decode(_json: &str) -> Result<Value, String> {
    todo!("MME-9515: port JsonDocument::decode")
}

/// `JsonDocument::requireSchema`: `data["schema"]` must be exactly the string `schema`, else
/// `Err("CONTRACT_SCHEMA_INVALID: Expected {schema}.")`.
pub fn require_schema(_data: &Value, _schema: &str) -> Result<(), String> {
    todo!("MME-9515: port JsonDocument::requireSchema")
}

/// `JsonDocument::encode`: PHP `json_encode` with `JSON_UNESCAPED_SLASHES`, so no pretty
/// printing, `/` is not escaped, and every non-ASCII character is written as `\uXXXX` in
/// lowercase hex (characters above U+FFFF as a surrogate pair). `"`, `\`, `\n`, `\r`, `\t`,
/// `\f` (0x0c) and `\b` (0x08) use their short escapes and other control characters below 0x20
/// use `\u00XX`; 0x7f is written as is. Numbers keep serde_json's formatting.
pub fn encode(_data: &Value) -> String {
    todo!("MME-9515: port JsonDocument::encode")
}
