//! Reading `handoff.json`: only the fields a routing rule reads, each checked.

use serde_json::{Map, Value};

use crate::vocab::{self, Tier};

#[derive(Debug, Clone)]
pub struct Pinned {
    pub tier: Tier,
    pub by: String,
}

#[derive(Debug, Clone)]
pub struct Fact {
    pub area: String,
    pub path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Handoff {
    pub id: String,
    pub verdict: String,
    pub change_kind: String,
    pub authorized_files: Vec<String>,
    pub confirmed_by: String,
    pub one_to_one: bool,
    pub web_diff_lines: u64,
    pub areas: Vec<String>,
    pub facts: Vec<Fact>,
    pub pinned: Option<Pinned>,
    /// Field paths that were missing or invalid. A rule that reads one of them refuses the route.
    pub missing: Vec<String>,
}

const ROOT_KEYS: [&str; 17] = [
    "schema_version",
    "handoff_id",
    "created_at",
    "producer",
    "lifecycle_stage",
    "next_stage",
    "track",
    "change",
    "mapping",
    "test_lock",
    "gap_proof",
    "sensitive",
    "pinned_tier",
    "shared_task",
    "task",
    "dispatch",
    "refs",
];
/// `task.v1` (common 1.4 `shared_task`): the nine lines Merry and Molly share, with `needs`
/// beside `state`. Every line is always present.
const SHARED_KEYS: [&str; 11] = [
    "schema", "key", "title", "text", "state", "needs", "ticket", "project", "files", "checks",
    "links",
];
const CHANGE_KEYS: [&str; 5] = ["key", "verdict", "kind", "summary", "web"];
const WEB_KEYS: [&str; 6] = [
    "repository",
    "commit",
    "merge_request",
    "files",
    "lines_added",
    "lines_removed",
];
const MAPPING_KEYS: [&str; 5] = [
    "native_files",
    "confirmed_by",
    "person",
    "confirmed_at",
    "one_to_one",
];
const SENSITIVE_KEYS: [&str; 2] = ["areas", "facts"];
const FACT_KEYS: [&str; 3] = ["area", "reason", "path"];
const PIN_KEYS: [&str; 4] = ["tier", "pinned_by", "decision_id", "reason"];

/// A pin's `pinned_by` is a non-empty, printable name of at most 120 characters. The router cannot
/// prove that a person wrote the pin: the caller must resolve `decision_id` against the human
/// decision log (docs/rust/wave1/requests/r2-to-r7.md).
fn is_person(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 120 && !name.chars().any(char::is_control)
}

fn text(map: &Map<String, Value>, key: &str, max: usize) -> bool {
    map.get(key).and_then(Value::as_str).is_some_and(|s| {
        !s.is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control)
    })
}

/// Read the fields the router needs. A bad field is named in `missing` and replaced with a
/// neutral value so the route file can still record what was read; the route is refused.
/// An unreadable `handoff_id` is the one case with no route file to write.
pub fn read(doc: &Value) -> Result<Handoff, String> {
    let Some(root) = doc.as_object() else {
        return Err("handoff.json is not a JSON object".into());
    };
    let id = root
        .get("handoff_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !vocab::ulid(id) {
        return Err("handoff.json has no valid handoff_id".into());
    }
    let mut missing: Vec<String> = Vec::new();
    let mut flag = |path: &str| {
        if !missing.iter().any(|m| m == path) {
            missing.push(path.to_string());
        }
    };

    let mut unknown = |map: Option<&Map<String, Value>>, allowed: &[&str], prefix: &str| {
        for key in map.into_iter().flat_map(Map::keys) {
            if !allowed.contains(&key.as_str()) {
                flag(&format!("{prefix}{key}"));
            }
        }
    };
    unknown(Some(root), &ROOT_KEYS, "");
    unknown(
        doc.pointer("/change").and_then(Value::as_object),
        &CHANGE_KEYS,
        "change.",
    );
    unknown(
        doc.pointer("/change/web").and_then(Value::as_object),
        &WEB_KEYS,
        "change.web.",
    );
    unknown(
        doc.pointer("/mapping").and_then(Value::as_object),
        &MAPPING_KEYS,
        "mapping.",
    );
    unknown(
        doc.pointer("/sensitive").and_then(Value::as_object),
        &SENSITIVE_KEYS,
        "sensitive.",
    );
    unknown(
        root.get("shared_task").and_then(Value::as_object),
        &SHARED_KEYS,
        "shared_task.",
    );
    for fact in doc
        .pointer("/sensitive/facts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        unknown(fact.as_object(), &FACT_KEYS, "sensitive.facts.");
    }

    if root.get("schema_version").and_then(Value::as_str) != Some("handoff.v1") {
        flag("schema_version");
    }

    // handoff 1.1: the stage the run is filed under, the code-writing stage of the track kind.
    if !matches!(
        doc.pointer("/track/stage").and_then(Value::as_str),
        Some("v4-code" | "fix" | "build" | "generate")
    ) {
        flag("track.stage");
    }

    let verdict = match doc.pointer("/change/verdict").and_then(Value::as_str) {
        // handoff 1.1: `device_check` (a one-branch repository whose device run failed at
        // prove-the-gap) is routed as `missing`, the native build lacking the behavior.
        Some(v @ ("diverged" | "missing" | "device_check")) => v.to_string(),
        _ => {
            flag("change.verdict");
            "missing".into()
        }
    };
    let change_kind = match doc.pointer("/change/kind").and_then(Value::as_str) {
        Some(k) if vocab::CHANGE_KINDS.contains(&k) => k.to_string(),
        _ => {
            flag("change.kind");
            "other".into()
        }
    };

    let authorized_files: Vec<String> = match doc
        .pointer("/task/authorized_files")
        .and_then(Value::as_array)
    {
        Some(files)
            if !files.is_empty()
                && files
                    .iter()
                    .all(|f| f.as_str().is_some_and(vocab::repo_path)) =>
        {
            files
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        }
        _ => {
            flag("task.authorized_files");
            Vec::new()
        }
    };
    // `task.protected` holds repo globs (common 1.1): no backslash, no control character. The
    // router does not match them, but a hand-off whose task is malformed is not routed.
    if let Some(protected) = doc.pointer("/task/protected")
        && !protected
            .as_array()
            .is_some_and(|a| a.iter().all(|g| g.as_str().is_some_and(vocab::repo_path)))
    {
        flag("task.protected");
    }
    // handoff 1.2: the task this hand-off began as. No rule reads it, but a block that is not
    // task.v1, lacks a line or names other files than the task is not routed.
    if let Some(shared) = root.get("shared_task") {
        let whole = shared
            .as_object()
            .is_some_and(|map| SHARED_KEYS.iter().all(|key| map.contains_key(*key)));
        if !whole || shared["schema"] != "task.v1" {
            flag("shared_task");
        } else if shared["files"] != doc["task"]["authorized_files"] {
            flag("shared_task.files");
        }
    }
    if !authorized_files.is_empty() {
        let mut unique = authorized_files.clone();
        unique.sort();
        unique.dedup();
        let listed = doc
            .pointer("/mapping/native_files")
            .and_then(Value::as_array);
        let all_strings = listed.is_some_and(|a| a.iter().all(Value::is_string));
        let mut native: Vec<String> = listed
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        native.sort();
        native.dedup();
        if !all_strings || unique.len() != authorized_files.len() || unique != native {
            flag("mapping.native_files");
        }
    }

    let (confirmed_by, person) = (
        doc.pointer("/mapping/confirmed_by").and_then(Value::as_str),
        doc.pointer("/mapping/person"),
    );
    let confirmed_by = match (confirmed_by, person) {
        (Some("rule"), Some(Value::Null)) => "rule",
        (Some("person"), Some(Value::String(p))) if !p.is_empty() => "person",
        (Some("rule" | "person"), _) => {
            flag("mapping.person");
            "rule"
        }
        _ => {
            flag("mapping.confirmed_by");
            "rule"
        }
    }
    .to_string();
    let one_to_one = doc
        .pointer("/mapping/one_to_one")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| {
            flag("mapping.one_to_one");
            false
        });

    let lines = |name: &str| {
        doc.pointer(&format!("/change/web/{name}"))
            .and_then(Value::as_u64)
    };
    let web_diff_lines = match (lines("lines_added"), lines("lines_removed")) {
        (Some(added), Some(removed)) => added.checked_add(removed).unwrap_or_else(|| {
            flag("change.web.lines_added");
            0
        }),
        (added, removed) => {
            if added.is_none() {
                flag("change.web.lines_added");
            }
            if removed.is_none() {
                flag("change.web.lines_removed");
            }
            0
        }
    };

    // A hand-off exists only for a locked test whose RED baseline is missing_behavior.
    if doc
        .pointer("/test_lock/red_baseline/classification")
        .and_then(Value::as_str)
        != Some("missing_behavior")
    {
        flag("test_lock.red_baseline.classification");
    }

    let mut areas: Vec<String> = Vec::new();
    match doc.pointer("/sensitive/areas").and_then(Value::as_array) {
        Some(list) => {
            for entry in list {
                match entry.as_str() {
                    Some(area) if vocab::SENSITIVE_AREAS.contains(&area) => {
                        push_unique(&mut areas, area)
                    }
                    _ => flag("sensitive.areas"),
                }
            }
        }
        None => flag("sensitive.areas"),
    }
    let mut facts = Vec::new();
    match doc.pointer("/sensitive/facts").and_then(Value::as_array) {
        Some(list) => {
            for fact in list {
                match fact.get("area").and_then(Value::as_str) {
                    Some(area) if vocab::SENSITIVE_AREAS.contains(&area) => {
                        push_unique(&mut areas, area);
                        let path = match fact.get("path") {
                            None => None,
                            Some(Value::String(p)) if vocab::repo_path(p) => Some(p.clone()),
                            Some(_) => {
                                flag("sensitive.facts");
                                None
                            }
                        };
                        facts.push(Fact {
                            area: area.to_string(),
                            path,
                        });
                    }
                    _ => flag("sensitive.facts"),
                }
            }
        }
        None => flag("sensitive.facts"),
    }

    // A pin is a person's decision: it needs a tier, a person, the decision it was recorded
    // under and a reason, and nothing else.
    let pinned = match doc.get("pinned_tier") {
        Some(Value::Null) => None,
        Some(Value::Object(pin)) => {
            let tier = pin
                .get("tier")
                .and_then(Value::as_str)
                .and_then(|t| serde_json::from_value(t.into()).ok());
            let by = pin
                .get("pinned_by")
                .and_then(Value::as_str)
                .filter(|name| is_person(name));
            let valid = pin.keys().all(|k| PIN_KEYS.contains(&k.as_str()))
                && text(pin, "decision_id", 100)
                && text(pin, "reason", 500);
            match (tier, by) {
                (Some(tier), Some(by)) if valid => Some(Pinned {
                    tier,
                    by: by.to_string(),
                }),
                _ => {
                    flag("pinned_tier");
                    None
                }
            }
        }
        _ => {
            flag("pinned_tier");
            None
        }
    };

    Ok(Handoff {
        id: id.to_string(),
        verdict,
        change_kind,
        authorized_files,
        confirmed_by,
        one_to_one,
        web_diff_lines,
        areas,
        facts,
        pinned,
        missing,
    })
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|existing| existing == item) {
        list.push(item.to_string());
    }
}
