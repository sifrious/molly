//! UUID and path validators, ported from `src/Contracts/JsonDocument.php`.
//! Errors are the PHP `InvalidArgumentException` messages.

use serde_json::Value;

use crate::json_scalars::{optional_string, string};

/// The characters PHP's `trim()` removes by default.
pub(crate) fn php_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\0', '\u{0B}'])
}

/// Whether `text` is exactly `groups` runs of ASCII hex digits of these lengths, joined by `-`.
/// `lowercase_only` limits the digits to `0-9a-f`.
pub(crate) fn is_hex_groups(text: &str, groups: &[usize], lowercase_only: bool) -> bool {
    let digit = |byte: u8| {
        byte.is_ascii_digit()
            || (b'a'..=b'f').contains(&byte)
            || (!lowercase_only && (b'A'..=b'F').contains(&byte))
    };
    let parts: Vec<&str> = text.split('-').collect();

    parts.len() == groups.len()
        && parts
            .iter()
            .zip(groups)
            .all(|(part, length)| part.len() == *length && part.bytes().all(digit))
}

/// `JsonDocument::assertUuid`: `value` must match `\A[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\z`
/// case-insensitively (so no trailing newline), and is returned lowercased. Otherwise
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a UUID.")`.
pub fn assert_uuid(value: &str, key: &str) -> Result<String, String> {
    if is_hex_groups(value, &[8, 4, 4, 4, 12], false) {
        return Ok(value.to_ascii_lowercase());
    }

    Err(format!("CONTRACT_FIELD_INVALID: {key} must be a UUID."))
}

/// `JsonDocument::uuid`: the field must be a non-empty string (the error is the one `string`
/// gives: `CONTRACT_FIELD_INVALID: {key} must be a non-empty string.`), then a UUID.
pub fn uuid(data: &Value, key: &str) -> Result<String, String> {
    assert_uuid(&string(data, key)?, key)
}

/// `JsonDocument::optionalUuid`: `Ok(None)` when missing or null; otherwise the optional-string
/// rules (`... must be a non-empty string or null.`) and then a UUID.
pub fn optional_uuid(data: &Value, key: &str) -> Result<Option<String>, String> {
    optional_string(data, key)?
        .map(|value| assert_uuid(&value, key))
        .transpose()
}

/// `JsonDocument::relativePath`: returns `path` unchanged when it is relative, otherwise
/// `Err("CONTRACT_FIELD_INVALID: {key} must be a relative path.")`. It is rejected when it differs
/// from its PHP `trim` (which strips space, `\t`, `\n`, `\r`, `\0` and `\x0B`), starts with `/`,
/// contains `\` or a NUL byte, or when any `/`-separated segment is "", "." or "..". So "" and
/// "a/" are rejected, while ".hidden" and "..a" are fine.
pub fn relative_path(path: &str, key: &str) -> Result<String, String> {
    let relative = path == php_trim(path)
        && !path.starts_with('/')
        && !path.contains(['\\', '\0'])
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."));

    if relative {
        return Ok(path.to_owned());
    }

    Err(format!(
        "CONTRACT_FIELD_INVALID: {key} must be a relative path."
    ))
}
