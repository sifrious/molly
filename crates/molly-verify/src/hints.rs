//! Signs of a test in the text of a file. The compiler knows better, so a sign can only take a
//! `PASS` away.

/// Whether a macro is called where a function could be. It can make tests.
pub(crate) fn calls_a_macro(source: &str) -> bool {
    source.lines().any(|line| {
        line.split_once('!').is_some_and(|(before, _after)| {
            !before.is_empty()
                && before != "macro_rules"
                && before
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == ':')
        })
    })
}

/// Whether a part of the file is compiled only under a condition other than `test`.
pub(crate) fn has_a_condition(source: &str) -> bool {
    source
        .lines()
        .any(|line| line.replace("cfg(test)", "").contains("[cfg"))
}

/// The names of the functions that look like tests: an attribute with the word `test` is on them.
pub(crate) fn test_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut sign = false;
    let enders: &[char] = &[';', '{', '}'];
    for line in source.lines() {
        let mut rest = line.trim_start();
        if rest.starts_with("//") {
            continue;
        }
        while let Some(inner) = rest.strip_prefix("#[") {
            let (attr, after) = match inner.split_once(']') {
                Some((attr, after)) => (attr, after),
                None => (inner, ""),
            };
            sign = sign || (attr.contains("test") && !attr.starts_with("cfg("));
            rest = after.trim_start();
        }
        if sign {
            names.extend(
                rest.split_once("fn ")
                    .and_then(|(_, after)| {
                        after
                            .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '#'))
                            .next()
                    })
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned),
            );
        }
        if rest.contains("fn ") || rest.ends_with(enders) {
            sign = false;
        }
    }
    names
}

#[cfg(test)]
mod tests;
