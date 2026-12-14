//! Signs of a test in the text of a file. The compiler knows better, so a sign can only take a
//! `PASS` away.

/// Whether a macro is called where a function could be. It can make tests.
pub(crate) fn calls_a_macro(source: &str) -> bool {
    for line in source.lines() {
        if let Some((before, _after)) = line.split_once('!') {
            if before.is_empty() || before == "macro_rules" {
                continue;
            }
            if before
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == ':')
            {
                return true;
            }
        }
    }
    false
}

/// Whether a part of the file is compiled only under a condition other than `test`.
pub(crate) fn has_a_condition(source: &str) -> bool {
    for line in source.lines() {
        if line.contains("[cfg") && !line.contains("cfg(test)") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests;
