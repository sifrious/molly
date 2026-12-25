//! `ReviewChanges::hasValidStructure()` and `findingsMatchFiles()` (PR #159) on the decoded PHP
//! value, with the Laravel validator rules they use written out:
//!
//! - `required` fails for null, a string that trims to "", and an empty array.
//! - Rules other than `required` and `present` skip a value that trims to "" (Laravel's
//!   `presentOrRuleIsImplicit`), so `"observations": ""` passes the validator. PHP then throws a
//!   `TypeError` building the summary, so the review fails; here it fails validation.
//! - `in:` compares strings, `array:keys` allows only those keys, `list` needs keys 0..n.

use molly_phpjson::{Array, Key, Value};

use crate::Finding;

const CODES: [&str; 7] = ["A", "B", "C", "D", "E", "F", "G"];
const FINDING_KEYS: [&str; 8] = [
    "code",
    "classification",
    "severity",
    "path",
    "line",
    "problem",
    "recommendation",
    "observations",
];

fn is_blank(text: &str) -> bool {
    text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\u{b}'))
        .is_empty()
}

/// Laravel's `required`.
fn required(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Str(text)) => !is_blank(text),
        Some(Value::Array(array)) => !array.is_empty(),
        Some(_) => true,
    }
}

fn get<'a>(array: &'a Array, key: &str) -> Option<&'a Value> {
    array.get(&Key::Str(key.to_owned()))
}

/// `array:keys`: an array whose keys are all in `keys`.
fn array_with_keys<'a>(value: Option<&'a Value>, keys: &[&str]) -> Option<&'a Array> {
    match value {
        Some(Value::Array(array))
            if array.iter().all(|(key, _)| match key {
                Key::Str(key) => keys.contains(&key.as_str()),
                Key::Int(_) => false,
            }) =>
        {
            Some(array)
        }
        _ => None,
    }
}

/// `required` and `in:` together: a non-blank string in `allowed`.
fn required_in(value: Option<&Value>, allowed: &[&str]) -> bool {
    matches!(value, Some(Value::Str(text)) if allowed.contains(&text.as_str()))
}

/// `required` and `string` together.
fn required_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::Str(text)) if !is_blank(text) => Some(text.clone()),
        _ => None,
    }
}

/// A validated review: its checks and findings.
pub struct Valid {
    pub checks: Array,
    pub findings: Vec<Finding>,
}

/// `hasValidStructure()`. Returns the typed findings when the review is complete and
/// consistent.
pub fn structure(result: &Value) -> Option<Valid> {
    let Value::Array(result) = result else {
        return None;
    };

    let checks_value = get(result, "checks");
    if !required(checks_value) {
        return None;
    }
    let checks = array_with_keys(checks_value, &CODES)?;
    for code in CODES {
        let check_value = get(checks, code);
        if !required(check_value) {
            return None;
        }
        let check = array_with_keys(check_value, &["status", "evidence"])?;
        if !required_in(get(check, "status"), &["clean", "findings"])
            || required_string(get(check, "evidence")).is_none()
        {
            return None;
        }
    }

    let Some(Value::Array(findings_value)) = get(result, "findings") else {
        return None;
    };
    if !findings_value.is_list() {
        return None;
    }

    let mut findings = Vec::new();
    for (_, item) in findings_value.iter() {
        let finding = array_with_keys(Some(item), &FINDING_KEYS)?;
        let observations = match get(finding, "observations") {
            None => None,
            Some(Value::Array(list)) if list.is_list() => {
                let mut ids = Vec::new();
                for (_, id) in list.iter() {
                    match id {
                        Value::Str(id) => ids.push(id.clone()),
                        _ => return None,
                    }
                }
                Some(ids)
            }
            Some(_) => return None,
        };
        let line = match get(finding, "line") {
            Some(Value::Int(line)) if *line >= 1 => *line,
            _ => return None,
        };
        if !required_in(get(finding, "code"), &CODES)
            || !required_in(
                get(finding, "classification"),
                &["essential", "accidental", "pragmatic"],
            )
            || !required_in(get(finding, "severity"), &["blocking", "warning"])
        {
            return None;
        }
        let text = |key| required_string(get(finding, key));
        findings.push(Finding {
            code: text("code")?,
            classification: text("classification")?,
            severity: text("severity")?,
            path: text("path")?,
            line,
            problem: text("problem")?,
            recommendation: text("recommendation")?,
            observations,
        });
    }

    for code in CODES {
        let Some(Value::Array(check)) = get(checks, code) else {
            return None;
        };
        let says_findings =
            matches!(get(check, "status"), Some(Value::Str(status)) if status == "findings");
        let has_findings = findings.iter().any(|finding| finding.code == code);
        if says_findings != has_findings {
            return None;
        }
    }

    Some(Valid {
        checks: checks.clone(),
        findings,
    })
}

/// `findingsMatchFiles()`: every finding names a supplied after-file, a line inside it, and is
/// blocking only when accidental.
pub fn findings_match_files(findings: &[Finding], after: &crate::input::Files) -> bool {
    findings.iter().all(|finding| {
        let Some((_, bytes)) = after.iter().rev().find(|(path, _)| *path == finding.path) else {
            return false;
        };
        let newlines = bytes.as_deref().map_or(0, |bytes| {
            bytes.iter().filter(|byte| **byte == b'\n').count()
        });
        let line_ok = usize::try_from(finding.line).is_ok_and(|line| line <= newlines + 1);
        line_ok && (finding.severity != "blocking" || finding.classification == "accidental")
    })
}
