//! Regular expressions for fixed patterns. A pattern that does not compile matches nothing, so
//! no call can panic.

use regex::Regex;

/// True when `pattern` compiles and matches `text`.
#[must_use]
pub fn is_match(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).is_ok_and(|regex| regex.is_match(text))
}

/// The text of capture `group` when `pattern` compiles and matches `text`.
#[must_use]
pub fn capture(pattern: &str, text: &str, group: usize) -> Option<String> {
    Regex::new(pattern)
        .ok()?
        .captures(text)?
        .get(group)
        .map(|found| found.as_str().to_owned())
}
