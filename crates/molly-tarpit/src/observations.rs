//! `ReviewObservations.php` (PR #159): the structure packet the reviewer reads. It holds each
//! check F threshold crossing with its id, path, symbol, lines and what the change did, never
//! source text, and its scope digest binds it to the exact bytes it was measured from. A packet
//! that is not fully measured says why in `reason`, so a missing measurement never reads as clean.

use std::collections::BTreeMap;

use molly_complexity::structure::{ProbeResult, ProbeStatus, RULES, Snapshot, paths, scope_digest};
use serde_json::{Map, Value, json};

use crate::input::Files;

pub const VERSION: i64 = 1;
pub const LIMIT: usize = 64;

const KEYS: [&str; 8] = [
    "version",
    "mode",
    "reason",
    "analyzer",
    "scope_digest",
    "unmeasured_paths",
    "observations",
    "omitted",
];

/// The reason `ReviewChanges::handle()` gives a review that was handed no observations.
pub const NOT_SUPPLIED: &str =
    "No structure observations were supplied, so check F was reviewed from the files alone.";

fn priority(change: &str) -> Option<usize> {
    [
        "introduced",
        "worsened",
        "unknown",
        "preexisting",
        "improved",
        "resolved",
    ]
    .iter()
    .position(|known| *known == change)
}

/// The files as the snapshot `StructureEvidence` reads.
pub fn snapshot(files: &Files) -> Snapshot {
    files
        .iter()
        .map(|(path, bytes)| (path.clone(), bytes.clone()))
        .collect::<BTreeMap<_, _>>()
}

/// `ReviewObservations::from()`.
pub fn from(result: &ProbeResult, before: &Files, after: &Files) -> Value {
    let metrics = match (&result.status, &result.metrics) {
        (ProbeStatus::Ok, Some(metrics)) => metrics,
        _ => {
            return unmeasured(
                before,
                after,
                &format!(
                    "Structure analysis {}: {}",
                    if result.status == ProbeStatus::Error {
                        "failed"
                    } else {
                        "was skipped"
                    },
                    result.skip_reason.clone().unwrap_or_default()
                ),
            );
        }
    };

    let mut observations: Vec<Value> = metrics["observations"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    // usort is stable, so the analyzer's order holds within each kind of change.
    observations.sort_by_key(|observation| {
        priority(observation["change"].as_str().unwrap_or_default()).unwrap_or(usize::MAX)
    });
    let omitted = observations.len().saturating_sub(LIMIT);
    observations.truncate(LIMIT);

    let mut unmeasured: Vec<String> = Vec::new();
    for rule in metrics["rules"].as_array().into_iter().flatten() {
        for path in rule["unknown_paths"].as_array().into_iter().flatten() {
            if let Some(path) = path.as_str()
                && !unmeasured.iter().any(|known| known == path)
            {
                unmeasured.push(path.to_owned());
            }
        }
    }
    unmeasured.sort();
    let files = metrics["files"].as_array().map_or(0, Vec::len);

    let mut reasons = Vec::new();
    if !unmeasured.is_empty() {
        reasons.push(format!(
            "{} of {files} files could not be measured by every rule.",
            unmeasured.len()
        ));
    }
    if omitted > 0 {
        reasons.push(format!(
            "{omitted} observations past the first {LIMIT} were left out."
        ));
    }
    let mode = if reasons.is_empty() {
        "measured"
    } else if metrics["coverage"] == "none" {
        "unmeasured"
    } else {
        "partial"
    };
    let analyzer = format!(
        "{} {}",
        metrics["analyzer"]["name"].as_str().unwrap_or_default(),
        metrics["analyzer"]["version"].as_str().unwrap_or_default()
    );

    json!({
        "version": VERSION,
        "mode": mode,
        "reason": if reasons.is_empty() { Value::Null } else { json!(reasons.join(" ")) },
        "analyzer": analyzer,
        "scope_digest": metrics["scope_digest"],
        "unmeasured_paths": unmeasured,
        "observations": observations.iter().map(compact).collect::<Vec<_>>(),
        "omitted": omitted,
    })
}

/// `ReviewObservations::unmeasured()`: a packet for a review that has no measurements.
pub fn unmeasured(before: &Files, after: &Files, reason: &str) -> Value {
    let (before, after) = (snapshot(before), snapshot(after));

    json!({
        "version": VERSION,
        "mode": "unmeasured",
        "reason": reason,
        "analyzer": Value::Null,
        "scope_digest": scope_digest(&before, &after),
        "unmeasured_paths": paths(&before, &after),
        "observations": [],
        "omitted": 0,
    })
}

/// `ReviewObservations::problem()`: why `packet` must not be given to the reviewer of these
/// snapshots, or `None` when it may.
pub fn problem(packet: &Value, before: &Files, after: &Files) -> Option<String> {
    let (before, after) = (snapshot(before), snapshot(after));
    if !well_formed(packet, &paths(&before, &after)) {
        return Some(format!(
            "REVIEW_EVIDENCE_INVALID: The structure observations are not a complete version {VERSION} packet for the files under review."
        ));
    }
    if packet["scope_digest"].as_str() != Some(scope_digest(&before, &after).as_str()) {
        return Some("REVIEW_EVIDENCE_STALE: The structure observations were measured from other file contents than the ones under review.".to_owned());
    }

    None
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn well_formed(packet: &Value, scope: &[String]) -> bool {
    let Some(map) = packet.as_object() else {
        return false;
    };
    if !map.keys().map(String::as_str).eq(KEYS.iter().copied()) {
        return false;
    }
    let in_scope = |value: &Value| {
        value
            .as_str()
            .is_some_and(|path| scope.iter().any(|known| known == path))
    };
    let observations = map["observations"].as_array();
    let unmeasured = map["unmeasured_paths"].as_array();
    let omitted = map["omitted"].as_i64();
    if map["version"].as_i64() != Some(VERSION)
        || !map["version"].is_i64()
        || !matches!(
            map["mode"].as_str(),
            Some("measured" | "partial" | "unmeasured")
        )
        || !map["scope_digest"]
            .as_str()
            .is_some_and(|digest| is_hex(digest, 64))
        || !map["omitted"].is_i64()
        || omitted.is_none_or(|omitted| omitted < 0)
        || observations.is_none_or(|list| list.len() > LIMIT)
        || unmeasured.is_none_or(|list| !list.iter().all(in_scope))
    {
        return false;
    }

    let complete = unmeasured.is_some_and(Vec::is_empty) && omitted == Some(0);
    let reason_ok = if map["mode"] == "measured" {
        complete && map["reason"].is_null()
    } else {
        map["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    };
    if !reason_ok {
        return false;
    }

    let mut ids: Vec<&str> = Vec::new();
    for observation in observations.into_iter().flatten() {
        let Some(id) = observation["id"].as_str() else {
            return false;
        };
        let valid_id = id.strip_prefix("f-").is_some_and(|hex| is_hex(hex, 16));
        let rule_known = observation["rule"]
            .as_str()
            .is_some_and(|rule| RULES.iter().any(|known| known.id == rule));
        let change_known = observation["change"]
            .as_str()
            .is_some_and(|change| priority(change).is_some());
        if !observation.is_object()
            || !valid_id
            || ids.contains(&id)
            || !in_scope(&observation["path"])
            || !rule_known
            || !change_known
        {
            return false;
        }
        ids.push(id);
    }

    true
}

/// The paths a finding citing each observation id may name: the observation's own path and
/// every place of a duplicate block.
fn cited_paths(packet: &Value) -> Vec<(String, Vec<String>)> {
    let mut paths = Vec::new();
    for observation in packet["observations"].as_array().into_iter().flatten() {
        let mut places = vec![observation["path"].as_str().unwrap_or_default().to_owned()];
        for side in ["before", "after"] {
            for place in observation[side]["occurrences"]
                .as_array()
                .into_iter()
                .flatten()
            {
                places.push(place[0].as_str().unwrap_or_default().to_owned());
            }
        }
        let id = observation["id"].as_str().unwrap_or_default().to_owned();
        match paths.iter_mut().find(|(known, _)| *known == id) {
            Some(slot) => slot.1 = places,
            None => paths.push((id, places)),
        }
    }
    paths
}

/// `ReviewObservations::citationsMatch()`: every observation a finding cites is in `packet` and
/// in the file the finding names.
pub fn citations_match(findings: &[crate::Finding], packet: &Value) -> bool {
    let paths = cited_paths(packet);
    findings.iter().all(|finding| {
        finding.observations.iter().flatten().all(|id| {
            paths
                .iter()
                .find(|(known, _)| known == id)
                .is_some_and(|(_, places)| places.contains(&finding.path))
        })
    })
}

/// `ReviewObservations::summary()`: what a review report keeps about the observations.
pub fn summary(packet: &Value, findings: &[crate::Finding]) -> Value {
    let mut cited: Vec<String> = Vec::new();
    for id in findings
        .iter()
        .flat_map(|finding| finding.observations.iter().flatten())
    {
        if !cited.contains(id) {
            cited.push(id.clone());
        }
    }
    cited.sort();

    let mut summary = Map::new();
    summary.insert("mode".into(), packet["mode"].clone());
    summary.insert("reason".into(), packet["reason"].clone());
    summary.insert("analyzer".into(), packet["analyzer"].clone());
    summary.insert("scope_digest".into(), packet["scope_digest"].clone());
    summary.insert(
        "observations".into(),
        json!(packet["observations"].as_array().map_or(0, Vec::len)),
    );
    summary.insert("omitted".into(), packet["omitted"].clone());
    summary.insert(
        "unmeasured_paths".into(),
        packet["unmeasured_paths"].clone(),
    );
    summary.insert("cited".into(), json!(cited));
    Value::Object(summary)
}

fn compact(observation: &Value) -> Value {
    json!({
        "id": observation["id"],
        "rule": observation["rule_id"],
        "path": observation["path"],
        "symbol": observation["symbol"],
        "change": observation["change"],
        "threshold": observation["threshold"]["value"],
        "before": measurement(&observation["before"]),
        "after": measurement(&observation["after"]),
    })
}

fn measurement(measurement: &Value) -> Value {
    if measurement.is_null() {
        return Value::Null;
    }
    let mut compact = Map::new();
    compact.insert("value".into(), measurement["value"].clone());
    compact.insert(
        "lines".into(),
        json!([measurement["range"]["start"], measurement["range"]["end"]]),
    );
    if !measurement["deepest_line"].is_null() {
        compact.insert("deepest_line".into(), measurement["deepest_line"].clone());
    }
    if let Some(occurrences) = measurement["occurrences"].as_array() {
        let places: Vec<Value> = occurrences
            .iter()
            .map(|place| json!([place["path"], place["start"], place["end"]]))
            .collect();
        compact.insert("occurrences".into(), Value::Array(places));
    }
    Value::Object(compact)
}
