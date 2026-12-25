//! Port of `src/Journal/JournalRenderer.php`: pure Markdown rendering for task and project
//! journals. Documents are `serde_json` values shaped like the PHP arrays: an empty array is
//! `Value::Array`, and a key that is missing or `null` reads as unset, as with PHP's `??`.

use serde_json::Value;

use crate::CodedError;
use crate::text::{escape_bytes, float_to_string, is_numeric, split_lines};

/// `JournalRenderer::GLOSSARY_START`.
pub const GLOSSARY_START: &str = "<!-- molly:glossary:start -->";

/// `JournalRenderer::GLOSSARY_END`.
pub const GLOSSARY_END: &str = "<!-- molly:glossary:end -->";

/// `JournalRenderer::GLOSSARY_SOURCE`: the PHP file that defines the glossary terms.
pub const GLOSSARY_SOURCE: &str = "src/Journal/JournalRenderer.php";

/// What `glossarySourceLink()` returns: `source` for a path in the workspace, `package_source`
/// for a path inside the package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLink {
    pub kind: &'static str,
    pub reference: String,
}

/// `$value[$key] ?? null`: the member of an object, or `None` when it is missing, null, or the
/// value is not an object.
#[must_use]
pub fn at<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .as_object()?
        .get(key)
        .filter(|member| !member.is_null())
}

fn text_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    at(value, key).and_then(Value::as_str)
}

/// The members of an array or object, as `foreach` visits them. Anything else has none.
fn members(value: Option<&Value>) -> Vec<&Value> {
    match value {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(map)) => map.values().collect(),
        _ => Vec::new(),
    }
}

/// `foreach ($value ?? [] as ...)` over a value that may be anything: an array or object is
/// visited, and any other value makes PHP raise a warning, which Laravel turns into an error.
fn members_strict(value: Option<&Value>) -> Result<Vec<&Value>, CodedError> {
    let kind = match value {
        None | Some(Value::Null | Value::Array(_) | Value::Object(_)) => return Ok(members(value)),
        Some(Value::String(_)) => "string",
        Some(Value::Bool(true)) => "true",
        Some(Value::Bool(false)) => "false",
        Some(Value::Number(number)) if number.is_f64() => "float",
        Some(Value::Number(_)) => "int",
    };

    Err(CodedError::new(format!(
        "foreach() argument must be of type array|object, {kind} given"
    )))
}

/// `escape()` of a value: scalars are escaped, anything else is `Not recorded`.
#[must_use]
pub fn escape(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => escape_bytes(text.as_bytes()),
        Some(Value::Bool(flag)) => (if *flag { "yes" } else { "no" }).to_owned(),
        Some(Value::Number(number)) => {
            let text = number
                .as_i64()
                .map(|integer| integer.to_string())
                .or_else(|| {
                    number
                        .as_u64()
                        .map(|integer| float_to_string(integer as f64))
                })
                .unwrap_or_else(|| float_to_string(number.as_f64().unwrap_or(0.0)));
            escape_bytes(text.as_bytes())
        }
        _ => "Not recorded".to_owned(),
    }
}

/// `escape()` of a string.
#[must_use]
pub fn escape_text(text: &str) -> String {
    escape_bytes(text.as_bytes())
}

/// `quote()` of a value: a string becomes a block quote, anything else `> Not recorded`.
#[must_use]
pub fn quote(value: Option<&Value>) -> String {
    let Some(Value::String(text)) = value else {
        return "> Not recorded".to_owned();
    };

    split_lines(text.as_bytes())
        .into_iter()
        .map(|line| format!("> {}", escape_bytes(line)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn quote_str(text: &str) -> String {
    quote(Some(&Value::String(text.to_owned())))
}

/// PHP truthiness of a decoded value.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|float| float != 0.0),
        Some(Value::String(text)) => !text.is_empty() && text != "0",
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// `(int) $value` for a decoded value.
fn to_int(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .unwrap_or_else(|| number.as_f64().unwrap_or(0.0) as i64),
        Some(Value::Bool(flag)) => i64::from(*flag),
        Some(Value::String(text)) => {
            let trimmed = text.trim_start();
            let sign_length = usize::from(trimmed.starts_with(['+', '-']));
            let digits = trimmed
                .get(sign_length..)
                .unwrap_or("")
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();

            trimmed
                .get(..sign_length + digits)
                .and_then(|prefix| prefix.parse().ok())
                .unwrap_or(0)
        }
        _ => 0,
    }
}

/// `stringList()`: the members that are strings.
fn string_list(value: Option<&Value>) -> Vec<String> {
    members(value)
        .into_iter()
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect()
}

fn label(lines: &mut Vec<String>, items: &[&str]) {
    lines.extend(items.iter().map(|item| (*item).to_owned()));
}

/// `ucfirst()` for the ASCII words the renderer uses.
fn ucfirst(word: &str) -> String {
    let mut characters = word.chars();

    characters.next().map_or_else(String::new, |first| {
        first.to_ascii_uppercase().to_string() + characters.as_str()
    })
}

/// `Isolation::pest($verification)`.
fn pest_sentence(verification: &Value) -> String {
    let status =
        text_at(verification, "status").filter(|status| matches!(*status, "passed" | "failed"));
    let Some(status) = status else {
        return "Pest did not run.".to_owned();
    };

    match text_at(verification, "isolation") {
        Some("landlock") => format!("Pest {status} in the Landlock sandbox of this computer."),
        Some("container") => format!("Pest {status} in a Linux container, with Landlock inside."),
        Some("none") => {
            format!("Pest {status} without isolation: the code ran with your user's permissions.")
        }
        _ => format!("Pest {status}. Whether it was isolated is not recorded."),
    }
}

/// Renders task and project journals.
#[derive(Debug, Clone, Copy, Default)]
pub struct JournalRenderer;

impl JournalRenderer {
    /// `renderTask($task)`.
    pub fn render_task(&self, task: &Value) -> Result<String, CodedError> {
        let value = |key: &str| escape(at(task, key));
        let or = |key: &str, fallback: &str| match at(task, key) {
            Some(found) => escape(Some(found)),
            None => escape_text(fallback),
        };
        let mut lines: Vec<String> = Vec::new();
        label(
            &mut lines,
            &[
                "# Task journal",
                "",
                "This file is a snapshot of saved evidence. The host database remains the source of truth. Export again to refresh it.",
                "",
            ],
        );
        lines.push(format!("- Task UUID: {}", value("id")));
        lines.push(format!("- Nickname: {}", or("nickname", "Unnamed")));
        lines.push(format!("- Status: {}", value("status")));
        lines.push(format!("- Created: {}", value("created_at")));
        lines.push(format!("- Updated: {}", value("updated_at")));
        lines.push(format!(
            "- Stop requested: {}",
            or("stop_requested_at", "No")
        ));
        lines.push(format!("- Required test: {}", value("test_path")));
        lines.push(format!(
            "- Test protection: {}",
            if truthy(at(task, "allow_test_edits")) {
                "writable for this task"
            } else {
                "protected"
            }
        ));
        lines.push(format!(
            "- Approved test digest: {}",
            or("test_digest", "none")
        ));
        for key in ["test_lock_lines", "issue_lines", "lifecycle_lines"] {
            lines.extend(string_list(at(task, key)));
        }
        lines.push(String::new());
        lines.push("## Requested work".to_owned());
        lines.push(String::new());
        lines.push(quote(at(task, "prompt")));
        lines.push(String::new());
        lines.push("## Editable files".to_owned());
        lines.push(String::new());
        for path in members(at(task, "paths")) {
            lines.push(format!("- {}", escape(Some(path))));
        }
        label(&mut lines, &["", "## Attempts", ""]);

        let runs = members(at(task, "runs"));
        if runs.is_empty() {
            lines.push("No attempts recorded.".to_owned());
        }
        for (index, run) in runs.into_iter().enumerate() {
            if run.is_array() || run.is_object() {
                lines.extend(self.attempt(run, i64::try_from(index).unwrap_or(0) + 1)?);
            }
        }

        Ok(lines.join("\n") + "\n")
    }

    /// `attempt($run, $number)`.
    pub fn attempt(&self, run: &Value, number: i64) -> Result<Vec<String>, CodedError> {
        let empty = Value::Array(Vec::new());
        let section = |report: &'_ Value, key: &str| -> Value {
            at(report, key)
                .filter(|member| member.is_array() || member.is_object())
                .cloned()
                .unwrap_or_else(|| empty.clone())
        };
        let report = at(run, "report")
            .filter(|member| member.is_array() || member.is_object())
            .cloned()
            .unwrap_or_else(|| empty.clone());

        let mut lines = vec![
            format!("### Attempt {number}"),
            String::new(),
            format!("- Run UUID: {}", escape(at(run, "id"))),
            format!("- Status: {}", escape(at(run, "status"))),
            format!("- Created: {}", escape(at(run, "created_at"))),
            format!("- Updated: {}", escape(at(run, "updated_at"))),
            String::new(),
        ];
        for (key, heading) in [
            ("summary", "Summary"),
            ("error", "Failure"),
            ("stop_reason", "Stop reason"),
        ] {
            if let Some(text) = text_at(&report, key).filter(|text| !text.is_empty()) {
                lines.push(format!("{heading}:"));
                lines.push(String::new());
                lines.push(quote_str(text));
                lines.push(String::new());
            }
        }

        lines.extend(self.verification(&section(&report, "verification")));
        lines.extend(self.authored_test(&section(&report, "authored_test"))?);
        lines.extend(self.receipts(&section(&report, "verification_receipts")));
        lines.extend(self.review(&section(&report, "review"))?);
        lines.extend(self.measurements(&report)?);

        Ok(lines)
    }

    /// `verification($verification)`.
    #[must_use]
    pub fn verification(&self, verification: &Value) -> Vec<String> {
        let mut lines = vec![
            "#### Pest verification".to_owned(),
            String::new(),
            pest_sentence(verification),
            String::new(),
            format!("- Status: {}", escape(at(verification, "status"))),
        ];
        for key in ["tests", "assertions", "failures", "errors", "skipped"] {
            lines.push(format!(
                "- {}: {}",
                ucfirst(key),
                escape(at(verification, key))
            ));
        }
        for key in ["reason", "error"] {
            if let Some(text) = text_at(verification, key) {
                lines.push(String::new());
                lines.push(quote_str(text));
            }
        }
        lines.push(String::new());

        lines
    }

    /// `authoredTest($check)`.
    pub fn authored_test(&self, check: &Value) -> Result<Vec<String>, CodedError> {
        if members(Some(check)).is_empty() {
            return Ok(Vec::new());
        }

        let mut lines = vec![
            "#### Authored test check".to_owned(),
            String::new(),
            format!("- Classification: {}", escape(at(check, "classification"))),
            format!("- Reason: {}", escape(at(check, "reason"))),
        ];
        for cause in members_strict(at(check, "causes"))? {
            if !(cause.is_array() || cause.is_object()) {
                continue;
            }
            lines.push(format!(
                "- Cause {}: {}",
                escape(at(cause, "cause")),
                escape(at(cause, "explanation"))
            ));
            for test in members_strict(at(cause, "tests"))? {
                lines.push(format!("  - {}", escape(Some(test))));
            }
        }
        lines.push(String::new());

        Ok(lines)
    }

    /// `receipts($receipts)`.
    #[must_use]
    pub fn receipts(&self, receipts: &Value) -> Vec<String> {
        if members(Some(receipts)).is_empty() {
            return Vec::new();
        }

        let mut lines = vec!["#### Verification receipts".to_owned(), String::new()];
        for receipt in members(Some(receipts)) {
            if !(receipt.is_array() || receipt.is_object()) {
                continue;
            }
            lines.push(format!(
                "- {}: {} / {}",
                escape(at(receipt, "verifier")),
                escape(at(receipt, "state")),
                escape(at(receipt, "evidence_digest"))
            ));
        }
        lines.push(String::new());

        lines
    }

    /// `review($review)`.
    pub fn review(&self, review: &Value) -> Result<Vec<String>, CodedError> {
        let status = match at(review, "status") {
            Some(found) => escape(Some(found)),
            None if at(review, "checks").is_some() => escape_text("See checks below"),
            None => escape(None),
        };
        let mut lines = vec![
            "#### Tarpit review".to_owned(),
            String::new(),
            format!("- Status: {status}"),
            String::new(),
        ];
        let checks = at(review, "checks");
        for code in ['A', 'B', 'C', 'D', 'E', 'F', 'G'] {
            let check = checks
                .and_then(|found| at(found, &code.to_string()))
                .filter(|member| member.is_array() || member.is_object());
            let status = check.and_then(|found| at(found, "status"));
            lines.push(format!("- {code}: {}", escape(status)));
            if let Some(text) = check.and_then(|found| text_at(found, "evidence")) {
                lines.push(String::new());
                lines.push(quote_str(text));
                lines.push(String::new());
            }
        }
        for key in ["reason", "error"] {
            if let Some(text) = text_at(review, key) {
                lines.push(String::new());
                lines.push(quote_str(text));
                lines.push(String::new());
            }
        }
        for finding in members_strict(at(review, "findings"))? {
            if !(finding.is_array() || finding.is_object()) {
                continue;
            }
            lines.push(String::new());
            lines.push(format!(
                "Finding {}: {} / {}",
                escape(at(finding, "code")),
                escape(at(finding, "severity")),
                escape(at(finding, "classification"))
            ));
            lines.push(format!(
                "- File: {}:{}",
                escape(at(finding, "path")),
                escape(at(finding, "line"))
            ));
            lines.push(String::new());
            lines.push(quote(at(finding, "problem")));
            lines.push(String::new());
            lines.push("Suggested change:".to_owned());
            lines.push(String::new());
            lines.push(quote(at(finding, "recommendation")));
            lines.push(String::new());
        }
        let no_findings = match at(review, "findings") {
            Some(Value::Array(items)) => items.is_empty(),
            Some(Value::Object(map)) => map.is_empty(),
            _ => false,
        };
        if no_findings {
            lines.push(String::new());
            lines.push("No findings recorded.".to_owned());
        }
        lines.push(String::new());

        Ok(lines)
    }

    /// `measurements($report)`.
    pub fn measurements(&self, report: &Value) -> Result<Vec<String>, CodedError> {
        let mut lines = vec![
            "#### Clever measurements".to_owned(),
            String::new(),
            "Measurements are separate from Tarpit findings. Lower counts alone do not prove a simpler design.".to_owned(),
            String::new(),
        ];
        let mut limitations: Vec<String> = Vec::new();
        for (key, heading) in [
            ("complexity_before", "Before changes"),
            ("complexity_after", "After changes"),
        ] {
            let measurement =
                at(report, key).filter(|member| member.is_array() || member.is_object());
            let empty = Value::Array(Vec::new());
            let measurement = measurement.unwrap_or(&empty);
            lines.push(format!(
                "- {heading}: {}",
                escape(at(measurement, "status"))
            ));
            for field in ["reason", "detail"] {
                if let Some(text) = text_at(measurement, field) {
                    lines.push(String::new());
                    lines.push(quote_str(text));
                    lines.push(String::new());
                }
            }
            for probe in members_strict(at(measurement, "probes"))? {
                if !(probe.is_array() || probe.is_object()) {
                    continue;
                }
                let name = escape(at(probe, "name").or_else(|| at(probe, "key")));
                lines.push(format!("- {name}: {}", escape(at(probe, "status"))));
                for (metric, value) in metric_entries(at(probe, "metrics"))? {
                    let counted = match value {
                        Value::Number(_) | Value::Bool(_) => true,
                        Value::String(text) => is_numeric(text),
                        _ => false,
                    };
                    if counted {
                        lines.push(format!(
                            "  - {}: {}",
                            escape_text(&metric.replace('_', " ")),
                            escape(Some(value))
                        ));
                    }
                }
                for warning in members(
                    at(probe, "warnings").filter(|found| found.is_array() || found.is_object()),
                ) {
                    lines.push(format!("  - Warning: {}", escape(Some(warning))));
                }
                if let Some(text) = text_at(probe, "skip_reason") {
                    lines.push(String::new());
                    lines.push(quote_str(text));
                    lines.push(String::new());
                }
                for caveat in members(
                    at(probe, "caveats").filter(|found| found.is_array() || found.is_object()),
                ) {
                    let limitation = format!("{name}: {}", escape(Some(caveat)));
                    if !limitations.contains(&limitation) {
                        limitations.push(limitation);
                    }
                }
            }
        }
        if !limitations.is_empty() {
            lines.push(String::new());
            lines.push("Limitations of these measurements:".to_owned());
            lines.push(String::new());
            lines.extend(
                limitations
                    .into_iter()
                    .map(|limitation| format!("- {limitation}")),
            );
        }
        lines.push(String::new());

        Ok(lines)
    }

    /// `renderProject($entries)`.
    pub fn render_project(&self, entries: &Value) -> Result<String, CodedError> {
        let mut lines: Vec<String> = Vec::new();
        label(
            &mut lines,
            &[
                "# Project journal",
                "",
                "This file is a generated view of saved tasks and attempts. Stable task and run UUIDs identify the entries. The host database remains the source of truth.",
                "",
                "It shows the records as they were when `php artisan molly:journal --project` last ran. Run the command again to refresh it.",
                "",
            ],
        );
        let entries = members(Some(entries));
        if entries.is_empty() {
            lines.push("No tasks recorded.".to_owned());
        }
        for entry in entries {
            if entry.is_array() || entry.is_object() {
                lines.extend(self.project_entry(entry)?);
                lines.push(String::new());
            }
        }

        Ok(lines.join("\n") + "\n")
    }

    /// `projectEntry($entry)`.
    pub fn project_entry(&self, entry: &Value) -> Result<Vec<String>, CodedError> {
        if text_at(entry, "kind") != Some("attempt") {
            return Ok(self.task_entry(entry));
        }

        let run = at(entry, "run")
            .filter(|member| member.is_array() || member.is_object())
            .unwrap_or(entry);
        let number = if at(entry, "number").is_some() {
            to_int(at(entry, "number"))
        } else {
            1
        };
        let mut lines = self.attempt(run, number)?;
        if let Some(first) = lines.first_mut() {
            *first = format!("## Attempt {number}");
        }
        let identity = [
            format!(
                "- Task UUID: {}",
                escape(at(entry, "task_id").or_else(|| at(entry, "id")))
            ),
            format!(
                "- Nickname: {}",
                match at(entry, "nickname") {
                    Some(found) => escape(Some(found)),
                    None => escape_text("Unnamed"),
                }
            ),
        ];

        let mut combined: Vec<String> = lines.iter().take(2).cloned().collect();
        combined.extend(identity);
        combined.extend(lines.into_iter().skip(2));

        Ok(combined)
    }

    fn task_entry(&self, entry: &Value) -> Vec<String> {
        let mut lines = vec![
            "## Task created".to_owned(),
            String::new(),
            format!("- Task UUID: {}", escape(at(entry, "id"))),
            format!(
                "- Nickname: {}",
                match at(entry, "nickname") {
                    Some(found) => escape(Some(found)),
                    None => escape_text("Unnamed"),
                }
            ),
            format!("- Status: {}", escape(at(entry, "status"))),
            format!("- Created: {}", escape(at(entry, "created_at"))),
            format!("- Updated: {}", escape(at(entry, "updated_at"))),
            format!("- Required test: {}", escape(at(entry, "test_path"))),
            format!(
                "- Test protection: {}",
                if truthy(at(entry, "allow_test_edits")) {
                    "writable for this task"
                } else {
                    "protected"
                }
            ),
            format!(
                "- Approved test digest: {}",
                match at(entry, "test_digest") {
                    Some(found) => escape(Some(found)),
                    None => escape_text("none"),
                }
            ),
        ];
        for key in ["test_lock_lines", "issue_lines", "lifecycle_lines"] {
            lines.extend(string_list(at(entry, key)));
        }
        lines.push(String::new());
        lines.push(quote(at(entry, "prompt")));
        lines.push(String::new());

        lines
    }

    /// `glossarySourceLink($workspace)`.
    #[must_use]
    pub fn glossary_source_link(&self, workspace: &str) -> SourceLink {
        let root = workspace.trim_end_matches('/');
        if std::path::Path::new(&format!("{root}/vendor/sifrious/molly/{GLOSSARY_SOURCE}"))
            .is_file()
        {
            return SourceLink {
                kind: "source",
                reference: format!("vendor/sifrious/molly/{GLOSSARY_SOURCE}"),
            };
        }

        let composer = std::fs::read(format!("{root}/composer.json"))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| molly_phpjson::decode(&text, 512).ok());
        let is_molly = match composer {
            Some(molly_phpjson::Value::Array(document)) => matches!(
                document.get(&molly_phpjson::key_from_str("name")),
                Some(molly_phpjson::Value::Str(name)) if name == "sifrious/molly"
            ),
            _ => false,
        };
        if is_molly && std::path::Path::new(&format!("{root}/{GLOSSARY_SOURCE}")).is_file() {
            return SourceLink {
                kind: "source",
                reference: GLOSSARY_SOURCE.to_owned(),
            };
        }

        SourceLink {
            kind: "package_source",
            reference: format!("package:sifrious/molly/{GLOSSARY_SOURCE}"),
        }
    }

    /// `glossaryTerms()`: the term and definition pairs of the managed glossary section.
    #[must_use]
    pub fn glossary_terms(&self) -> [(&'static str, &'static str); 11] {
        [
            (
                "Task",
                "A saved request, editable file scope, and required Pest test. The UUID stays the same when its nickname changes. The required test is protected unless the task explicitly allows test edits.",
            ),
            (
                "Nickname",
                "An optional readable task reference. Commands also accept the task UUID.",
            ),
            (
                "Attempt",
                "One saved run linked to a task. Retrying creates another attempt without replacing earlier evidence.",
            ),
            (
                "Verification",
                "The recorded Pest result and counts. A skipped or missing check is not a pass.",
            ),
            (
                "Tarpit review",
                "Seven checks, A through G, with evidence and findings for the supplied files. A clean review is not a full repository audit.",
            ),
            (
                "Accidental complexity",
                "A finding whose removal preserves the required behavior. A blocking finding prevents completion.",
            ),
            (
                "Clever measurements",
                "Recorded code-structure measurements before and after changes. They remain separate from Tarpit findings.",
            ),
            (
                "Project journal",
                "A generated view of saved tasks and attempts in creation order. Stable task and run UUIDs identify the entries. Task journals also list recorded lifecycle events from `.molly/lifecycle.jsonl`.",
            ),
            (
                "Recorded pull request",
                "A human-opened GitHub pull request URL stored after molly:pr-opened --approve. Molly does not open the pull request.",
            ),
            (
                "Recorded merge",
                "A 40-character merge commit SHA stored after molly:merged --approve. Molly does not merge.",
            ),
            (
                "Handoff",
                "A bounded envelope for a child Bloom workspace. The recipient cannot widen file scope, edit the protected test, or merge.",
            ),
        ]
    }

    /// `glossaryCopy($source)`.
    #[must_use]
    pub fn glossary_copy(&self, source: Option<&SourceLink>) -> String {
        let link = match source {
            Some(SourceLink {
                kind: "source",
                reference,
            }) => {
                format!(" Source: [{reference}](../{reference})")
            }
            Some(SourceLink {
                kind: "package_source",
                reference,
            }) => {
                format!(" Source: `{reference}`")
            }
            _ => String::new(),
        };
        let mut lines = vec![
            "## Molly terms".to_owned(),
            String::new(),
            "Molly updates this marked section with the project journal. Add project-specific definitions outside the section.".to_owned(),
            String::new(),
        ];
        lines.extend(
            self.glossary_terms()
                .into_iter()
                .map(|(term, definition)| format!("- {term}: {definition}{link}")),
        );
        lines.push(String::new());
        lines.push("The database records remain the source of truth. Editing this file or JOURNAL.md does not change a task or its attempts.".to_owned());
        lines.push(String::new());

        lines.join("\n")
    }

    /// `replaceManagedGlossary($existing, $source)`: replace the managed section and keep what
    /// the user wrote outside the markers.
    ///
    /// # Errors
    ///
    /// `JOURNAL_WRITE_FAILED` when the markers are incomplete or repeated.
    pub fn replace_managed_glossary(
        &self,
        existing: &[u8],
        source: Option<&SourceLink>,
    ) -> Result<Vec<u8>, CodedError> {
        let section = format!(
            "{GLOSSARY_START}\n{}{GLOSSARY_END}",
            self.glossary_copy(source)
        )
        .into_bytes();
        let contents: Vec<u8> = if existing.is_empty() {
            b"# Project glossary\n".to_vec()
        } else {
            existing.to_vec()
        };
        let starts = find_all(&contents, GLOSSARY_START.as_bytes());
        let ends = find_all(&contents, GLOSSARY_END.as_bytes());

        if starts.is_empty() && ends.is_empty() {
            let mut out = contents;
            out.push(b'\n');
            out.extend(section);
            out.push(b'\n');

            return Ok(out);
        }
        let (Some(&start), Some(&end)) = (starts.first(), ends.first()) else {
            return Err(markers_broken());
        };
        if starts.len() != 1 || ends.len() != 1 || end < start {
            return Err(markers_broken());
        }

        let mut out = contents.get(..start).unwrap_or_default().to_vec();
        out.extend(section);
        out.extend(contents.get(end + GLOSSARY_END.len()..).unwrap_or_default());

        Ok(out)
    }
}

fn markers_broken() -> CodedError {
    CodedError::new(
        "JOURNAL_WRITE_FAILED: The Molly glossary section markers are incomplete or repeated. Repair the markers before exporting.",
    )
}

/// The positions of every non-overlapping occurrence, as `substr_count` counts them.
fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut position = 0;
    while position + needle.len() <= haystack.len() {
        if haystack.get(position..position + needle.len()) == Some(needle) {
            found.push(position);
            position += needle.len();
        } else {
            position += 1;
        }
    }

    found
}

/// `foreach ($probe['metrics'] ?? [] as $metric => $value)`: the key as `(string) $metric`.
fn metric_entries(value: Option<&Value>) -> Result<Vec<(String, &Value)>, CodedError> {
    Ok(match value {
        Some(Value::Object(map)) => map.iter().map(|(key, item)| (key.clone(), item)).collect(),
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| (index.to_string(), item))
            .collect(),
        other => {
            members_strict(other)?;
            Vec::new()
        }
    })
}
