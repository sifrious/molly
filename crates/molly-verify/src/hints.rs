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

/// The names of the functions that look like tests: an attribute with the word `test` is on them.
pub(crate) fn test_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut sign = false;
    for line in source.lines() {
        let mut rest = line.trim_start();
        while rest.starts_with("#[") {
            let end = match rest.find(']') {
                Some(end) => end,
                None => break,
            };
            let attr = &rest[2..end];
            rest = rest[end + 1..].trim_start();
            if attr.contains("test") && !attr.starts_with("cfg(") {
                sign = true;
            }
        }
        if rest.is_empty() || rest.starts_with("//") || !sign {
            continue;
        }
        if let Some(pos) = rest.find("fn ") {
            let name_part = &rest[pos + 3..];
            let end = name_part.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#'));
            let name = match end {
                Some(e) => &name_part[..e],
                None => name_part,
            };
            if !name.is_empty() {
                names.push(name.to_string());
            }
        }
        sign = false;
    }
    names
}

#[cfg(test)]
mod tests;
