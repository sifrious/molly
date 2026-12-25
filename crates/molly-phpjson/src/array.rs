//! PHP's value model: scalars and one ordered array type with integer or string keys.

use std::collections::HashMap;

/// A PHP array key. PHP turns a string such as `"12"` into the integer key 12.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    /// An integer key.
    Int(i64),
    /// Any other string key.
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
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer in the range of PHP's `int` (`i64`).
    Int(i64),
    /// A float.
    Float(f64),
    /// A string.
    Str(String),
    /// A list or an object. PHP has one type for both.
    Array(Array),
}

/// A PHP array: ordered, with unique keys. Setting an existing key keeps its position.
///
/// `index` maps each key to its place in `entries`, so `get` and `set` are constant time
/// instead of a linear scan (which was quadratic when decoding an object with many keys).
/// Every method that changes `entries` keeps `index` in step.
#[derive(Debug, Clone, Default)]
pub struct Array {
    entries: Vec<(Key, Value)>,
    index: HashMap<Key, usize>,
}

impl PartialEq for Array {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Array {
    /// An empty array.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A list: keys `0..n`.
    #[must_use]
    pub fn from_list(items: Vec<Value>) -> Self {
        let mut array = Self::new();
        for (index, value) in items.into_iter().enumerate() {
            array.push_new(Key::Int(i64::try_from(index).unwrap_or(i64::MAX)), value);
        }

        array
    }

    /// The number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries in order.
    pub fn iter(&self) -> impl Iterator<Item = &(Key, Value)> {
        self.entries.iter()
    }

    /// The value at `key`.
    #[must_use]
    pub fn get(&self, key: &Key) -> Option<&Value> {
        self.index
            .get(key)
            .map(|&position| &self.entries[position].1)
    }

    /// `$array[$key] = $value`: replace in place, or append.
    pub fn set(&mut self, key: Key, value: Value) {
        match self.index.get(&key) {
            Some(&position) => self.entries[position].1 = value,
            None => self.push_new(key, value),
        }
    }

    /// Append a key that is not present yet.
    fn push_new(&mut self, key: Key, value: Value) {
        self.index.insert(key.clone(), self.entries.len());
        self.entries.push((key, value));
    }

    fn reindex(&mut self) {
        self.index = self
            .entries
            .iter()
            .enumerate()
            .map(|(position, (key, _))| (key.clone(), position))
            .collect();
    }

    /// `array_is_list`: the keys are `0, 1, 2, ...` in order. An empty array is a list.
    #[must_use]
    pub fn is_list(&self) -> bool {
        self.entries
            .iter()
            .enumerate()
            .all(|(index, (key, _))| matches!(key, Key::Int(number) if usize::try_from(*number).is_ok_and(|n| n == index)))
    }

    /// Not empty, and not a list: an array PHP encodes as a JSON object.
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
        self.reindex();
    }

    /// Apply `change` to every value, keeping the keys (`array_map` on one array).
    #[must_use]
    pub fn map_values(&self, mut change: impl FnMut(&Value) -> Value) -> Array {
        let mut array = Array::new();
        for (key, value) in &self.entries {
            array.push_new(key.clone(), change(value));
        }

        array
    }
}
