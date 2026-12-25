//! The read-only ports of three PHP tools: `molly_knowledge`, `molly_plan` and `molly_verify`
//! (MME-9516).
//!
//! Merry reads plans, knowledge and Bloom M04 acceptance evidence through these. Every tool here
//! only reads. Nothing starts a run, writes a file, records a decision or changes state:
//!
//! - `molly_knowledge` answers from a private copy of the knowledge store, like the engineering
//!   tools (see `engineering.rs`).
//! - `molly_plan` serves operation `show` from a private copy of the plans database.
//!   `create`, `answer` and `suggest` write a plan, and they are refused.
//! - `molly_verify` serves `latest` and `check_evidence`. `inspect_permissions` is not ported
//!   (see `VERIFY_NOT_PORTED_OPERATIONS`). `run`,
//!   `run_permissionless` and `retry_native_ui` run a verification and write evidence, and they
//!   are refused.
//!
//! A request is validated with the ported rules of the PHP tool first, so a bad argument gets the
//! same verdict as in PHP. Only then does a write operation get its refusal.

use std::path::{Path, PathBuf};

use molly_knowledge::graph_query::GraphQuery;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::engineering::{
    ServerConfig, ToolFailure, copy_database_read_only, copy_store_read_only, open_copy, quote,
    store_unavailable,
};
use crate::knowledge_input::validate_knowledge;
use crate::plan_input::validate_plan;
use crate::tool_descriptors::{descriptor, input_schema};
use crate::verify_input::validate_verify;

pub const TOOL_KNOWLEDGE: &str = "molly_knowledge";
pub const TOOL_PLAN: &str = "molly_plan";
pub const TOOL_VERIFY: &str = "molly_verify";

/// The tools this module serves. Each one only reads.
pub const READ_TOOLS: [&str; 3] = [TOOL_KNOWLEDGE, TOOL_PLAN, TOOL_VERIFY];

/// The `molly_plan` operation that reads.
pub const PLAN_READ_OPERATIONS: [&str; 1] = ["show"];
/// The `molly_verify` operations that read.
pub const VERIFY_READ_OPERATIONS: [&str; 2] = ["latest", "check_evidence"];
/// A `molly_verify` operation that only reads in PHP but is not ported: it needs the M04 check
/// catalog and the permission history, which Rust does not have. It is refused by name.
pub const VERIFY_NOT_PORTED_OPERATIONS: [&str; 1] = ["inspect_permissions"];

/// The `molly_plan` operations that write, which this server refuses.
pub const PLAN_WRITE_OPERATIONS: [&str; 3] = ["create", "answer", "suggest"];
/// The `molly_verify` operations that run a verification and write evidence, which this server
/// refuses.
pub const VERIFY_WRITE_OPERATIONS: [&str; 3] = ["run", "run_permissionless", "retry_native_ui"];

/// Where the read tools find their data. Tool arguments cannot change any of it.
#[derive(Debug, Clone)]
pub struct ReadToolsConfig {
    /// The Laravel project: `composer.lock`, `.molly/graphs/manifest.json` and the Git checkout
    /// that `molly_knowledge` reports freshness against.
    pub project: PathBuf,
    /// The SQLite database that holds the `molly_plans` table. `molly_plan` needs it.
    pub plans_db: Option<PathBuf>,
    /// The directory `molly_verify` reads evidence from. A relative `evidence` argument is read
    /// under it, and an absolute one must lie inside it.
    pub evidence_root: PathBuf,
}

impl ReadToolsConfig {
    pub fn new(project: impl Into<PathBuf>) -> Self {
        let project = project.into();
        Self {
            evidence_root: project.join("storage/molly/acceptance"),
            project,
            plans_db: None,
        }
    }
}

const HINTS: &str = "This server is read-only";

/// What `tools/list` advertises for the read tools: the PHP name, description and input schema,
/// with annotations that say what this server does (it only reads).
pub fn tool_list() -> Value {
    let mut tools = Vec::new();
    for (key, name) in [
        ("knowledge", TOOL_KNOWLEDGE),
        ("plan", TOOL_PLAN),
        ("verify", TOOL_VERIFY),
    ] {
        let Some(tool) = descriptor(key) else {
            continue;
        };
        let schema: Value = input_schema(key)
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(Value::Null);
        let description = match name {
            TOOL_PLAN => format!(
                "{} {HINTS}: only operation show is served; create, answer and suggest are refused.",
                tool.description
            ),
            TOOL_VERIFY => format!(
                "{} {HINTS}: only operations latest and check_evidence are served; inspect_permissions is not ported yet, and run, run_permissionless and retry_native_ui are refused.",
                tool.description
            ),
            _ => tool.description.to_owned(),
        };
        tools.push(json!({
            "name": name,
            "title": title(name),
            "description": description,
            "inputSchema": schema,
            "annotations": {
                "title": title(name),
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false,
            },
        }));
    }
    Value::Array(tools)
}

fn title(name: &str) -> &'static str {
    match name {
        TOOL_KNOWLEDGE => "Molly Knowledge",
        TOOL_PLAN => "Molly Plan",
        _ => "Molly Verify",
    }
}

fn invalid(message: impl Into<String>) -> ToolFailure {
    ToolFailure::new("INVALID_ARGUMENTS", message)
}

fn refused(tool: &str, operation: &str, what: &str, served: &[&str]) -> ToolFailure {
    ToolFailure::new(
        "TOOL_NOT_ALLOWED",
        format!(
            "{tool} operation {} {what}, and this server is read-only. It serves only: {}.",
            quote(operation),
            served.join(", ")
        ),
    )
}

/// A PHP exception message of the form `CODE: text` as a failure with that code.
fn from_php_message(message: String) -> ToolFailure {
    let code = message
        .split_once(": ")
        .map(|(code, _)| code)
        .filter(|code| {
            !code.is_empty()
                && code
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        });
    match code {
        Some(code) => ToolFailure::new(code.to_owned(), message.clone()),
        None => ToolFailure::new("KNOWLEDGE_FAILED", message),
    }
}

/// Runs one read tool.
pub fn call_read_tool(
    config: &ServerConfig,
    tools: &ReadToolsConfig,
    name: &str,
    arguments: Value,
) -> Result<Value, ToolFailure> {
    let arguments = match arguments {
        Value::Null => json!({}),
        other => other,
    };
    if !arguments.is_object() {
        return Err(invalid("Tool arguments must be a JSON object."));
    }
    let validate = match name {
        TOOL_KNOWLEDGE => validate_knowledge,
        TOOL_PLAN => validate_plan,
        TOOL_VERIFY => validate_verify,
        _ => {
            return Err(ToolFailure::new(
                "TOOL_NOT_ALLOWED",
                format!("Tool {} is not a read tool.", quote(name)),
            ));
        }
    };
    validate(&arguments)
        .map_err(|failures| invalid(format!("Invalid arguments: {}.", failures.join(", "))))?;
    let operation = arguments.get("operation").and_then(Value::as_str);
    match name {
        TOOL_KNOWLEDGE => knowledge(config, tools, &arguments),
        TOOL_PLAN => match operation {
            Some("show") => plan_show(tools, &arguments),
            Some(other) => Err(refused(
                TOOL_PLAN,
                other,
                "writes a plan",
                &PLAN_READ_OPERATIONS,
            )),
            None => Err(invalid("molly_plan needs an operation.")),
        },
        _ => match operation {
            Some("latest") => verify_latest(tools, &arguments),
            Some("check_evidence") => verify_check_evidence(tools, &arguments),
            Some("inspect_permissions") => Err(ToolFailure::new(
                "OPERATION_NOT_PORTED",
                "OPERATION_NOT_PORTED: molly_verify operation \"inspect_permissions\" is not ported to Rust yet. PHP's report needs the M04 check catalog (checks_affected, checks_permission_not_observed, checks_unaffected) and the permission history, which molly-mcp does not have. Served: latest, check_evidence.",
            )),
            Some(other) => Err(refused(
                TOOL_VERIFY,
                other,
                "runs a verification and writes evidence",
                &VERIFY_READ_OPERATIONS,
            )),
            None => Err(invalid("molly_verify needs an operation.")),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// PHP values
// ---------------------------------------------------------------------------------------------

/// What PHP does to a decoded document: `json_decode($text, true)` turns an empty JSON object
/// into an empty array, so it encodes again as `[]`.
fn php_value(value: Value) -> Value {
    match value {
        Value::Object(map) if map.is_empty() => Value::Array(Vec::new()),
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, php_value(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(php_value).collect()),
        other => other,
    }
}

/// `(int) $value` for a value that passed the `integer` rule.
fn php_int(value: &Value) -> i64 {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float as i64))
            .unwrap_or(0),
        Value::String(text) => text.trim().parse().unwrap_or(0),
        Value::Bool(true) => 1,
        _ => 0,
    }
}

/// The commit `HEAD` names in `project`, through the verifier's hardened git
/// (`molly_verify::git`): no settings of the person or the computer, no hooks, no replace
/// objects, and no `GIT_*` variable of the caller, so `GIT_DIR` cannot point it at another
/// repository. `None` when there is none.
#[must_use]
pub fn git_head(project: &Path) -> Option<String> {
    if !project.is_dir() {
        return None;
    }
    let output = molly_verify::git(project, &["rev-parse", "--verify", "--quiet", "HEAD"]).ok()?;
    let head = output.trim().to_lowercase();
    (head.len() == 40
        && head
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then_some(head)
}

// ---------------------------------------------------------------------------------------------
// molly_knowledge
// ---------------------------------------------------------------------------------------------

/// `Retrieved YYYY-MM-DD.` in the bundled tarpit notes.
fn tarpit_version(content: &str) -> Option<String> {
    let at = content.find("Retrieved ")?;
    let rest = &content[at + "Retrieved ".len()..];
    let date: String = rest.chars().take(10).collect();
    let bytes = date.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
        && rest[10..].starts_with('.');
    shaped.then(|| format!("notes-{date}"))
}

/// The structured answer of `GraphManifest::freshness` for the project, as
/// `CheckGraphFreshness::handle` returns it.
fn freshness(project: &Path, unit: &str) -> Value {
    let invalid = |message: &str| {
        json!({
            "status": "invalid",
            "stale": null,
            "reasons": [],
            "units": [],
            "error": message,
            "fix": "php artisan molly:graphs-bootstrap",
        })
    };
    let manifest_path = project.join(".molly/graphs/manifest.json");
    let manifest: Value = if manifest_path.is_file() {
        let Ok(text) = std::fs::read_to_string(&manifest_path) else {
            return invalid("KNOWLEDGE_MANIFEST_INVALID: Molly could not read the graph manifest.");
        };
        match serde_json::from_str::<Value>(&text) {
            Err(_) => {
                return invalid(
                    "KNOWLEDGE_MANIFEST_INVALID: The graph manifest is not valid JSON.",
                );
            }
            Ok(value) if !(value.is_object() || value.is_array()) => {
                return invalid(
                    "KNOWLEDGE_MANIFEST_INVALID: The graph manifest must be a JSON object.",
                );
            }
            Ok(value) => {
                let Some(version) = value.get("schema_version") else {
                    return invalid(
                        "KNOWLEDGE_MANIFEST_INVALID: The graph manifest is missing schema_version.",
                    );
                };
                let integer = version.is_i64()
                    || version.as_str().is_some_and(|text| {
                        !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
                    });
                if !integer {
                    return invalid(
                        "KNOWLEDGE_MANIFEST_INVALID: schema_version must be an integer.",
                    );
                }
                value
            }
        }
    } else {
        json!({ "units": [] })
    };
    let lock = std::fs::read_to_string(project.join("composer.lock"))
        .ok()
        .and_then(|text| molly_knowledge::composer_lock::summarize(&text).ok());
    let (lock_hash, packages) = match &lock {
        Some(summary) => (
            Some(summary.lock_hash.clone()),
            Value::Object(
                summary
                    .packages
                    .iter()
                    .map(|(name, version)| (name.clone(), Value::String(version.clone())))
                    .collect(),
            ),
        ),
        None => (None, json!({})),
    };
    let revision = git_head(project).unwrap_or_else(|| "no-git".to_owned());
    molly_knowledge::manifest_freshness::freshness(
        &manifest,
        &revision,
        lock_hash.as_deref(),
        &packages,
        Some(&[unit]),
    )
}

fn knowledge(
    config: &ServerConfig,
    tools: &ReadToolsConfig,
    arguments: &Value,
) -> Result<Value, ToolFailure> {
    let concept = arguments["concept"].as_str().unwrap_or_default();
    let namespace = arguments
        .get("namespace")
        .and_then(Value::as_str)
        .filter(|namespace| !namespace.is_empty())
        .unwrap_or("laravel");
    let requested = arguments.get("version").and_then(Value::as_str);
    let depth = arguments.get("depth").map_or(2, php_int);
    let limit = arguments.get("limit").map_or(20, php_int);
    let relations: Vec<String> = match arguments.get("relations") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        Some(Value::Object(map)) => map
            .values()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };

    let version = match namespace {
        "laravel" => {
            let lock = std::fs::read_to_string(tools.project.join("composer.lock"))
                .ok()
                .and_then(|text| molly_knowledge::composer_lock::summarize(&text).ok());
            let installed = lock.as_ref().and_then(|summary| {
                summary
                    .package_version("laravel/framework")
                    .or_else(|| summary.package_version("illuminate/support"))
            });
            let installed = molly_knowledge::laravel_version::known_major(installed)
                .map_err(from_php_message)?;
            molly_knowledge::laravel_version::check_requested(&installed, requested)
                .map_err(from_php_message)?
        }
        "nativephp" => match requested {
            None | Some("") => {
                return Err(from_php_message(
                    "KNOWLEDGE_VERSION_REQUIRED: NativePHP queries need desktop-2 or mobile-4."
                        .to_owned(),
                ));
            }
            Some(version @ ("desktop-2" | "mobile-4")) => version.to_owned(),
            Some(_) => {
                return Err(from_php_message(
                    "KNOWLEDGE_VERSION_INVALID: NativePHP versions are desktop-2 and mobile-4."
                        .to_owned(),
                ));
            }
        },
        _ => {
            let notes = bundled_source("mary-tarpit").map_err(from_php_message)?;
            let version = tarpit_version(notes.1).ok_or_else(|| {
                from_php_message(
                    "KNOWLEDGE_DOC_INVALID: The tarpit notes need a retrieval date.".to_owned(),
                )
            })?;
            match requested {
                Some(given) if !given.is_empty() && given != version => {
                    return Err(from_php_message(format!(
                        "KNOWLEDGE_VERSION_MISMATCH: Tarpit notes {version} are bundled, not {given}."
                    )));
                }
                _ => version,
            }
        }
    };

    let unit = match namespace {
        "laravel" => Some("laravel:laravel/framework"),
        "nativephp" if version == "mobile-4" => Some("nativephp:nativephp/mobile"),
        "nativephp" => Some("nativephp:nativephp/desktop"),
        _ => None,
    };
    let freshness = unit.map(|unit| freshness(&tools.project, unit));
    if let Some(freshness) = &freshness
        && freshness["reasons"]
            .as_array()
            .is_some_and(|reasons| reasons.iter().any(|reason| reason == "version_changed"))
    {
        let recorded = &freshness["units"][0];
        return Err(from_php_message(format!(
            "GRAPH_STALE: The {namespace} graph was built for {}, but composer.lock now has {}. Run {} to rebuild it.",
            recorded["recorded"]["exact_version"]
                .as_str()
                .unwrap_or("an unrecorded version"),
            recorded["current_version"]
                .as_str()
                .unwrap_or("no entry for the package"),
            freshness["fix"].as_str().unwrap_or_default(),
        )));
    }

    let relation_refs: Vec<&str> = relations.iter().map(String::as_str).collect();
    let query = GraphQuery::new(namespace, &version, concept, depth, limit, &relation_refs)
        .map_err(from_php_message)?;
    let copy = copy_store_read_only(&config.store)?;
    let store = open_copy(&copy)?;
    let result = store.query(&query).map_err(|error| {
        store_unavailable(format!("Knowledge store read failed: {}", error.message))
    })?;
    let mut document = php_value(result.to_value());
    if let (Some(freshness), Some(map)) = (freshness, document.as_object_mut()) {
        map.insert("freshness".to_owned(), php_value(freshness));
    }
    Ok(document)
}

// ---------------------------------------------------------------------------------------------
// molly_plan
// ---------------------------------------------------------------------------------------------

const GUIDE: &str = include_str!("../../../resources/planning/guide.json");

/// The bundled planning sources, by their `path` in `guide.json`.
const SOURCES: [(&str, &str); 10] = [
    (
        "sources/laravel-container.md",
        include_str!("../../../resources/planning/sources/laravel-container.md"),
    ),
    (
        "sources/laravel-eloquent.md",
        include_str!("../../../resources/planning/sources/laravel-eloquent.md"),
    ),
    (
        "sources/laravel-events.md",
        include_str!("../../../resources/planning/sources/laravel-events.md"),
    ),
    (
        "sources/laravel-queues.md",
        include_str!("../../../resources/planning/sources/laravel-queues.md"),
    ),
    (
        "sources/laravel-routing.md",
        include_str!("../../../resources/planning/sources/laravel-routing.md"),
    ),
    (
        "sources/laravel-testing.md",
        include_str!("../../../resources/planning/sources/laravel-testing.md"),
    ),
    (
        "sources/laravel-validation.md",
        include_str!("../../../resources/planning/sources/laravel-validation.md"),
    ),
    (
        "sources/mary-tarpit.md",
        include_str!("../../../resources/planning/sources/mary-tarpit.md"),
    ),
    (
        "sources/nativephp-desktop.md",
        include_str!("../../../resources/planning/sources/nativephp-desktop.md"),
    ),
    (
        "sources/nativephp-mobile.md",
        include_str!("../../../resources/planning/sources/nativephp-mobile.md"),
    ),
];

/// The bundled paths, so a test can check that none is missing from `SOURCES`.
pub fn bundled_source_paths() -> Vec<&'static str> {
    SOURCES.iter().map(|(path, _)| *path).collect()
}

fn guide() -> Value {
    serde_json::from_str(GUIDE).unwrap_or(Value::Null)
}

/// `PlanningGuide::source`: the source entry and its content, checked against its digest.
/// Returns the entry (key order as in `guide.json`) and the content.
fn bundled_source(id: &str) -> Result<(Map<String, Value>, &'static str), String> {
    let guide = guide();
    let entry = guide["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|source| source["id"] == id)
        .and_then(Value::as_object)
        .cloned();
    let Some(entry) = entry else {
        return Err("GUIDE_SOURCE_NOT_FOUND: Choose a source from the bundled graph.".to_owned());
    };
    let path = entry
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let Some((_, content)) = SOURCES.iter().find(|(known, _)| *known == path) else {
        return Err("GUIDE_SOURCE_INVALID: The bundled source path is invalid.".to_owned());
    };
    if let Some(expected) = entry.get("sha256").and_then(Value::as_str) {
        let actual = format!("{:x}", Sha256::digest(content.as_bytes()));
        if actual != expected {
            return Err(
                "GUIDE_SOURCE_CHANGED: The bundled source does not match its recorded digest."
                    .to_owned(),
            );
        }
    }
    Ok((entry, content))
}

fn source_with_content(id: &str) -> Result<Value, String> {
    let (mut entry, content) = bundled_source(id)?;
    entry.insert("content".to_owned(), Value::String(content.to_owned()));
    Ok(Value::Object(entry))
}

fn answered<'a>(answers: &'a Map<String, Value>, id: &str) -> Option<&'a Value> {
    answers.get(id).filter(|value| !value.is_null())
}

/// `PlanningGuide::nextStep`.
fn next_step(answers: &Map<String, Value>) -> Option<Value> {
    guide()["steps"]
        .as_array()?
        .iter()
        .find(|step| {
            step["id"]
                .as_str()
                .is_none_or(|id| answered(answers, id).is_none())
        })
        .cloned()
}

fn letter_or_number(ch: char) -> bool {
    ch.is_alphanumeric()
}

/// `preg_match('/(?<![\p{L}\p{N}])topic(?![\p{L}\p{N}])/u', $text)` for a lowercase topic.
fn mentions(text: &str, topic: &str) -> bool {
    if topic.is_empty() {
        return true;
    }
    text.match_indices(topic).any(|(at, found)| {
        let before = text[..at].chars().next_back();
        let after = text[at + found.len()..].chars().next();
        !before.is_some_and(letter_or_number) && !after.is_some_and(letter_or_number)
    })
}

/// `PlanningGuide::sourcesFor`: up to five sources, best score first, with their content.
fn sources_for(description: &str, answers: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let mut words = vec![description.to_owned()];
    words.extend(answers.values().map(|value| match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(true) => "1".to_owned(),
        Value::Bool(false) => String::new(),
        Value::Number(number) => number.to_string(),
        _ => "Array".to_owned(),
    }));
    let text = words.join(" ").to_lowercase();
    let guide = guide();
    let step = next_step(answers);
    let mut references: Vec<String> = Vec::new();
    for reviewed in guide["steps"].as_array().into_iter().flatten() {
        let id = reviewed["id"].as_str().unwrap_or_default();
        let is_next = step.as_ref().is_some_and(|step| step["id"] == id);
        if answered(answers, id).is_some() || is_next {
            references.extend(
                reviewed["source_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|id| id.as_str().map(str::to_owned)),
            );
        }
    }
    let mut selected: Vec<(i64, String)> = Vec::new();
    for source in guide["sources"].as_array().into_iter().flatten() {
        let id = source["id"].as_str().unwrap_or_default();
        let mut score = i64::from(references.iter().any(|reference| reference == id));
        if score > 0 && id == "mary-tarpit" {
            score += 100;
        }
        for topic in source["topics"].as_array().into_iter().flatten() {
            if topic
                .as_str()
                .is_some_and(|topic| mentions(&text, &topic.to_lowercase()))
            {
                score += 2;
            }
        }
        if score > 0 {
            selected.push((score, id.to_owned()));
        }
    }
    selected.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    selected
        .into_iter()
        .take(5)
        .map(|(_, id)| source_with_content(&id))
        .collect()
}

/// Eloquent serializes a timestamp as `Y-m-d\TH:i:s.u\Z`; SQLite holds `Y-m-d H:i:s`.
fn iso_timestamp(stored: &str) -> Value {
    let bytes = stored.as_bytes();
    let shaped = bytes.len() == 19
        && bytes[10] == b' '
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            10 => true,
            13 | 16 => *b == b':',
            _ => b.is_ascii_digit(),
        });
    if shaped {
        Value::String(format!("{}T{}.000000Z", &stored[..10], &stored[11..]))
    } else {
        Value::String(stored.to_owned())
    }
}

fn plan_not_found() -> ToolFailure {
    ToolFailure::new(
        "PLAN_NOT_FOUND",
        "PLAN_NOT_FOUND: Molly could not find that plan.",
    )
}

/// `Plan::find($id)->toArray()`.
fn read_plan(tools: &ReadToolsConfig, id: &str) -> Result<Map<String, Value>, ToolFailure> {
    let Some(database) = &tools.plans_db else {
        return Err(store_unavailable(
            "No plans database is configured. Start molly-mcp with --plans-db <path>.",
        ));
    };
    let copy = copy_database_read_only(database, "plans database")?;
    let connection = rusqlite::Connection::open_with_flags(
        &copy.db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| store_unavailable(format!("The plans database cannot be opened: {error}")))?;
    let unavailable = |error: rusqlite::Error| {
        store_unavailable(format!("The plans database cannot be read: {error}"))
    };
    let mut statement = connection
        .prepare("SELECT * FROM molly_plans WHERE id = ?1 LIMIT 1")
        .map_err(unavailable)?;
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let mut rows = statement.query([id]).map_err(unavailable)?;
    let Some(row) = rows.next().map_err(unavailable)? else {
        return Err(plan_not_found());
    };
    let mut plan = Map::new();
    for (index, column) in columns.iter().enumerate() {
        let cell = row.get_ref(index).map_err(unavailable)?;
        let raw = match cell {
            rusqlite::types::ValueRef::Null => Value::Null,
            rusqlite::types::ValueRef::Integer(int) => json!(int),
            rusqlite::types::ValueRef::Real(float) => json!(float),
            rusqlite::types::ValueRef::Text(text) => {
                Value::String(String::from_utf8_lossy(text).into_owned())
            }
            rusqlite::types::ValueRef::Blob(_) => Value::Null,
        };
        let value = match (column.as_str(), &raw) {
            ("answers", Value::String(text)) => {
                php_value(serde_json::from_str(text).unwrap_or(Value::Array(Vec::new())))
            }
            ("suggestion", Value::String(text)) => {
                php_value(serde_json::from_str(text).unwrap_or(Value::Null))
            }
            ("created_at" | "updated_at", Value::String(text)) => iso_timestamp(text),
            _ => raw,
        };
        plan.insert(column.clone(), value);
    }
    Ok(plan)
}

fn plan_show(tools: &ReadToolsConfig, arguments: &Value) -> Result<Value, ToolFailure> {
    let id = arguments["id"].as_str().unwrap_or_default();
    let plan = read_plan(tools, id)?;
    let skip = plan.get("review_mode").and_then(Value::as_str) == Some("skip");
    let empty = Map::new();
    let answers = plan
        .get("answers")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let next = if skip { None } else { next_step(answers) };
    let description = plan
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let sources = sources_for(description, answers).map_err(from_php_message)?;
    Ok(json!({
        "plan": plan,
        "completed": skip || next.is_none(),
        "next_step": next,
        "sources": sources,
    }))
}

// ---------------------------------------------------------------------------------------------
// molly_verify
// ---------------------------------------------------------------------------------------------

/// The evidence directory for a request, and the canonical directory every read must stay
/// inside. No `evidence` argument means the configured root. A relative path is read against
/// `--project`; an absolute path is taken as is; either must lie inside the evidence root.
fn evidence_dir(
    tools: &ReadToolsConfig,
    arguments: &Value,
) -> Result<(PathBuf, PathBuf), ToolFailure> {
    let root = &tools.evidence_root;
    let boundary = root.canonicalize().unwrap_or_else(|_| root.clone());
    let given = arguments
        .get("evidence")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let Some(given) = given else {
        return Ok((root.clone(), boundary));
    };
    let path = Path::new(given);
    if path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(invalid(
            "The evidence path may not contain \"..\"; it must lie inside the server's evidence directory.",
        ));
    }
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        tools.project.join(path)
    };
    let inside = resolved.canonicalize().map_or_else(
        |_| resolved.starts_with(root),
        |real| real.starts_with(&boundary),
    );
    if !inside {
        return Err(invalid(
            "The evidence path must lie inside the server's evidence directory.",
        ));
    }
    // PHP's guard: an evidence path that is a file is not a directory.
    if resolved.is_file() {
        return Err(ToolFailure::new(
            "EVIDENCE_PATH_INVALID",
            "EVIDENCE_PATH_INVALID: Pass a directory for verification evidence.",
        ));
    }
    Ok((resolved, boundary))
}

/// Largest evidence document read, in bytes. A larger file is refused, not cut.
const MAX_DOCUMENT_BYTES: u64 = 1024 * 1024;

/// `EvidenceRecorder::read`: the decoded document, or `None` when the file is missing, is not
/// a JSON object or array, or resolves (through a link) outside `boundary`.
fn read_document(path: &Path, boundary: &Path) -> Result<Option<Value>, ToolFailure> {
    let Ok(real) = path.canonicalize() else {
        return Ok(None);
    };
    if !real.starts_with(boundary) {
        return Ok(None);
    }
    let Ok(meta) = std::fs::metadata(&real) else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_DOCUMENT_BYTES {
        return Err(ToolFailure::new(
            "EVIDENCE_TOO_LARGE",
            format!(
                "EVIDENCE_TOO_LARGE: The saved document is {} bytes; this server reads at most {MAX_DOCUMENT_BYTES}.",
                meta.len()
            ),
        ));
    }
    let Ok(bytes) = std::fs::read(&real) else {
        return Ok(None);
    };
    let value: Option<Value> = serde_json::from_slice(&bytes).ok();
    Ok(value
        .filter(|value| value.is_object() || value.is_array())
        .map(php_value))
}

/// A run id or check id becomes a path part, so it may hold only these characters.
fn path_part(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && text != "."
        && !text.contains("..")
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn not_found(code: &'static str, message: String) -> ToolFailure {
    ToolFailure::new(code, format!("{code}: {message}"))
}

/// `Response::error` for an evidence document PHP marks `exit_code` 4 with a `reason_code`.
fn refused_document(document: &Value) -> Option<ToolFailure> {
    if document["exit_code"] != 4 {
        return None;
    }
    let reason = document["reason_code"].as_str()?;
    let message = document["message"].as_str().unwrap_or_default();
    Some(ToolFailure::new(
        reason.to_owned(),
        format!("{reason}: {message}"),
    ))
}

fn latest_run(root: &Path, boundary: &Path) -> Result<Option<(String, Value)>, ToolFailure> {
    let Some(pointer) = read_document(&root.join("latest.json"), boundary)? else {
        return Ok(None);
    };
    let Some(run_id) = pointer["run_id"].as_str().filter(|id| path_part(id, 128)) else {
        return Ok(None);
    };
    let run = read_document(
        &root.join("runs").join(run_id).join("result.json"),
        boundary,
    )?;
    Ok(run.map(|run| (run_id.to_owned(), run)))
}

const NO_EVIDENCE: &str = "Molly has no saved verification evidence in that directory.";

fn verify_latest(tools: &ReadToolsConfig, arguments: &Value) -> Result<Value, ToolFailure> {
    let (root, boundary) = evidence_dir(tools, arguments)?;
    let Some((_, run)) = latest_run(&root, &boundary)? else {
        return Err(not_found("VERIFICATION_NOT_FOUND", NO_EVIDENCE.to_owned()));
    };
    match refused_document(&run) {
        Some(failure) => Err(failure),
        None => Ok(run),
    }
}

fn verify_check_evidence(tools: &ReadToolsConfig, arguments: &Value) -> Result<Value, ToolFailure> {
    let (root, boundary) = evidence_dir(tools, arguments)?;
    let check_id = arguments["check_id"].as_str().unwrap_or_default();
    if !path_part(check_id, 20) {
        return Err(invalid(
            "check_id may hold only letters, digits, dots, underscores and hyphens, for example M04.2.",
        ));
    }
    let Some((run_id, run)) = latest_run(&root, &boundary)? else {
        return Err(not_found("VERIFICATION_NOT_FOUND", NO_EVIDENCE.to_owned()));
    };
    // `latest` found a pointer and a result; a run that PHP marked invalid still has a run id.
    let _ = run;
    let directory = root
        .join("runs")
        .join(&run_id)
        .join("checks")
        .join(check_id);
    let attempt = match arguments.get("attempt").filter(|value| !value.is_null()) {
        Some(value) => php_int(value),
        None => highest_attempt(&directory, &boundary),
    };
    let record = if attempt >= 1 {
        read_document(
            &directory.join(format!("attempt-{attempt}.json")),
            &boundary,
        )?
    } else {
        None
    };
    match record {
        Some(record) => match refused_document(&record) {
            Some(failure) => Err(failure),
            None => Ok(record),
        },
        None => Err(not_found(
            "CHECK_EVIDENCE_NOT_FOUND",
            format!("Molly has no saved evidence for {check_id}."),
        )),
    }
}

/// The highest `attempt-N.json` in a directory, `0` when there is none.
fn highest_attempt(directory: &Path, boundary: &Path) -> i64 {
    if !directory
        .canonicalize()
        .is_ok_and(|real| real.starts_with(boundary))
    {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let digits = name.strip_prefix("attempt-")?.strip_suffix(".json")?;
            (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                .then(|| digits.parse::<i64>().ok())
                .flatten()
        })
        .max()
        .unwrap_or(0)
}
