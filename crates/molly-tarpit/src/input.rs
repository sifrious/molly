//! The review input `ReviewChanges::handle()` encodes:
//! `json_encode(['task' => …, 'structure' => …, 'before' => …, 'after' => …], JSON_THROW_ON_ERROR)`.
//! PHP's default flags escape `/` and every non-ASCII character.

use molly_complexity::structure::php_encode_default;
use serde_json::{Map, Value};

/// Files in the order the caller gives them, as PHP arrays keep insertion order. `None` is a
/// file that does not exist on that side.
pub type Files = Vec<(String, Option<Vec<u8>>)>;

/// Why the input could not be encoded. PHP throws `JsonException` for the same input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputError {
    pub path: String,
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "REVIEW_INPUT_INVALID: {} is not UTF-8 text, so it cannot be sent for review.",
            self.path
        )
    }
}

impl std::error::Error for InputError {}

fn files_value(files: &Files) -> Result<Value, InputError> {
    let mut map = Map::new();
    for (path, bytes) in files {
        let value = match bytes {
            None => Value::Null,
            Some(bytes) => Value::String(
                String::from_utf8(bytes.clone()).map_err(|_| InputError { path: path.clone() })?,
            ),
        };
        map.insert(path.clone(), value);
    }
    Ok(Value::Object(map))
}

/// The JSON text the reviewer receives.
pub fn encode(
    task: &str,
    structure: &Value,
    before: &Files,
    after: &Files,
) -> Result<String, InputError> {
    let mut input = Map::new();
    input.insert("task".into(), Value::String(task.to_owned()));
    input.insert("structure".into(), structure.clone());
    input.insert("before".into(), files_value(before)?);
    input.insert("after".into(), files_value(after)?);

    Ok(php_encode_default(&Value::Object(input)))
}
