//! What the output of a verification command says about the candidate.

use std::path::Path;

/// Function names that follow a `#[test]` attribute.
#[must_use]
pub fn test_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut armed = false;

    for line in source.lines().map(str::trim) {
        if line.starts_with("#[test]") {
            armed = true;
        } else if armed && !line.starts_with("#[") {
            let rest = line
                .trim_start_matches("pub ")
                .trim_start_matches("async ")
                .strip_prefix("fn ");
            if let Some(rest) = rest {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    names.push(name);
                }
            }
            armed = false;
        }
    }

    names
}

pub(crate) fn is_cargo_test(cmd: &[String]) -> bool {
    cmd.first()
        .and_then(|program| Path::new(program).file_name())
        .is_some_and(|name| name == "cargo")
        && cmd.iter().skip(1).any(|arg| arg == "test")
}

/// Expected protected tests that libtest did not report as `ok`. A `FAILED` summary or
/// test line also leaves its tests unconfirmed.
#[must_use]
pub fn tests_not_confirmed(stdout: &str, expected: &[String]) -> Vec<String> {
    let summaries: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("test result: "))
        .collect();
    if summaries.is_empty()
        || summaries
            .iter()
            .any(|line| !line.starts_with("test result: ok."))
    {
        return expected.to_vec();
    }

    expected
        .iter()
        .filter(|name| {
            let reports: Vec<&str> = stdout
                .lines()
                .filter_map(|line| line.strip_prefix("test "))
                .filter_map(|rest| rest.rsplit_once(" ... "))
                .filter(|(test, _)| *test == name.as_str() || test.ends_with(&format!("::{name}")))
                .map(|(_, result)| result)
                .collect();
            reports.len() != 1 || reports[0] != "ok"
        })
        .cloned()
        .collect()
}

/// Test names from cargo's `test <name> ... FAILED` lines.
pub(crate) fn failing_tests(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| {
            line.strip_prefix("test ")
                .and_then(|rest| rest.strip_suffix(" ... FAILED"))
                .map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_names_come_from_test_attributes() {
        let source =
            "#[test]\nfn a_b() {}\n#[test]\n#[should_panic]\npub fn c() {}\nfn helper() {}\n";
        assert_eq!(test_names(source), vec!["a_b".to_owned(), "c".to_owned()]);
    }

    #[test]
    fn exit_zero_without_test_lines_is_not_confirmed() {
        let expected = vec!["add_works".to_owned(), "sub_works".to_owned()];
        assert_eq!(tests_not_confirmed("", &expected), expected);
        let half = "running 2 tests\ntest add_works ... ok\n";
        assert_eq!(tests_not_confirmed(half, &expected), expected);
        let ok = "running 2 tests\ntest add_works ... ok\ntest sub_works ... ok\n\ntest result: ok. 2 passed; 0 failed\n";
        assert!(tests_not_confirmed(ok, &expected).is_empty());
        let ignored = "test add_works ... ok\ntest sub_works ... ignored\ntest result: ok. 1 passed; 0 failed; 1 ignored\n";
        assert_eq!(
            tests_not_confirmed(ignored, &expected),
            vec!["sub_works".to_owned()]
        );
        let doubled = "test add_works ... ok\ntest add_works ... ok\ntest sub_works ... ok\ntest result: ok. 3 passed\n";
        assert_eq!(
            tests_not_confirmed(doubled, &expected),
            vec!["add_works".to_owned()]
        );
    }
}
