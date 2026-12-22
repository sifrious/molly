//! Read a Pest or PHPUnit JUnit report into the verification document the RED classifier
//! takes (`VerifyChanges::handle` shape: `status`, `reason`, counts, `failing_tests`,
//! `identified_required_test`).
//!
//! This is new Rust, not a byte port: `VerifyChanges` reads the report with DOM and XPath and
//! also runs Pest itself. The rules kept from it: a report with a DOCTYPE or another root than
//! `testsuites`/`testsuite` is `junit_invalid`; the reason is the first of `no_tests`,
//! `tests_failed`, `tests_skipped_or_incomplete`, `no_assertions`, `test_process_failed`,
//! `false_green`; failing tests are capped at 50 with messages cut to 512 bytes.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

#[derive(Debug, Clone, Default)]
struct Element {
    name: String,
    attributes: Vec<(String, String)>,
    text: String,
    children: Vec<Element>,
}

impl Element {
    fn attribute(&self, name: &str) -> &str {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, value)| value.as_str())
    }

    fn walk<'a>(&'a self, found: &mut Vec<&'a Element>) {
        found.push(self);
        for child in &self.children {
            child.walk(found);
        }
    }
}

fn decode_entities(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let end = rest[start..]
            .find(';')
            .ok_or_else(|| "unterminated entity".to_owned())?;
        let entity = &rest[start + 1..start + end];
        let decoded = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| format!("bad entity &{entity};"))?
            }
            _ if entity.starts_with('#') => entity[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| format!("bad entity &{entity};"))?,
            _ => return Err(format!("unknown entity &{entity};")),
        };
        out.push(decoded);
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn parse_attributes(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut attributes = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let equals = rest.find('=').ok_or("attribute without value")?;
        let name = rest[..equals].trim().to_owned();
        let after = rest[equals + 1..].trim_start();
        let quote = after.chars().next().ok_or("attribute without value")?;
        if quote != '"' && quote != '\'' {
            return Err("unquoted attribute".to_owned());
        }
        let close = after[1..].find(quote).ok_or("unterminated attribute")?;
        attributes.push((name, decode_entities(&after[1..=close])?));
        rest = after[close + 2..].trim_start();
    }
    Ok(attributes)
}

/// Parse the subset of XML that JUnit reports use. A DOCTYPE is refused.
fn parse(document: &str) -> Result<Element, String> {
    let mut stack: Vec<Element> = vec![Element::default()];
    let mut rest = document;
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            stack
                .last_mut()
                .expect("the root holder stays")
                .text
                .push_str(&decode_entities(rest)?);
            break;
        };
        let text = &rest[..open];
        if !text.is_empty() {
            stack
                .last_mut()
                .expect("the root holder stays")
                .text
                .push_str(&decode_entities(text)?);
        }
        rest = &rest[open..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").ok_or("unterminated comment")?;
            rest = &rest[end + 3..];
        } else if let Some(body) = rest.strip_prefix("<![CDATA[") {
            let end = body.find("]]>").ok_or("unterminated CDATA")?;
            stack
                .last_mut()
                .expect("the root holder stays")
                .text
                .push_str(&body[..end]);
            rest = &body[end + 3..];
        } else if rest.starts_with("<?") {
            let end = rest.find("?>").ok_or("unterminated declaration")?;
            rest = &rest[end + 2..];
        } else if rest.starts_with("<!") {
            return Err("a DOCTYPE or declaration is not allowed".to_owned());
        } else if let Some(body) = rest.strip_prefix("</") {
            let end = body.find('>').ok_or("unterminated tag")?;
            let name = body[..end].trim();
            let element = stack.pop().ok_or("unbalanced tag")?;
            if element.name != name || stack.is_empty() {
                return Err(format!("unexpected </{name}>"));
            }
            stack
                .last_mut()
                .expect("checked above")
                .children
                .push(element);
            rest = &body[end + 1..];
        } else {
            let end = rest.find('>').ok_or("unterminated tag")?;
            let inner = &rest[1..end];
            let (inner, closed) = match inner.strip_suffix('/') {
                Some(inner) => (inner, true),
                None => (inner, false),
            };
            let (name, attributes) = match inner.find(char::is_whitespace) {
                Some(space) => (&inner[..space], parse_attributes(&inner[space..])?),
                None => (inner, Vec::new()),
            };
            let element = Element {
                name: name.to_owned(),
                attributes,
                ..Element::default()
            };
            if closed {
                stack
                    .last_mut()
                    .expect("the root holder stays")
                    .children
                    .push(element);
            } else {
                stack.push(element);
            }
            rest = &rest[end + 1..];
        }
    }
    if stack.len() != 1 {
        return Err("unclosed element".to_owned());
    }
    let mut holder = stack.pop().expect("one holder");
    if holder.children.len() != 1 {
        return Err("a document has one root element".to_owned());
    }
    Ok(holder.children.remove(0))
}

/// Cut to at most `limit` bytes on a character boundary, as `mb_strcut`.
fn cut(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn number(element: &Element, name: &str) -> i64 {
    element.attribute(name).trim().parse().unwrap_or(0)
}

fn test_names(test_path: &str) -> Vec<String> {
    let base = test_path.rsplit('/').next().unwrap_or(test_path);
    let base = base
        .strip_suffix(".php")
        .or_else(|| base.strip_suffix(".PHP"))
        .unwrap_or(base);
    let mut names = vec![base.to_owned()];
    if base.len() > 4 && base.ends_with("Test") {
        names.push(base[..base.len() - 4].to_owned());
    }
    names
}

fn by_path(node: &Element, test_path: &str, names: &[String]) -> Option<bool> {
    let file = node.attribute("file").replace('\\', "/");
    let path = file.split("::").next().unwrap_or("");
    if path.is_empty() {
        return None;
    }
    Some(
        path == test_path
            || path.ends_with(&format!("/{test_path}"))
            || (!path.contains('/') && names.iter().any(|name| name == path)),
    )
}

fn by_class(node: &Element, names: &[String]) -> bool {
    let class = if node.attribute("class").is_empty() {
        node.attribute("classname")
    } else {
        node.attribute("class")
    };
    let class = class.replace(['.', '\\'], "/");
    !class.is_empty()
        && names
            .iter()
            .any(|name| class.rsplit('/').next() == Some(name.as_str()))
}

/// `VerifyChanges::identifiesRequiredTest`, for a file test path (not a directory).
fn identifies(cases: &[&Element], test_path: &str) -> bool {
    let names = test_names(test_path);
    cases
        .iter()
        .any(|node| by_path(node, test_path, &names).unwrap_or(false) || by_class(node, &names))
}

/// The class a PSR-4 test file declares: `tests/Feature/GreetingTest.php` is
/// `Tests\Feature\GreetingTest`.
fn expected_class(test_path: &str) -> String {
    let stem = test_path.strip_suffix(".php").unwrap_or(test_path);
    let mut parts: Vec<String> = stem.split('/').map(str::to_owned).collect();
    if let Some(first) = parts.first_mut() {
        let mut chars = first.chars();
        if let Some(initial) = chars.next() {
            *first = initial.to_uppercase().chain(chars).collect();
        }
    }
    parts.join("\\")
}

/// Whether one test case comes from the locked file, exactly. When any case of the report has
/// a `file`, a case must have one too, and it must be `<repo>/<test_path>` (or `test_path`
/// itself when the report writes relative paths). Only a report with no `file` anywhere falls
/// back to the class, which must be the file's whole PSR-4 class name (Pest's `P\` prefix
/// allowed), not just its last part.
fn belongs(case: &Element, test_path: &str, repos: &[PathBuf], files_given: bool) -> bool {
    let file = case.attribute("file").replace('\\', "/");
    let path = file.split("::").next().unwrap_or("");
    if files_given {
        if path.is_empty() {
            return false;
        }
        return path == test_path
            || repos
                .iter()
                .any(|repo| Path::new(path) == repo.join(test_path));
    }
    let class = if case.attribute("class").is_empty() {
        case.attribute("classname")
    } else {
        case.attribute("class")
    };
    let class = class.replace('.', "\\");
    let class = class.strip_prefix("P\\").unwrap_or(&class);
    !class.is_empty() && class == expected_class(test_path)
}

/// What a RED report holds, split by the locked file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    /// Test cases of the locked file.
    pub own: usize,
    /// Test cases of any other file.
    pub foreign: usize,
    /// Cases of the locked file with a failure or an error.
    pub own_failing: usize,
}

/// Split a JUnit report's cases into the locked file's and the rest, for a test of the
/// repository at `repo`. `None` when the report does not parse.
pub fn scope(report: &[u8], test_path: &str, repo: &Path) -> Option<Scope> {
    let root = parse(std::str::from_utf8(report).ok()?).ok()?;
    let mut nodes = Vec::new();
    root.walk(&mut nodes);
    let mut repos = vec![repo.to_path_buf()];
    if let Ok(real) = std::fs::canonicalize(repo) {
        repos.push(real);
    }
    let files_given = nodes
        .iter()
        .any(|node| node.name == "testcase" && !node.attribute("file").is_empty());
    let mut found = Scope {
        own: 0,
        foreign: 0,
        own_failing: 0,
    };
    for case in nodes.iter().filter(|node| node.name == "testcase") {
        if belongs(case, test_path, &repos, files_given) {
            found.own += 1;
            if case
                .children
                .iter()
                .any(|child| child.name == "failure" || child.name == "error")
            {
                found.own_failing += 1;
            }
        } else {
            found.foreign += 1;
        }
    }
    Some(found)
}

/// Build the verification document from a run: the report (if any), the exit status and the
/// combined output.
pub fn verification(
    report: Option<&[u8]>,
    successful: bool,
    output: &str,
    test_path: &str,
) -> Value {
    let base = json!({
        "status": "failed", "tests": 0, "assertions": 0, "failures": 0, "errors": 0,
        "skipped": 0, "output": output,
    });
    let with_reason = |mut document: Value, reason: &str| {
        document["reason"] = json!(reason);
        document
    };
    let Some(report) = report else {
        return with_reason(base, "junit_missing");
    };
    let Some(root) = std::str::from_utf8(report)
        .ok()
        .and_then(|text| parse(text).ok())
        .filter(|root| root.name == "testsuites" || root.name == "testsuite")
    else {
        return with_reason(base, "junit_invalid");
    };
    let mut nodes = Vec::new();
    root.walk(&mut nodes);
    let cases: Vec<&Element> = nodes
        .iter()
        .copied()
        .filter(|node| node.name == "testcase")
        .collect();
    let suites_and_cases: Vec<&Element> = nodes
        .iter()
        .copied()
        .filter(|node| node.name == "testcase" || node.name == "testsuite")
        .collect();
    let mut failures = 0;
    let mut errors = 0;
    let mut skipped = 0;
    let mut assertions = 0;
    let mut failing = Vec::new();
    for case in &cases {
        assertions += number(case, "assertions");
        for problem in &case.children {
            match problem.name.as_str() {
                "failure" | "error" => {
                    if problem.name == "failure" {
                        failures += 1;
                    } else {
                        errors += 1;
                    }
                    if failing.len() < 50 {
                        let message = if problem.attribute("message").is_empty() {
                            problem.text.trim().to_owned()
                        } else {
                            problem.attribute("message").trim().to_owned()
                        };
                        let file = case.attribute("file").replace('\\', "/");
                        failing.push(json!({
                            "name": case.attribute("name"),
                            "file": file.split("::").next().unwrap_or(""),
                            "kind": problem.name,
                            "type": problem.attribute("type"),
                            "message": cut(&message, 512),
                        }));
                    }
                }
                "skipped" | "incomplete" => skipped += 1,
                _ => {}
            }
        }
    }
    let tests = cases.len() as i64;
    let identified = identifies(&suites_and_cases, test_path);
    let mut document = base;
    document["tests"] = json!(tests);
    document["assertions"] = json!(assertions);
    document["failures"] = json!(failures);
    document["errors"] = json!(errors);
    document["skipped"] = json!(skipped);
    document["identified_required_test"] = json!(identified);
    document["failing_tests"] = Value::Array(failing);
    let reason = if tests == 0 {
        Some("no_tests")
    } else if failures > 0 || errors > 0 {
        Some("tests_failed")
    } else if skipped > 0 {
        Some("tests_skipped_or_incomplete")
    } else if assertions == 0 {
        Some("no_assertions")
    } else if !successful {
        Some("test_process_failed")
    } else if !identified {
        Some("false_green")
    } else {
        None
    };
    match reason {
        Some(reason) => with_reason(document, reason),
        None => {
            document["status"] = json!("passed");
            document
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAILING: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="Tests" tests="2" assertions="1" errors="1" failures="1">
    <testcase name="it greets" file="tests/Feature/GreetingTest.php::it greets" class="Tests\Feature\GreetingTest" assertions="1">
      <failure type="PHPUnit\Framework\ExpectationFailedException">Failed asserting that &apos;a&apos; is &quot;b&quot;.</failure>
    </testcase>
    <testcase name="it waves" file="tests/Feature/GreetingTest.php::it waves" assertions="0">
      <error type="Error" message="Class &quot;App\Greeting&quot; not found"/>
    </testcase>
  </testsuite>
</testsuites>"#;

    #[test]
    fn reads_failing_cases() {
        let document = verification(
            Some(FAILING.as_bytes()),
            false,
            "",
            "tests/Feature/GreetingTest.php",
        );
        assert_eq!(document["reason"], "tests_failed");
        assert_eq!(document["tests"], 2);
        assert_eq!(document["identified_required_test"], true);
        assert_eq!(
            document["failing_tests"][0]["message"],
            "Failed asserting that 'a' is \"b\"."
        );
        assert_eq!(
            document["failing_tests"][1]["message"],
            "Class \"App\\Greeting\" not found"
        );
        assert_eq!(document["failing_tests"][1]["kind"], "error");
    }

    #[test]
    fn scope_splits_the_locked_file_from_the_rest() {
        let mixed = r#"<testsuites><testsuite name="T">
<testcase name="a" file="tests/Feature/GreetingTest.php::a" assertions="1"/>
<testcase name="b" file="tests/Feature/OtherTest.php::b" assertions="0"><failure>no</failure></testcase>
<testcase name="c" class="Tests\Feature\GreetingTest" assertions="1"/>
</testsuite></testsuites>"#;
        let repo = Path::new("/r/app");
        let test = "tests/Feature/GreetingTest.php";
        // c has no file while others do: it is not counted as the locked file's.
        let found = scope(mixed.as_bytes(), test, repo).unwrap();
        assert_eq!(
            found,
            Scope {
                own: 1,
                foreign: 2,
                own_failing: 0
            }
        );
        let found = scope(FAILING.as_bytes(), test, repo).unwrap();
        assert_eq!(found.own_failing, 2);
        assert_eq!(found.foreign, 0);
        assert!(scope(b"<!DOCTYPE x><testsuite/>", "tests/ATest.php", repo).is_none());
    }

    #[test]
    fn a_file_of_the_same_name_elsewhere_is_not_the_locked_file() {
        let repo = Path::new("/r/app");
        let test = "tests/Feature/GreetingTest.php";
        let report = r#"<testsuite name="T">
<testcase name="a" file="/r/app/tests/Feature/GreetingTest.php::a" assertions="1"/>
<testcase name="b" file="/r/packages/p/tests/Feature/GreetingTest.php::b" assertions="0"><failure>no</failure></testcase>
</testsuite>"#;
        let found = scope(report.as_bytes(), test, repo).unwrap();
        assert_eq!((found.own, found.foreign, found.own_failing), (1, 1, 0));
    }

    #[test]
    fn the_class_fallback_needs_the_whole_class_name() {
        let repo = Path::new("/r/app");
        let test = "tests/Feature/GreetingTest.php";
        let report = r#"<testsuite name="T">
<testcase name="a" class="Tests\Unit\GreetingTest" assertions="0"><failure>no</failure></testcase>
<testcase name="b" class="P\Tests\Feature\GreetingTest" assertions="0"><failure>no</failure></testcase>
<testcase name="c" classname="Tests.Feature.GreetingTest" assertions="1"/>
</testsuite>"#;
        let found = scope(report.as_bytes(), test, repo).unwrap();
        assert_eq!((found.own, found.foreign, found.own_failing), (2, 1, 1));
    }

    #[test]
    fn passing_and_broken_reports() {
        let passing = r#"<testsuite name="T"><testcase name="a" file="tests/ATest.php" assertions="2"/></testsuite>"#;
        let document = verification(Some(passing.as_bytes()), true, "", "tests/ATest.php");
        assert_eq!(document["status"], "passed");
        let other = verification(Some(passing.as_bytes()), true, "", "tests/BTest.php");
        assert_eq!(other["reason"], "false_green");
        let doctype = "<!DOCTYPE x><testsuite/>";
        assert_eq!(
            verification(Some(doctype.as_bytes()), true, "", "tests/ATest.php")["reason"],
            "junit_invalid"
        );
        assert_eq!(
            verification(None, false, "", "tests/ATest.php")["reason"],
            "junit_missing"
        );
    }
}
