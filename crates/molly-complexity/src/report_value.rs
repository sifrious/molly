//! Small constructors for the PHP-shaped values reports are made of.

use molly_phpjson::{Array, Key, Value};

/// An ordered array with string keys that are never numeric, such as `code_lines`.
#[derive(Default)]
pub(crate) struct Object(Array);

impl Object {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with(mut self, key: &str, value: Value) -> Self {
        self.0.set(Key::Str(key.to_owned()), value);
        self
    }

    pub(crate) fn build(self) -> Value {
        Value::Array(self.0)
    }
}

pub(crate) fn list(items: Vec<Value>) -> Value {
    Value::Array(Array::from_list(items))
}

pub(crate) fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

pub(crate) fn texts(values: &[String]) -> Value {
    list(values.iter().map(|value| text(value)).collect())
}

pub(crate) fn optional_text(value: Option<&str>) -> Value {
    value.map_or(Value::Null, text)
}

pub(crate) fn int(value: u64) -> Value {
    Value::Int(i64::try_from(value).unwrap_or(i64::MAX))
}

pub(crate) fn count(value: usize) -> Value {
    Value::Int(i64::try_from(value).unwrap_or(i64::MAX))
}
