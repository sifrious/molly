//! UUID and path validators, ported from `src/Contracts/JsonDocument.php`.
//! Errors are the PHP `InvalidArgumentException` messages.

use serde_json::Value;

/// `JsonDocument::assertUuid`: `value` must match `\A[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\z`
/// case-insensitively (so no trailing newline), and is returned lowercased. Otherwise
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a UUID.")`.
pub fn assert_uuid(_value: &str, _key: &str) -> Result<String, String> {
    todo!("MME-9515: port JsonDocument::assertUuid")
}

/// `JsonDocument::uuid`: the field must be a non-empty string (the error is the one `string`
/// gives: `CONTRACT_FIELD_INVALID: {key} must be a non-empty string.`), then a UUID.
pub fn uuid(_data: &Value, _key: &str) -> Result<String, String> {
    todo!("MME-9515: port JsonDocument::uuid")
}

/// `JsonDocument::optionalUuid`: `Ok(None)` when missing or null; otherwise the optional-string
/// rules (`... must be a non-empty string or null.`) and then a UUID.
pub fn optional_uuid(_data: &Value, _key: &str) -> Result<Option<String>, String> {
    todo!("MME-9515: port JsonDocument::optionalUuid")
}

/// `JsonDocument::relativePath`: returns `path` unchanged when it is relative, otherwise
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a relative path.")`. It is rejected when it differs
/// from its PHP `trim` (which strips space, `\t`, `\n`, `\r`, `\0` and `\x0B`), starts with `/`,
/// contains `\` or a NUL byte, or when any `/`-separated segment is "", "." or "..". So "" and
/// "a/" are rejected, while ".hidden" and "..a" are fine.
pub fn relative_path(_path: &str, _key: &str) -> Result<String, String> {
    todo!("MME-9515: port JsonDocument::relativePath")
}
