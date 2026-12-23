//! Prints an application graph as sorted text that any other tool can compare line by line.
//!
//! The names and relations follow a specification shared with other code graphs, so they leave
//! out Molly's own ids, roles, and framework-seam links. Rust code is not part of that
//! specification yet and is not printed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use crate::app_index::{APP_SCOPE_VERSION, AppIndexConfig, index_workspace_directory};
use crate::namespaces::{GraphNamespace, scoped_namespace};
use crate::record_ids::node_id;
use crate::store::{KnowledgeStore, StoreError};

/// Kinds whose stored key already starts with the shared name.
const PREFIXED_KINDS: &[&str] = &[
    "account",
    "column",
    "command",
    "config_key",
    "control",
    "enum_case",
    "file",
    "http_status",
    "table",
    "view",
];

/// Names that stay as written when the repository uses them without declaring them.
const NAMED_WITHOUT_DECLARATION: &[&str] = &["command:", "config_key:", "view:"];

/// Reads the working files under `root` and returns their links, writing nothing to disk. PHP
/// files that could not be read are listed as `skipped | file:path | reason`.
///
/// # Errors
///
/// Returns an error when the directory cannot be read or holds no source files.
pub fn shared_graph_of_directory(root: &Path) -> Result<Vec<String>, StoreError> {
    let mut store = KnowledgeStore::open_in_memory()?;
    let (_, skipped) = index_workspace_directory(
        &mut store,
        "export",
        "working-tree",
        root,
        &AppIndexConfig::default(),
        "0",
    )?;
    let mut lines = shared_graph_lines(&store, "export")?.unwrap_or_default();
    lines.extend(
        skipped
            .iter()
            .filter(|file| file.path.ends_with(".php"))
            .map(|file| format!("skipped | file:{} | {}", file.path, file.reason)),
    );
    lines.sort();
    Ok(lines)
}

/// Returns one `relation | from | to` line per link, or `None` when the workspace has no index.
///
/// # Errors
///
/// Returns an error when the stored snapshot cannot be read.
pub fn shared_graph_lines(
    store: &KnowledgeStore,
    workspace_id: &str,
) -> Result<Option<Vec<String>>, StoreError> {
    let namespace = scoped_namespace(workspace_id, GraphNamespace::Application);
    let Some(snapshot) = store.load_snapshot(&namespace, APP_SCOPE_VERSION)? else {
        return Ok(None);
    };
    let nodes: BTreeMap<String, &Value> = snapshot
        .nodes
        .iter()
        .map(|node| {
            let id = node_id(
                &namespace,
                APP_SCOPE_VERSION,
                text(node, "type"),
                text(node, "key"),
            );
            (id, node)
        })
        .collect();
    let mut lines = BTreeSet::new();
    for edge in &snapshot.edges {
        let (Some(from), Some(to)) = (nodes.get(text(edge, "from")), nodes.get(text(edge, "to")))
        else {
            continue;
        };
        if text(&edge["metadata"], "file_path").ends_with(".php") {
            add_link(edge, from, to, &nodes, &mut lines);
        }
    }
    Ok(Some(lines.into_iter().collect()))
}

fn add_link(
    edge: &Value,
    from: &Value,
    to: &Value,
    nodes: &BTreeMap<String, &Value>,
    lines: &mut BTreeSet<String>,
) {
    let relation = text(edge, "relation");
    let metadata = &edge["metadata"];
    let reason = text(metadata, "reason");
    let owner = shared_name(from);
    if [from, to].iter().any(|node| is_unnamed_route(node)) {
        if relation == "declares" {
            let line = first_line(text(metadata, "span"));
            let path = text(metadata, "file_path");
            lines.insert(format!("unresolved | {owner} | {path}:{line}"));
        }
        return;
    }
    if is_stray_route(from) || is_stray_route(to) {
        return;
    }
    let mut print = |relation: &str, from: &str, to: &str| {
        lines.insert(format!("{relation} | {from} | {to}"));
    };
    match relation {
        // This repeats an import, a parent, or a call that is already printed.
        "uses_framework_seam" => {}
        "unresolved_call" | "unresolved_route" | "unresolved_binding" => {
            let path = text(metadata, "file_path");
            let line = unresolved_line(text(to, "key"), path)
                .unwrap_or_else(|| first_line(text(metadata, "span")));
            print("unresolved", &owner, &format!("{path}:{line}"));
        }
        "binds" => {
            let classes = reason.strip_prefix("bound_to:").unwrap_or_default();
            for concrete in classes.split(',').filter(|class| !class.is_empty()) {
                print("binds", &shared_name(to), &named_class(concrete, nodes));
            }
        }
        "references" if reason == "binding_concrete" => {}
        "references" => print("constructs", &owner, &shared_name(to)),
        "routes_to" => {
            let target = shared_name(to);
            let class = text(to, "key").strip_suffix("::__invoke");
            match class.filter(|_| target.starts_with("external:")) {
                Some(class) => print("handled_by", &owner, &named_class(class, nodes)),
                None => print("handled_by", &owner, &target),
            }
        }
        "tests" => {
            let target = shared_name(to);
            if text(to, "key").contains("::") && text(to, "type") != "route" {
                print("calls", &owner, &target);
                return;
            }
            if reason.is_empty() || reason == "target_not_in_indexed_scope" {
                print("constructs", &owner, &target);
            }
            if !target.starts_with("external:") {
                print("tests", &owner, &target);
            }
        }
        _ => print(relation, &owner, &shared_name(to)),
    }
}

/// True for a route outside a `routes/` folder. Its group is unknown, so its address is too.
fn is_stray_route(node: &Value) -> bool {
    text(node, "type") == "route" && node["metadata"]["address"].is_null()
}

/// True for a route whose address is computed, such as `Route::get(config('login'), ...)`.
fn is_unnamed_route(node: &Value) -> bool {
    text(node, "type") == "route" && text(&node["metadata"], "uri").starts_with("<dynamic@")
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value.get(field).and_then(Value::as_str).unwrap_or("")
}

/// The shared name of a class that is only known by its PHP name.
fn named_class(class: &str, nodes: &BTreeMap<String, &Value>) -> String {
    nodes
        .values()
        .find(|node| text(node, "key") == class && node["metadata"]["declaration_kind"].is_string())
        .map_or_else(|| format!("external:{class}"), |node| shared_name(node))
}

fn shared_name(node: &Value) -> String {
    let kind = text(node, "type");
    let key = text(node, "key");
    let metadata = &node["metadata"];
    match kind {
        _ if PREFIXED_KINDS.contains(&kind) => key.to_string(),
        "unresolved" | "framework_seam" => {
            if NAMED_WITHOUT_DECLARATION
                .iter()
                .any(|prefix| key.starts_with(prefix))
            {
                key.to_string()
            } else {
                format!("external:{key}")
            }
        }
        "route" => format!(
            "route:{} {}",
            text(metadata, "http_verb"),
            text(metadata, "address")
        ),
        "method" | "function" => format!("{kind}:{key}"),
        _ => {
            if let Some(declaration) = metadata["declaration_kind"].as_str() {
                return format!("{declaration}:{key}");
            }
            let path = text(metadata, "file_path");
            let title = key
                .strip_prefix("test:")
                .and_then(|rest| rest.strip_prefix(path))
                .and_then(|rest| rest.strip_prefix(':'))
                .or_else(|| key.rsplit("::").next())
                .unwrap_or(key);
            format!("test:{path}::{title}")
        }
    }
}

/// Reads the line from a key such as `unresolved:dynamic_dispatch:app/A.php:L24:$method`.
fn unresolved_line<'a>(key: &'a str, path: &str) -> Option<&'a str> {
    let (_, rest) = key.split_once(&format!(":{path}:L"))?;
    rest.split(':').next()
}

/// The first line of a span such as `L12-L14`.
fn first_line(span: &str) -> &str {
    span.trim_start_matches('L')
        .split('-')
        .next()
        .unwrap_or(span)
}
