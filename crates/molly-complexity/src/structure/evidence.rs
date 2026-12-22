//! `StructureEvidence.php`: Tarpit check F as measurement, for the files one task may change,
//! before and after the change. It measures only the bytes it is given and never calls a
//! model. A threshold crossing is a candidate for review, never a finding, and nothing is
//! combined into a score. Unknown is never reported as clean.

use std::collections::BTreeMap;
use std::time::Instant;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::duplicates::MAX_OCCURRENCES;
use super::json::php_encode;
use super::observations::{self, Sides};
use super::php::{self, Measure, Measured};

pub const SCHEMA_VERSION: i64 = 1;
pub const KEY: &str = "tarpit_f";
pub const ANALYZER_VERSION: &str = "1";
pub const MAX_FILES: usize = 256;
pub const MAX_PHP_BYTES: usize = 512 * 1024;
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

/// What the Rust port reports as `analyzer.php`. PHP reports `PHP_VERSION`; Rust reads PHP
/// with its own lexer, which follows the PHP 8.5 scanner.
pub const PHP_GRAMMAR: &str = "8.5 (molly-complexity lexer)";

pub struct Rule {
    pub id: &'static str,
    pub version: &'static str,
    pub unit: &'static str,
    pub threshold: i64,
    pub method: &'static str,
    pub evidence: &'static str,
}

pub static RULES: [Rule; 4] = [
    Rule {
        id: "tarpit.f.file_length",
        version: "1",
        unit: "physical_lines",
        threshold: 400,
        method: "line_terminators",
        evidence: "exact",
    },
    Rule {
        id: "tarpit.f.function_length",
        version: "1",
        unit: "physical_lines",
        threshold: 40,
        method: "php_token_span",
        evidence: "exact",
    },
    Rule {
        id: "tarpit.f.nesting_depth",
        version: "1",
        unit: "levels",
        threshold: 3,
        method: "php_statement_walk",
        evidence: "exact",
    },
    Rule {
        id: "tarpit.f.duplicate_block",
        version: "1",
        unit: "code_lines",
        threshold: 5,
        method: "normalized_token_lines",
        evidence: "candidate",
    },
];

const CHANGES: [&str; 6] = [
    "introduced",
    "worsened",
    "preexisting",
    "improved",
    "resolved",
    "unknown",
];

const CAVEATS: [&str; 4] = [
    "A threshold crossing is a candidate for review, not a design verdict and not a blocking finding.",
    "Duplicate blocks are exact copies after whitespace and comments are removed. Renamed copies are not found, and a match is not proof of semantic equivalence.",
    "Files PHP cannot parse, files that are not PHP, and files over the size limits are unknown for the rules they could not be measured by, never clean.",
    "PHP sources are read by the PHP version running Molly; syntax newer than that version is reported as malformed.",
];

const HAND_VERIFY: &str = "php -r 'foreach (PhpToken::tokenize(file_get_contents($argv[1]), TOKEN_PARSE) as $t) if (! $t->isIgnorable()) echo $t->line, \" \", $t->getTokenName(), PHP_EOL;' app/Example.php";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideStatus {
    Absent,
    Measured,
    Malformed,
    Unsupported,
    NotRun,
}

impl SideStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SideStatus::Absent => "absent",
            SideStatus::Measured => "measured",
            SideStatus::Malformed => "malformed",
            SideStatus::Unsupported => "unsupported",
            SideStatus::NotRun => "not_run",
        }
    }
}

/// One file on one side of the change.
#[derive(Clone, Debug)]
pub struct Side {
    pub status: SideStatus,
    pub digest: Option<String>,
    pub physical_lines: Option<usize>,
    pub measured: Option<Measured>,
    /// The fields `summary()` keeps, in the order PHP builds the side array.
    summary: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeStatus {
    Ok,
    Skipped,
    Error,
}

impl ProbeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ProbeStatus::Ok => "ok",
            ProbeStatus::Skipped => "skipped",
            ProbeStatus::Error => "error",
        }
    }
}

/// The Clever `ProbeResult` shape, key `tarpit_f`.
#[derive(Clone, Debug)]
pub struct ProbeResult {
    pub status: ProbeStatus,
    pub skip_reason: Option<String>,
    pub metrics: Option<Value>,
    pub headline: Option<String>,
    pub warnings: Vec<String>,
    pub duration_ms: u64,
}

impl ProbeResult {
    /// `ProbeResult::toArray()`.
    pub fn to_value(&self) -> Value {
        json!({
            "key": KEY,
            "name": "Tarpit F structure",
            "prints": "File length, function length, executable nesting and duplicate blocks for the files a task may change, before and after the change, against the Tarpit F thresholds.",
            "status": self.status.as_str(),
            "skip_reason": self.skip_reason,
            "metrics": self.metrics,
            "headline": self.headline,
            "hand_verify": HAND_VERIFY,
            "pairs_with": "Tarpit check F: Volume",
            "caveats": CAVEATS,
            "notes": ["Logical lines come from PHP tokens, so they can differ from the cloc-compatible line counts of the owned-diff probe, which reads attributes as comments."],
            "warnings": self.warnings,
            "duration_ms": self.duration_ms,
        })
    }

    /// The pretty JSON `StructureEvidence::write()` stores, with its trailing newline.
    pub fn to_json(&self) -> String {
        php_encode(&self.to_value(), true) + "\n"
    }
}

/// Bytes of each in-scope path; `None` when the file is absent on that side.
pub type Snapshot = BTreeMap<String, Option<Vec<u8>>>;

/// Every path in scope, sorted by bytes.
pub fn paths(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut paths: Vec<String> = before.keys().chain(after.keys()).cloned().collect();
    paths.sort();
    paths.dedup();
    paths
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn digest_of(snapshot: &Snapshot, path: &str) -> Value {
    match snapshot.get(path) {
        Some(Some(bytes)) => json!(sha256(bytes)),
        _ => Value::Null,
    }
}

/// SHA-256 of every path with the SHA-256 of its bytes before and after.
pub fn scope_digest(before: &Snapshot, after: &Snapshot) -> String {
    let rows: Vec<Value> = paths(before, after)
        .iter()
        .map(|path| json!([path, digest_of(before, path), digest_of(after, path)]))
        .collect();
    sha256(php_encode(&Value::Array(rows), false).as_bytes())
}

/// `StructureEvidence::compare()`.
pub fn compare(before: &Snapshot, after: &Snapshot) -> ProbeResult {
    let started = Instant::now();
    let mut result = evidence(before, after);
    result.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    result
}

fn evidence(before: &Snapshot, after: &Snapshot) -> ProbeResult {
    let paths = paths(before, after);
    if paths.is_empty() {
        return ProbeResult {
            status: ProbeStatus::Skipped,
            skip_reason: Some("no_files_in_scope".to_owned()),
            metrics: None,
            headline: None,
            warnings: Vec::new(),
            duration_ms: 0,
        };
    }

    let mut sides: Sides = (BTreeMap::new(), BTreeMap::new());
    for (position, path) in paths.iter().enumerate() {
        let bytes = |snapshot: &Snapshot| snapshot.get(path).cloned().flatten();
        sides
            .0
            .insert(path.clone(), side(path, bytes(before).as_deref(), position));
        sides
            .1
            .insert(path.clone(), side(path, bytes(after).as_deref(), position));
    }

    let (observations, truncated) = observations::all(&sides);
    let rules = rules(&sides);
    let coverage = coverage(&rules);
    let files: Vec<Value> = paths
        .iter()
        .map(|path| {
            json!({
                "path": path,
                "before": Value::Object(sides.0[path].summary.clone()),
                "after": Value::Object(sides.1[path].summary.clone()),
            })
        })
        .collect();
    let metrics = json!({
        "schema_version": SCHEMA_VERSION,
        "analyzer": {"name": "molly-structure", "version": ANALYZER_VERSION, "php": PHP_GRAMMAR},
        "scope_digest": scope_digest(before, after),
        "coverage": coverage,
        "rules": rules,
        "files": files,
        "observations": observations,
    });
    let headline = headline(&metrics);

    ProbeResult {
        status: ProbeStatus::Ok,
        skip_reason: None,
        metrics: Some(metrics),
        headline: Some(headline),
        warnings: warnings(&sides, truncated),
        duration_ms: 0,
    }
}

fn is_php(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.ends_with(".php") && !path.ends_with(".blade.php")
}

fn side(path: &str, bytes: Option<&[u8]>, position: usize) -> Side {
    let mut summary = Map::new();
    let Some(bytes) = bytes else {
        summary.insert("status".into(), json!("absent"));
        return Side {
            status: SideStatus::Absent,
            digest: None,
            physical_lines: None,
            measured: None,
            summary,
        };
    };

    let digest = sha256(bytes);
    let mut status = SideStatus::NotRun;
    let mut physical_lines = None;
    let mut measured = None;
    let mut fields: Vec<(&str, Value)> = Vec::new();

    if position >= MAX_FILES {
        fields.push((
            "reason",
            json!(format!("More than {MAX_FILES} files are in scope.")),
        ));
    } else if bytes.len() > MAX_TEXT_BYTES {
        fields.push((
            "reason",
            json!(format!("Larger than {MAX_TEXT_BYTES} bytes.")),
        ));
    } else if bytes.contains(&0) {
        status = SideStatus::Unsupported;
        fields.push(("reason", json!("Binary content.")));
    } else if !is_php(path) {
        status = SideStatus::Unsupported;
        let lines = php::physical_lines(bytes);
        physical_lines = Some(lines);
        fields.push(("reason", json!("Not a PHP source file.")));
        fields.push(("physical_lines", json!(lines)));
    } else if bytes.len() > MAX_PHP_BYTES {
        let lines = php::physical_lines(bytes);
        physical_lines = Some(lines);
        fields.push((
            "reason",
            json!(format!("PHP source larger than {MAX_PHP_BYTES} bytes.")),
        ));
        fields.push(("physical_lines", json!(lines)));
    } else {
        match php::measure(bytes) {
            Measure::Measured(measure) => {
                status = SideStatus::Measured;
                physical_lines = Some(measure.physical_lines);
                fields.push(("physical_lines", json!(measure.physical_lines)));
                fields.push(("logical_lines", json!(measure.logical_lines)));
                fields.push(("gaps", json!(measure.gaps)));
                measured = Some(measure);
            }
            Measure::Malformed {
                physical_lines: lines,
                reason,
            } => {
                status = SideStatus::Malformed;
                physical_lines = Some(lines);
                fields.push(("physical_lines", json!(lines)));
                fields.push(("reason", json!(reason)));
            }
            Measure::Unsupported {
                physical_lines: lines,
                reason,
            } => {
                status = SideStatus::Unsupported;
                physical_lines = Some(lines);
                fields.push(("physical_lines", json!(lines)));
                fields.push(("reason", json!(reason)));
            }
        }
    }

    summary.insert("status".into(), json!(status.as_str()));
    summary.insert("digest".into(), json!(digest));
    for (key, value) in fields {
        summary.insert(key.into(), value);
    }

    Side {
        status,
        digest: Some(digest),
        physical_lines,
        measured,
        summary,
    }
}

fn rules(sides: &Sides) -> Vec<Value> {
    RULES
        .iter()
        .map(|rule| {
            let unknown = observations::unknown_paths(rule.id, sides);
            let coverage = if unknown.is_empty() {
                "complete"
            } else if unknown.len() == sides.1.len() {
                "none"
            } else {
                "partial"
            };
            json!({
                "id": rule.id,
                "version": rule.version,
                "unit": rule.unit,
                "threshold": {"operator": ">", "value": rule.threshold},
                "method": rule.method,
                "evidence": rule.evidence,
                "coverage": coverage,
                "unknown_paths": unknown,
            })
        })
        .collect()
}

fn coverage(rules: &[Value]) -> &'static str {
    let first = rules[0]["coverage"].as_str().unwrap_or_default();
    if rules.iter().all(|rule| rule["coverage"] == first) {
        match first {
            "complete" => "complete",
            "none" => "none",
            _ => "partial",
        }
    } else {
        "partial"
    }
}

fn headline(metrics: &Value) -> String {
    let observations = metrics["observations"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let files = metrics["files"].as_array().map_or(0, Vec::len);
    let coverage = metrics["coverage"].as_str().unwrap_or_default();
    let noun = if files == 1 { "file" } else { "files" };
    if observations.is_empty() {
        let scope = if coverage == "complete" {
            format!("the {files} {noun} in scope")
        } else {
            "the files that could be measured".to_owned()
        };
        return format!("No Tarpit F threshold crossed in {scope}. Coverage: {coverage}.");
    }

    let parts: Vec<String> = CHANGES
        .iter()
        .filter_map(|change| {
            let count = observations
                .iter()
                .filter(|observation| observation["change"] == *change)
                .count();
            (count > 0).then(|| format!("{count} {change}"))
        })
        .collect();
    let count = observations.len();

    format!(
        "{count} Tarpit F {} in {files} {noun} in scope: {}. Coverage: {coverage}.",
        if count == 1 {
            "candidate"
        } else {
            "candidates"
        },
        parts.join(", ")
    )
}

fn warnings(sides: &Sides, truncated: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    for (when, files) in [("before", &sides.0), ("after", &sides.1)] {
        for (path, side) in files {
            if let Some(measured) = &side.measured {
                for warning in &measured.warnings {
                    warnings.push(format!("{path} ({when}): {warning}"));
                }
            }
        }
    }
    if truncated {
        warnings.push(format!(
            "Some repeated runs appear in more than {MAX_OCCURRENCES} places; only the first were compared."
        ));
    }
    warnings
}
