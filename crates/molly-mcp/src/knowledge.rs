//! `molly_knowledge`, ported from `src/Mcp/MollyKnowledge.php` and
//! `src/Actions/QueryKnowledgeGraph.php`.

use std::path::Path;
use std::process::Command;

use molly_knowledge::composer_lock::summarize;
use molly_knowledge::graph_manifest::normalize;
use molly_knowledge::graph_query::GraphQuery;
use molly_knowledge::graph_result::GraphResult;
use molly_knowledge::laravel_version::{check_requested, known_major, major_from_version};
use molly_knowledge::manifest_freshness::freshness;
use molly_knowledge::store::KnowledgeStore;
use serde_json::{Value, json};

use crate::guide;
use crate::server::{MollyConfig, ToolOutcome};
use crate::validator::{Failures, Rule, Rules, validate};

const VERSION_PATTERN: &str = r"^(?:[0-9]+|desktop-2|mobile-4|notes-[0-9]{4}-[0-9]{2}-[0-9]{2})\z";
const RELATION_PATTERN: &str = r"^[a-z][a-z0-9_]{0,49}\z";

fn rules() -> Rules {
    vec![
        (
            "concept",
            vec![Rule::Required, Rule::String, Rule::Max(200)],
        ),
        (
            "namespace",
            vec![
                Rule::Sometimes,
                Rule::String,
                Rule::In(&["laravel", "nativephp", "tarpit"]),
            ],
        ),
        (
            "version",
            vec![Rule::Sometimes, Rule::String, Rule::Regex(VERSION_PATTERN)],
        ),
        (
            "depth",
            vec![Rule::Sometimes, Rule::Integer, Rule::Between(0, 3)],
        ),
        (
            "limit",
            vec![Rule::Sometimes, Rule::Integer, Rule::Between(1, 40)],
        ),
        (
            "relations",
            vec![Rule::Sometimes, Rule::Array, Rule::Max(20)],
        ),
        (
            "relations.*",
            vec![Rule::String, Rule::Regex(RELATION_PATTERN)],
        ),
    ]
}

/// Validates the way `MollyKnowledge::handle` does and returns Laravel's failures.
pub fn validate_input(input: &Value) -> Failures {
    validate(input, &rules())
}

/// PHP's coercion of a validated integer-like value to an `int` parameter.
fn coerce_int(value: &Value, default: i64) -> i64 {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float as i64))
            .unwrap_or(default),
        Value::String(text) => text.trim().parse().unwrap_or(default),
        Value::Bool(true) => 1,
        Value::Bool(false) => 0,
        _ => default,
    }
}

pub fn call(config: &MollyConfig, arguments: &Value) -> ToolOutcome {
    let failures = validate_input(arguments);
    if !failures.is_empty() {
        return ToolOutcome::Error(failures.joined());
    }
    let concept = arguments
        .get("concept")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let version = arguments.get("version").and_then(Value::as_str);
    let depth = arguments
        .get("depth")
        .map_or(2, |value| coerce_int(value, 2));
    let limit = arguments
        .get("limit")
        .map_or(20, |value| coerce_int(value, 20));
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
    let namespace = arguments
        .get("namespace")
        .and_then(Value::as_str)
        .unwrap_or("laravel");
    match query(
        config, concept, version, depth, limit, &relations, namespace,
    ) {
        Ok(value) => ToolOutcome::Structured(value),
        Err(message) => ToolOutcome::Error(message),
    }
}

/// `QueryKnowledgeGraph::handle`.
pub fn query(
    config: &MollyConfig,
    concept: &str,
    requested: Option<&str>,
    depth: i64,
    limit: i64,
    relations: &[String],
    namespace: &str,
) -> Result<Value, String> {
    let namespace = if namespace.is_empty() {
        "laravel"
    } else {
        namespace
    };
    let version = match namespace {
        "laravel" => laravel_version(&config.workspace, requested)?,
        "nativephp" => nativephp_version(requested)?,
        "tarpit" => tarpit_version(config, requested)?,
        _ => {
            return Err(
                "KNOWLEDGE_NAMESPACE_INVALID: Choose laravel, nativephp, or tarpit.".to_owned(),
            );
        }
    };
    let unit = match namespace {
        "laravel" => Some("laravel:laravel/framework"),
        "nativephp" if version == "mobile-4" => Some("nativephp:nativephp/mobile"),
        "nativephp" => Some("nativephp:nativephp/desktop"),
        _ => None,
    };
    let freshness = unit.map(|unit| graph_freshness(&config.workspace, unit));
    if let Some(freshness) = &freshness
        && freshness["reasons"]
            .as_array()
            .is_some_and(|reasons| reasons.iter().any(|reason| reason == "version_changed"))
    {
        let recorded = &freshness["units"][0];
        return Err(format!(
            "GRAPH_STALE: The {namespace} graph was built for {}, but composer.lock now has {}. Run {} to rebuild it.",
            recorded["recorded"]["exact_version"]
                .as_str()
                .unwrap_or("an unrecorded version"),
            recorded["current_version"]
                .as_str()
                .unwrap_or("no entry for the package"),
            freshness["fix"].as_str().unwrap_or_default(),
        ));
    }

    let relation_refs: Vec<&str> = relations.iter().map(String::as_str).collect();
    let graph_query = GraphQuery::new(namespace, &version, concept, depth, limit, &relation_refs)?;
    let result = read_graph(&config.knowledge, &graph_query)?;
    let mut value = result.to_value();
    if let (Some(freshness), Value::Object(map)) = (freshness, &mut value) {
        map.insert("freshness".to_owned(), freshness);
    }
    Ok(value)
}

/// Opens the knowledge database read-only. A database that does not exist yet answers as an empty
/// graph, which is what PHP's `Graph::query` returns after it creates the empty file.
fn read_graph(path: &Path, query: &GraphQuery) -> Result<GraphResult, String> {
    if !path.exists() {
        return Ok(GraphResult {
            namespace: query.namespace.clone(),
            version: query.version.clone(),
            concept: query.concept.clone(),
            nodes: Vec::new(),
            edges: Vec::new(),
            truncated: false,
        });
    }
    let store = KnowledgeStore::open_existing_raw(path).map_err(|error| error.to_string())?;
    store
        .assert_compatible()
        .map_err(|error| error.to_string())?;
    store.query(query).map_err(|error| error.to_string())
}

/// `LaravelVersion::current`, with the installed major read from the workspace's `composer.lock`.
fn laravel_version(workspace: &Path, requested: Option<&str>) -> Result<String, String> {
    let installed = std::fs::read_to_string(workspace.join("composer.lock"))
        .ok()
        .and_then(|text| summarize(&text).ok())
        .and_then(|lock| {
            ["laravel/framework", "illuminate/support"]
                .iter()
                .find_map(|name| lock.package_version(name).map(str::to_owned))
        });
    let major = known_major(installed.as_deref())?;
    check_requested(&major, requested)
}

fn nativephp_version(requested: Option<&str>) -> Result<String, String> {
    match requested {
        None | Some("") => Err(
            "KNOWLEDGE_VERSION_REQUIRED: NativePHP queries need desktop-2 or mobile-4.".to_owned(),
        ),
        Some(version @ ("desktop-2" | "mobile-4")) => Ok(version.to_owned()),
        Some(_) => Err(
            "KNOWLEDGE_VERSION_INVALID: NativePHP versions are desktop-2 and mobile-4.".to_owned(),
        ),
    }
}

/// `TarpitGraph::version`: `notes-` plus the `Retrieved YYYY-MM-DD.` date of the bundled notes.
fn tarpit_version(config: &MollyConfig, requested: Option<&str>) -> Result<String, String> {
    let document = guide::source(config, "mary-tarpit")?;
    let content = document["content"].as_str().unwrap_or_default();
    let retrieved = retrieved_at(content).ok_or_else(|| {
        "KNOWLEDGE_DOC_INVALID: The tarpit notes need a retrieval date.".to_owned()
    })?;
    let version = format!("notes-{retrieved}");
    match requested {
        Some(requested) if !requested.is_empty() && requested != version => Err(format!(
            "KNOWLEDGE_VERSION_MISMATCH: Tarpit notes {version} are bundled, not {requested}."
        )),
        _ => Ok(version),
    }
}

fn retrieved_at(content: &str) -> Option<String> {
    let start = content.find("Retrieved ")? + "Retrieved ".len();
    let date = content.get(start..start + 10)?;
    let bytes = date.as_bytes();
    let shaped = bytes.iter().enumerate().all(|(index, byte)| match index {
        4 | 7 => *byte == b'-',
        _ => byte.is_ascii_digit(),
    });
    (shaped && content.get(start + 10..start + 11) == Some(".")).then(|| date.to_owned())
}

/// `CheckGraphFreshness::handle` for one unit.
fn graph_freshness(workspace: &Path, unit: &str) -> Value {
    let manifest_path = workspace.join(".molly/graphs/manifest.json");
    let manifest = if manifest_path.is_file() {
        std::fs::read_to_string(&manifest_path)
            .map_err(|_| {
                "KNOWLEDGE_MANIFEST_INVALID: Molly could not read the graph manifest.".to_owned()
            })
            .and_then(|text| {
                serde_json::from_str::<Value>(&text).map_err(|_| {
                    "KNOWLEDGE_MANIFEST_INVALID: The graph manifest is not valid JSON.".to_owned()
                })
            })
            .and_then(|value| {
                if value.is_object() || value.as_array().is_some_and(|items| items.is_empty()) {
                    normalize(&value)
                } else {
                    Err(
                        "KNOWLEDGE_MANIFEST_INVALID: The graph manifest must be a JSON object."
                            .to_owned(),
                    )
                }
            })
    } else {
        Ok(json!({"units": [], "lock_hash": null}))
    };
    let manifest = match manifest {
        Ok(manifest) => manifest,
        Err(error) => {
            return json!({
                "status": "invalid",
                "stale": null,
                "reasons": [],
                "units": [],
                "error": error,
                "fix": "php artisan molly:graphs-bootstrap",
            });
        }
    };
    let lock = std::fs::read_to_string(workspace.join("composer.lock"))
        .ok()
        .and_then(|text| summarize(&text).ok());
    let (lock_hash, packages) = match &lock {
        Some(lock) => (
            Some(lock.lock_hash.clone()),
            Value::Object(
                lock.packages
                    .iter()
                    .map(|(name, version)| (name.clone(), json!(version)))
                    .collect(),
            ),
        ),
        None => (None, json!({})),
    };
    let revision = checkout_head(workspace).unwrap_or_else(|| "no-git".to_owned());
    freshness(
        &manifest,
        &revision,
        lock_hash.as_deref(),
        &packages,
        Some(&[unit]),
    )
}

/// `ObserveCheckout::head`: the 40-character HEAD commit, or `None` outside a repository.
pub fn checkout_head(path: &Path) -> Option<String> {
    if !path.is_dir() {
        return None;
    }
    let output = Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .current_dir(path)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let head = String::from_utf8_lossy(&output.stdout)
        .trim()
        .to_lowercase();
    (head.len() == 40 && head.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(head)
}

/// Re-exported so the major-version helper stays reachable for the lesson port.
pub fn laravel_major_of(version: &str) -> Option<String> {
    major_from_version(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrieval_date_comes_from_the_notes_text() {
        assert_eq!(
            retrieved_at("x Retrieved 2026-01-02. y"),
            Some("2026-01-02".to_owned())
        );
        assert_eq!(retrieved_at("Retrieved 2026-1-02."), None);
    }

    #[test]
    fn failures_use_field_and_rule_names() {
        let failures = validate_input(&json!({"depth": 9, "relations": ["ok", "Bad"]}));
        assert_eq!(
            failures.failed_rules(),
            vec!["concept:Required", "depth:Between", "relations.1:Regex"]
        );
    }
}
