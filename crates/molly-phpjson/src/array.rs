//! PHP's value model: scalars and one ordered array type with integer or string keys.

/// A PHP array key. PHP turns a string such as `"12"` into the integer key 12.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Int(i64),
    Str(String),
}

impl Key {
    /// The key as PHP's `(string)` cast prints it, which is how `ksort(SORT_STRING)` compares.
    #[must_use]
    pub fn to_text(&self) -> String {
        match self {
            Key::Int(number) => number.to_string(),
            Key::Str(text) => text.clone(),
        }
    }
}

/// The key PHP uses for the string `text`: a canonical decimal integer in `i64` range
/// (`"0"`, `"12"`, `"-5"`, not `"-0"`, `"05"` or `"+1"`) becomes an integer key.
#[must_use]
pub fn key_from_str(text: &str) -> Key {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let canonical = !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && text != "-0";

    if canonical {
        if let Ok(number) = text.parse::<i64>() {
            return Key::Int(number);
        }
    }

    Key::Str(text.to_owned())
}

/// A PHP value as `json_decode(.., true)` produces it.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Array),
}

/// A PHP array: ordered, with unique keys. Setting an existing key keeps its position.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Array {
    entries: Vec<(Key, Value)>,
}

impl Array {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A list: keys `0..n`.
    #[must_use]
    pub fn from_list(items: Vec<Value>) -> Self {
        let entries = items
            .into_iter()
            .enumerate()
            .map(|(index, value)| (Key::Int(i64::try_from(index).unwrap_or(i64::MAX)), value))
            .collect();

        Self { entries }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &(Key, Value)> {
        self.entries.iter()
    }

    #[must_use]
    pub fn get(&self, key: &Key) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(existing, _)| existing == key)
            .map(|(_, value)| value)
    }

    /// `$array[$key] = $value`: replace in place, or append.
    pub fn set(&mut self, key: Key, value: Value) {
        match self
            .entries
            .iter_mut()
            .find(|(existing, _)| *existing == key)
        {
            Some(slot) => slot.1 = value,
            None => self.entries.push((key, value)),
        }
    }

    /// `array_is_list`: the keys are `0, 1, 2, ...` in order. An empty array is a list.
    #[must_use]
    pub fn is_list(&self) -> bool {
        self.entries
            .iter()
            .enumerate()
            .all(|(index, (key, _))| matches!(key, Key::Int(number) if usize::try_from(*number).is_ok_and(|n| n == index)))
    }

    /// `MollySettings::isAssoc`: not empty, and not a list.
    #[must_use]
    pub fn is_assoc(&self) -> bool {
        !self.is_empty() && !self.is_list()
    }

    /// `ksort($array, SORT_STRING)`: by the keys' text, byte by byte.
    pub fn ksort_string(&mut self) {
        self.entries.sort_by(|left, right| {
            left.0
                .to_text()
                .as_bytes()
                .cmp(right.0.to_text().as_bytes())
        });
    }

    /// Apply `change` to every value, keeping the keys (`array_map` on one array).
    #[must_use]
    pub fn map_values(&self, mut change: impl FnMut(&Value) -> Value) -> Array {
        Array {
            entries: self
                .entries
                .iter()
                .map(|(key, value)| (key.clone(), change(value)))
                .collect(),
        }
    }
}
