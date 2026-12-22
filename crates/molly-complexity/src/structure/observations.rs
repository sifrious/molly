//! `Observations.php`: every threshold crossing on either side of a change, with both
//! measurements and what the change did.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::duplicates::{self, Group};
use super::evidence::{RULES, Rule, Side, SideStatus};
use super::json::php_encode;
use super::php::CodeLine;

pub type Sides = (BTreeMap<String, Side>, BTreeMap<String, Side>);

/// The sorted observations, and whether duplicate matching was truncated.
pub fn all(sides: &Sides) -> (Vec<Value>, bool) {
    let (duplicates, truncated) = duplicate_observations(sides);
    let mut observations = measured(sides);
    observations.extend(duplicates);

    (sorted(observations), truncated)
}

fn rule(id: &str) -> &'static Rule {
    RULES
        .iter()
        .find(|rule| rule.id == id)
        .expect("a rule defined in RULES")
}

fn measured(sides: &Sides) -> Vec<Value> {
    let mut observations = Vec::new();
    for rule in RULES.iter() {
        if rule.id == "tarpit.f.duplicate_block" {
            continue;
        }
        for (path, after) in &sides.1 {
            observations.extend(rule_observations(rule, path, &sides.0[path], after));
        }
    }
    observations
}

fn rule_observations(rule: &Rule, path: &str, before: &Side, after: &Side) -> Vec<Value> {
    let both_known = known(rule.id, before) && known(rule.id, after);
    let coverage = if both_known {
        "complete"
    } else if known(rule.id, after) {
        "before_unknown"
    } else {
        "after_unknown"
    };
    let was = if known(rule.id, before) {
        values(rule, before)
    } else {
        Vec::new()
    };
    let is = if known(rule.id, after) {
        values(rule, after)
    } else {
        Vec::new()
    };

    let mut symbols: Vec<&str> = Vec::new();
    for (symbol, _) in was.iter().chain(is.iter()) {
        if !symbols.contains(&symbol.as_str()) {
            symbols.push(symbol);
        }
    }

    let lookup = |list: &[(String, Value)], symbol: &str| -> Option<Value> {
        list.iter()
            .find(|(name, _)| name == symbol)
            .map(|(_, value)| value.clone())
    };

    let mut observations = Vec::new();
    for symbol in symbols {
        let before_value = lookup(&was, symbol);
        let after_value = lookup(&is, symbol);
        let change = change(
            rule,
            before_value
                .as_ref()
                .and_then(|value| value["value"].as_i64()),
            after_value
                .as_ref()
                .and_then(|value| value["value"].as_i64()),
            both_known,
        );
        if let Some(change) = change {
            observations.push(observation(
                rule,
                path,
                (!symbol.is_empty()).then_some(symbol),
                before_value,
                after_value,
                change,
                coverage,
                before,
                after,
            ));
        }
    }
    observations
}

/// The measurements one rule reads from one side, by symbol ("" for the whole file).
fn values(rule: &Rule, side: &Side) -> Vec<(String, Value)> {
    if side.status == SideStatus::Absent {
        return Vec::new();
    }
    if rule.id == "tarpit.f.file_length" {
        let lines = side.physical_lines.unwrap_or(0);
        return vec![(
            String::new(),
            json!({"value": lines, "unit": rule.unit, "range": {"start": 1, "end": lines}}),
        )];
    }

    let Some(measured) = &side.measured else {
        return Vec::new();
    };
    let mut values: Vec<(String, Value)> = Vec::new();
    let mut set =
        |symbol: &str, value: Value| match values.iter_mut().find(|(name, _)| name == symbol) {
            Some(slot) => slot.1 = value,
            None => values.push((symbol.to_owned(), value)),
        };
    for function in &measured.functions {
        let range = json!({"start": function.start, "end": function.end});
        if rule.id == "tarpit.f.function_length" {
            set(
                &function.symbol,
                json!({"value": function.lines, "unit": rule.unit, "range": range}),
            );
        } else if let Some(nesting) = function.nesting {
            set(
                &function.symbol,
                json!({"value": nesting, "unit": rule.unit, "range": range, "deepest_line": function.nesting_line}),
            );
        }
    }
    if rule.id == "tarpit.f.nesting_depth" {
        set(
            "{main}",
            json!({
                "value": measured.main_nesting,
                "unit": rule.unit,
                "range": {"start": 1, "end": measured.physical_lines},
                "deepest_line": measured.main_nesting_line,
            }),
        );
    }
    values
}

fn change(
    rule: &Rule,
    before: Option<i64>,
    after: Option<i64>,
    both_known: bool,
) -> Option<&'static str> {
    let threshold = rule.threshold;
    let was = before.is_some_and(|value| value > threshold);
    let is = after.is_some_and(|value| value > threshold);

    if !was && !is {
        None
    } else if !both_known {
        Some("unknown")
    } else if !was {
        Some("introduced")
    } else if !is {
        Some("resolved")
    } else if after > before {
        Some("worsened")
    } else if after < before {
        Some("improved")
    } else {
        Some("preexisting")
    }
}

fn code_lines(sides: &BTreeMap<String, Side>) -> BTreeMap<String, Vec<CodeLine>> {
    sides
        .iter()
        .filter_map(|(path, side)| {
            side.measured
                .as_ref()
                .filter(|_| side.status == SideStatus::Measured)
                .map(|measured| (path.clone(), measured.code_lines.clone()))
        })
        .collect()
}

fn duplicate_measure(group: &Group) -> Value {
    let first = &group.occurrences[0];
    let occurrences: Vec<Value> = group
        .occurrences
        .iter()
        .map(|place| json!({"path": place.path, "start": place.start, "end": place.end}))
        .collect();

    json!({
        "value": group.lines,
        "unit": rule("tarpit.f.duplicate_block").unit,
        "range": {"start": first.start, "end": first.end},
        "digest": group.digest,
        "occurrences": occurrences,
    })
}

fn duplicate_observations(sides: &Sides) -> (Vec<Value>, bool) {
    let rule = rule("tarpit.f.duplicate_block");
    let before = duplicates::find(&code_lines(&sides.0));
    let after = duplicates::find(&code_lines(&sides.1));
    let both_known =
        unknown_paths(rule.id, sides).is_empty() && !before.truncated && !after.truncated;
    let was: Vec<(String, Value)> = before
        .groups
        .iter()
        .map(|group| (group.digest.clone(), duplicate_measure(group)))
        .collect();
    let is: Vec<(String, Value)> = after
        .groups
        .iter()
        .map(|group| (group.digest.clone(), duplicate_measure(group)))
        .collect();
    let find = |list: &[(String, Value)], digest: &str| -> Option<Value> {
        list.iter()
            .find(|(key, _)| key == digest)
            .map(|(_, value)| value.clone())
    };

    let mut digests: Vec<&str> = Vec::new();
    for (digest, _) in was.iter().chain(is.iter()) {
        if !digests.contains(&digest.as_str()) {
            digests.push(digest);
        }
    }

    let mut observations = Vec::new();
    for digest in digests {
        let before_value = find(&was, digest);
        let after_value = find(&is, digest);
        let places = |value: &Option<Value>| {
            value
                .as_ref()
                .and_then(|value| value["occurrences"].as_array().map(Vec::len))
                .unwrap_or(0)
        };
        let (was_places, is_places) = (places(&before_value), places(&after_value));
        let change = if !both_known {
            "unknown"
        } else if was_places == 0 {
            "introduced"
        } else if is_places == 0 {
            "resolved"
        } else if is_places > was_places {
            "worsened"
        } else if is_places < was_places {
            "improved"
        } else {
            "preexisting"
        };
        let path = after_value
            .as_ref()
            .or(before_value.as_ref())
            .and_then(|value| value["occurrences"][0]["path"].as_str())
            .unwrap_or_default()
            .to_owned();
        observations.push(observation(
            rule,
            &path,
            None,
            before_value,
            after_value,
            change,
            if both_known { "complete" } else { "partial" },
            &sides.0[&path],
            &sides.1[&path],
        ));
    }

    (observations, before.truncated || after.truncated)
}

#[allow(clippy::too_many_arguments)]
fn observation(
    rule: &Rule,
    path: &str,
    symbol: Option<&str>,
    before: Option<Value>,
    after: Option<Value>,
    change: &str,
    coverage: &str,
    before_side: &Side,
    after_side: &Side,
) -> Value {
    let snapshot = json!({"before": before_side.digest, "after": after_side.digest});
    let strip = |value: Option<Value>| -> Value {
        match value {
            Some(Value::Object(mut map)) => {
                map.shift_remove("digest");
                Value::Object(map)
            }
            _ => Value::Null,
        }
    };
    let before = strip(before);
    let after = strip(after);
    let id_input = json!([rule.id, rule.version, path, symbol, snapshot, before, after]);
    let digest = format!(
        "{:x}",
        Sha256::digest(php_encode(&id_input, false).as_bytes())
    );

    let mut observation = Map::new();
    observation.insert("id".into(), json!(format!("f-{}", &digest[..16])));
    observation.insert("rule_id".into(), json!(rule.id));
    observation.insert("rule_version".into(), json!(rule.version));
    observation.insert("evidence".into(), json!(rule.evidence));
    observation.insert("path".into(), json!(path));
    observation.insert("symbol".into(), json!(symbol));
    observation.insert("before".into(), before);
    observation.insert("after".into(), after);
    observation.insert(
        "threshold".into(),
        json!({"operator": ">", "value": rule.threshold}),
    );
    observation.insert("change".into(), json!(change));
    observation.insert("coverage".into(), json!(coverage));
    observation.insert("method".into(), json!(rule.method));
    observation.insert("snapshot".into(), snapshot);
    Value::Object(observation)
}

fn sorted(mut observations: Vec<Value>) -> Vec<Value> {
    let order = |id: &str| RULES.iter().position(|rule| rule.id == id).unwrap_or(0);
    let start = |observation: &Value| {
        let side = if observation["after"].is_null() {
            &observation["before"]
        } else {
            &observation["after"]
        };
        side["range"]["start"].as_i64().unwrap_or(0)
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().as_bytes().to_vec();
    observations.sort_by(|left, right| {
        text(&left["path"])
            .cmp(&text(&right["path"]))
            .then(
                order(left["rule_id"].as_str().unwrap_or_default())
                    .cmp(&order(right["rule_id"].as_str().unwrap_or_default())),
            )
            .then(start(left).cmp(&start(right)))
            .then(text(&left["symbol"]).cmp(&text(&right["symbol"])))
            .then(text(&left["id"]).cmp(&text(&right["id"])))
    });
    observations
}

/// Whether a side supplies a rule's values. An absent file is known to have none.
pub fn known(rule: &str, side: &Side) -> bool {
    side.status == SideStatus::Absent
        || if rule == "tarpit.f.file_length" {
            side.physical_lines.is_some()
        } else {
            side.status == SideStatus::Measured
        }
}

pub fn unknown_paths(rule: &str, sides: &Sides) -> Vec<String> {
    let mut unknown: Vec<String> = sides
        .1
        .iter()
        .filter(|(path, after)| !known(rule, &sides.0[*path]) || !known(rule, after))
        .map(|(path, _)| path.clone())
        .collect();
    unknown.sort();
    unknown
}
