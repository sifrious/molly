//! `coverage`, ported from `src/Seams/SeamCoverage.php`.
//!
//! Projects every catalogue row into one cell per language, with the five coverage checks,
//! behavior families and work queues. The catalogue and coverage files are read by
//! [`molly_seams::packs`]; this module reads nothing and infers no equivalence. Values are the
//! JSON the files hold after `json_decode($text, true)`, so an empty object is an empty list.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use molly_seams::SeamError;
use molly_seams::packs::{self, canonical, encode_plain, sha256_hex};
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::php_json::php_assoc;
use crate::server::MollyConfig;

const SCHEMA_VERSION: i64 = 1;
const CATALOGUE_SCHEMA_VERSION: i64 = 1;
const VERSION: &str = "seam-coverage-2";
const LANGUAGES: [(&str, &str); 4] = [
    ("php", "PHP"),
    ("rust", "Rust"),
    ("go", "Go"),
    ("java", "Java"),
];
const PLATFORMS: [&str; 6] = ["any", "android", "ios", "linux", "macos", "windows"];
const DISPOSITIONS: [&str; 6] = [
    "native",
    "composed",
    "partial",
    "no_equivalent",
    "not_applicable",
    "unknown",
];
const ACTIONS: [&str; 4] = ["review", "adjudicate", "implement", "verify"];
const CHECKS: [&str; 5] = [
    "omissions",
    "duplicate_ids",
    "drift",
    "unsupported_values",
    "stale_evidence",
];
const EVIDENCE_STATUSES: [&str; 4] = ["PASS", "FAIL", "BLOCKED", "NOT_RUN"];
const ROW_FIELDS: [&str; 5] = [
    "source_guide_id",
    "name",
    "labels",
    "upstream_test",
    "fixtures_and_cases",
];
const CLAIMS: [&str; 3] = ["native", "composed", "partial"];
const MAPPING: [&str; 3] = ["mapped", "candidate", "unmapped"];
const AVAILABILITY: [&str; 2] = ["executable", "pending_adapter"];
const IMPLEMENTATION: [&str; 3] = ["executable", "pending_adapter", "not_implemented"];
const VERIFICATION: [&str; 2] = ["NOT_RUN", "covered_by_local_fixture_tests"];
const ROW_REQUIRED: [&str; 11] = [
    "source_guide_id",
    "name",
    "parent",
    "generator",
    "verification",
    "labels",
    "availability",
    "guide_url",
    "upstream_test",
    "fixtures_and_cases",
    "verification_state",
];
const CELL_FIELDS: [&str; 10] = [
    "id",
    "owner",
    "decided_in",
    "disposition",
    "rationale",
    "native_capability",
    "upstream_reference",
    "evidence_gap",
    "variant",
    "recorded_against",
];
const VARIANT_FIELDS: [&str; 4] = ["framework", "runtime", "version", "platforms"];
const RECORD_FIELDS: [&str; 12] = [
    "id",
    "language",
    "framework",
    "status",
    "revision",
    "command",
    "exit_code",
    "artifact_sha256",
    "invariants",
    "steps",
    "blocker",
    "limitation",
];
const REVISION_FIELDS: [&str; 7] = [
    "pack",
    "pack_version",
    "pack_sha256",
    "contract_sha256",
    "invariants_sha256",
    "packages",
    "php",
];
const CONFORMANCE_SCHEMA_VERSION: i64 = 1;
const CATALOGUE: &str = "resources/seams/catalogue.json";
const COVERAGE: &str = "resources/seams/coverage.json";
const CORE_PACKAGE: &str = "laravel/framework";

type Obj = Map<String, Value>;

/// PHP's `strnatcmp`, for the identifiers the projection sorts.
fn strnatcmp(left: &str, right: &str) -> Ordering {
    let (a, b) = (left.as_bytes(), right.as_bytes());
    if a.is_empty() || b.is_empty() {
        return a.len().cmp(&b.len());
    }
    let digit = |bytes: &[u8], at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let (mut i, mut j) = (0usize, 0usize);
    loop {
        let mut ca = a.get(i).copied().unwrap_or(0);
        let mut cb = b.get(j).copied().unwrap_or(0);
        while ca == b'0' && i + 1 < a.len() && digit(a, i + 1) {
            i += 1;
            ca = a[i];
        }
        while cb == b'0' && j + 1 < b.len() && digit(b, j + 1) {
            j += 1;
            cb = b[j];
        }
        while ca.is_ascii_whitespace() {
            i += 1;
            ca = a.get(i).copied().unwrap_or(0);
        }
        while cb.is_ascii_whitespace() {
            j += 1;
            cb = b.get(j).copied().unwrap_or(0);
        }
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let fractional = ca == b'0' || cb == b'0';
            let mut bias = Ordering::Equal;
            let result = loop {
                let (da, db) = (digit(a, i), digit(b, j));
                if fractional {
                    match (da, db) {
                        (false, false) => break Ordering::Equal,
                        (false, true) => break Ordering::Less,
                        (true, false) => break Ordering::Greater,
                        _ => match a[i].cmp(&b[j]) {
                            Ordering::Equal => {}
                            other => break other,
                        },
                    }
                } else {
                    match (da, db) {
                        (false, false) => break bias,
                        (false, true) => break Ordering::Less,
                        (true, false) => break Ordering::Greater,
                        _ => {
                            if bias == Ordering::Equal {
                                bias = a[i].cmp(&b[j]);
                            }
                        }
                    }
                }
                i += 1;
                j += 1;
            };
            if result != Ordering::Equal {
                return result;
            }
            if i >= a.len() && j >= b.len() {
                return Ordering::Equal;
            } else if i >= a.len() {
                return Ordering::Less;
            } else if j >= b.len() {
                return Ordering::Greater;
            }
            ca = a[i];
            cb = b[j];
        }
        if ca != cb {
            return ca.cmp(&cb);
        }
        i += 1;
        j += 1;
        if i >= a.len() && j >= b.len() {
            return Ordering::Equal;
        } else if i >= a.len() {
            return Ordering::Less;
        } else if j >= b.len() {
            return Ordering::Greater;
        }
    }
}

fn is_array(value: &Value) -> bool {
    matches!(value, Value::Array(_) | Value::Object(_))
}

/// `$value[$key] ?? null`.
fn at(value: &Value, key: &str) -> Value {
    value
        .as_object()
        .and_then(|map| map.get(key))
        .cloned()
        .unwrap_or(Value::Null)
}

fn string_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .as_object()
        .and_then(|map| map.get(key))
        .and_then(Value::as_str)
}

/// `is_string($value) && trim($value) !== ''`.
fn text(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| !php_trim(text).is_empty())
}

fn php_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
}

fn issue(value: &Value) -> bool {
    let shape = Regex::new(r"^[A-Z][A-Z0-9]*-[0-9]+$").expect("issue regex");
    value.as_str().is_some_and(|text| shape.is_match(text))
}

/// `SeamCoverage::package`: the text after the first `package:` label.
fn package(row: &Value) -> Option<String> {
    let labels = row.get("labels")?.as_array()?;
    labels
        .iter()
        .filter_map(Value::as_str)
        .find(|label| label.starts_with("package:"))
        .map(|label| label["package:".len()..].to_owned())
}

/// `array_keys($value)` for an array or object.
fn keys_of(value: &Value) -> Vec<String> {
    match value {
        Value::Object(map) => map.keys().cloned().collect(),
        Value::Array(items) => (0..items.len()).map(|index| index.to_string()).collect(),
        _ => Vec::new(),
    }
}

fn values_of(value: &Value) -> Vec<Value> {
    match value {
        Value::Object(map) => map.values().cloned().collect(),
        Value::Array(items) => items.clone(),
        _ => Vec::new(),
    }
}

fn entries_of(value: &Value) -> Vec<(String, Value)> {
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, item)| (key.clone(), item.clone()))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, item)| (index.to_string(), item.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

fn digest(value: &Value) -> Result<String, SeamError> {
    Ok(sha256_hex(encode_plain(value)?.as_bytes()))
}

/// `SeamCoverage::rowDigest`.
pub fn row_digest(row: &Value) -> Result<String, SeamError> {
    let mut kept = Obj::new();
    if let Some(map) = row.as_object() {
        for (key, value) in map {
            if ROW_FIELDS.contains(&key.as_str()) {
                kept.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(sha256_hex(canonical(&Value::Object(kept))?.as_bytes()))
}

/// The path of a URL as `parse_url($url, PHP_URL_PATH)` reads it.
fn url_path(url: &str) -> &str {
    let rest = match url.split_once("://") {
        Some((_, after)) => after.find('/').map_or("", |slash| &after[slash..]),
        None => url,
    };
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    &rest[..end]
}

struct Finding {
    id: String,
    reason: String,
    expected: Value,
    observed: Value,
}

struct Projector {
    findings: Vec<Vec<Finding>>,
    refused: HashSet<String>,
}

fn language_name(language: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .find(|(key, _)| *key == language)
        .map(|(_, name)| *name)
}

fn strings(list: &[&str]) -> Value {
    json!(list)
}

fn in_strings(value: &Value, allowed: &[&str]) -> bool {
    value.as_str().is_some_and(|text| allowed.contains(&text))
}

impl Projector {
    fn find(&mut self, check: &str, id: &str, reason: &str, expected: Value, observed: Value) {
        let index = CHECKS.iter().position(|name| *name == check).unwrap_or(0);
        self.findings[index].push(Finding {
            id: id.to_owned(),
            reason: reason.to_owned(),
            expected,
            observed,
        });
    }

    fn gone(&mut self, id: &str, row: &str) {
        if !self.refused.contains(row) {
            let observed = if row == id { Value::Null } else { json!(row) };
            self.find("drift", id, "removed_or_renamed", Value::Null, observed);
        }
    }

    /// Keeps each catalogue row the projection can read, naturally sorted by ID.
    fn rows(&mut self, entries: &Value) -> Result<(Obj, HashMap<String, String>), SeamError> {
        let mut rows: Vec<(String, Value)> = Vec::new();
        let mut digests = HashMap::new();
        for (position, row) in entries_of(entries) {
            let id = string_at(&row, "source_guide_id")
                .map_or_else(|| format!("catalogue#{position}"), str::to_owned);
            let missing: Vec<&str> = if is_array(&row) {
                ROW_REQUIRED
                    .iter()
                    .copied()
                    .filter(|field| {
                        if *field == "labels" {
                            let labels = at(&row, "labels");
                            !matches!(&labels, Value::Array(items) if items.iter().all(Value::is_string))
                                || package(&row).is_none()
                        } else {
                            string_at(&row, field).is_none()
                        }
                    })
                    .collect()
            } else {
                ROW_REQUIRED.to_vec()
            };
            if !missing.is_empty() {
                self.find(
                    "unsupported_values",
                    &id,
                    "field_missing",
                    Value::Null,
                    json!(missing),
                );
                self.refused.insert(id);
                continue;
            }
            if rows.iter().any(|(existing, _)| *existing == id) {
                self.find(
                    "duplicate_ids",
                    &id,
                    "catalogue_duplicate",
                    Value::Null,
                    Value::Null,
                );
                continue;
            }
            for (field, allowed) in [
                ("availability", &AVAILABILITY[..]),
                ("verification_state", &VERIFICATION[..]),
            ] {
                if !in_strings(&row[field], allowed) {
                    self.find(
                        "unsupported_values",
                        &id,
                        &format!("{field}_unsupported"),
                        strings(allowed),
                        row[field].clone(),
                    );
                }
            }
            digests.insert(id.clone(), row_digest(&row)?);
            rows.push((id, row));
        }
        rows.sort_by(|a, b| strnatcmp(&a.0, &b.0));
        Ok((rows.into_iter().collect(), digests))
    }

    /// Indexes a stored list by its `id` field. A repeated ID is reported and the first entry is kept.
    fn index(&mut self, entries: &Value, kind: &str) -> Obj {
        let mut index = Obj::new();
        for (position, entry) in entries_of(entries) {
            match string_at(&entry, "id") {
                None => self.find(
                    "unsupported_values",
                    &format!("{kind}#{position}"),
                    "field_missing",
                    Value::Null,
                    json!(["id"]),
                ),
                Some(id) if index.contains_key(id) => self.find(
                    "duplicate_ids",
                    id,
                    &format!("{kind}_duplicate"),
                    Value::Null,
                    Value::Null,
                ),
                Some(id) => {
                    index.insert(id.to_owned(), entry.clone());
                }
            }
        }
        index
    }

    /// Reads a non-empty family or platform list. One refused value refuses the whole list.
    fn values(
        &mut self,
        id: &str,
        values: &Value,
        allowed: &[String],
        kind: &str,
    ) -> Option<Vec<String>> {
        let list = match values {
            Value::Array(items) if !items.is_empty() => items,
            _ => {
                self.find(
                    "omissions",
                    id,
                    &format!("no_{kind}"),
                    Value::Null,
                    values.clone(),
                );
                return None;
            }
        };
        let mut refused = false;
        for (position, value) in list.iter().enumerate() {
            if !value
                .as_str()
                .is_some_and(|text| allowed.iter().any(|name| name == text))
            {
                let reason = if kind == "family" {
                    "family_undefined"
                } else {
                    "platform_unsupported"
                };
                self.find(
                    "unsupported_values",
                    id,
                    reason,
                    json!(allowed),
                    value.clone(),
                );
                refused = true;
            } else if list[..position].contains(value) {
                self.find(
                    "duplicate_ids",
                    id,
                    &format!("{kind}_repeated"),
                    Value::Null,
                    value.clone(),
                );
                refused = true;
            }
        }
        if kind == "platform" && list.iter().any(|value| value == "any") && list.len() > 1 {
            self.find(
                "unsupported_values",
                id,
                "platform_contradictory",
                json!(["any"]),
                values.clone(),
            );
            refused = true;
        }
        if refused {
            None
        } else {
            Some(
                list.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            )
        }
    }

    fn platforms(&mut self, entries: &Obj, rows: &Obj) -> HashMap<String, Vec<String>> {
        let mut packages: Vec<String> = Vec::new();
        for row in rows.values() {
            if let Some(name) = package(row)
                && !packages.contains(&name)
            {
                packages.push(name);
            }
        }
        let allowed: Vec<String> = PLATFORMS.iter().map(|name| (*name).to_owned()).collect();
        let mut platforms = HashMap::new();
        for (name, entry) in entries {
            if !packages.contains(name) {
                self.find(
                    "drift",
                    name,
                    "removed_or_renamed",
                    Value::Null,
                    Value::Null,
                );
                continue;
            }
            let found = self
                .values(name, &at(entry, "platforms"), &allowed, "platform")
                .unwrap_or_default();
            platforms.insert(name.clone(), found);
        }
        for name in &packages {
            if !entries.contains_key(name) {
                self.find("omissions", name, "no_platform", Value::Null, Value::Null);
            }
        }
        platforms
    }

    fn seams(
        &mut self,
        entries: &Obj,
        rows: &Obj,
        digests: &HashMap<String, String>,
        families: &Obj,
    ) -> Vec<(String, Vec<String>)> {
        let mut seams: Vec<(String, Vec<String>)> = Vec::new();
        let family_ids: Vec<String> = families.keys().cloned().collect();
        for (id, entry) in entries {
            if !rows.contains_key(id) {
                self.gone(id, id);
                continue;
            }
            let found = self
                .values(id, &at(entry, "families"), &family_ids, "family")
                .unwrap_or_default();
            seams.push((id.clone(), found));
            let current = &digests[id];
            if at(entry, "row_sha256") != json!(current) {
                self.find(
                    "stale_evidence",
                    id,
                    "row_changed",
                    at(entry, "row_sha256"),
                    json!(current),
                );
            }
        }
        for id in rows.keys() {
            if !entries.contains_key(id) {
                self.find("omissions", id, "not_adjudicated", Value::Null, Value::Null);
            }
        }
        for family in &family_ids {
            if !seams.iter().any(|(_, members)| members.contains(family)) {
                self.find("drift", family, "family_unused", Value::Null, Value::Null);
            }
        }
        seams.sort_by(|a, b| strnatcmp(&a.0, &b.0));
        seams
    }

    /// Bundled packs by the catalogue row they implement, sorted by pack ID.
    fn packs(&mut self, packs: &[Value], rows: &Obj) -> HashMap<String, Vec<Value>> {
        let mut sorted: Vec<&Value> = packs.iter().collect();
        sorted.sort_by(|a, b| {
            string_at(a, "id")
                .unwrap_or_default()
                .as_bytes()
                .cmp(string_at(b, "id").unwrap_or_default().as_bytes())
        });
        let mut by_row: HashMap<String, Vec<Value>> = HashMap::new();
        for pack in sorted {
            let id = string_at(pack, "id").unwrap_or_default();
            let row_id = string_at(pack, "source_guide_id").unwrap_or_default();
            let Some(row) = rows.get(row_id) else {
                self.gone(id, row_id);
                continue;
            };
            let expected = package(row);
            if pack.get("package").and_then(Value::as_str) != expected.as_deref() {
                self.find(
                    "drift",
                    id,
                    "pack_package_mismatch",
                    json!(expected),
                    at(pack, "package"),
                );
                continue;
            }
            let steps = match at(pack, "steps") {
                Value::Null => json!([]),
                other => other,
            };
            by_row.entry(row_id.to_owned()).or_default().push(json!({
                "id": id, "versions": at(pack, "versions"), "pack_version": at(pack, "pack_version"), "steps": steps,
                "digest": at(pack, "digest"), "conformance": at(pack, "conformance"),
                "conformance_error": at(pack, "conformance_error"),
            }));
        }
        by_row
    }

    /// Validates stored adjudications. A refused one is reported and never used.
    fn cells(
        &mut self,
        entries: &Obj,
        rows: &Obj,
        digests: &HashMap<String, String>,
    ) -> HashMap<String, Value> {
        let mut cells = HashMap::new();
        let platform_names: Vec<String> = PLATFORMS.iter().map(|name| (*name).to_owned()).collect();
        for (id, cell) in entries {
            let mut parts = id.splitn(2, '/');
            let seam = parts.next().unwrap_or_default().to_owned();
            let language = parts.next().map(str::to_owned);
            let variant = at(cell, "variant");
            let cell_keys = keys_of(cell);
            let mut missing: Vec<String> = CELL_FIELDS
                .iter()
                .filter(|field| !cell_keys.iter().any(|key| key == **field))
                .map(|f| (*f).to_owned())
                .collect();
            if is_array(&variant) {
                let variant_keys = keys_of(&variant);
                missing.extend(
                    VARIANT_FIELDS
                        .iter()
                        .filter(|field| !variant_keys.iter().any(|key| key == **field))
                        .map(|field| format!("variant.{field}")),
                );
            }
            let reference = at(cell, "upstream_reference");
            let disposition = at(cell, "disposition");
            let claim = in_strings(&disposition, &CLAIMS);
            let gap = text(&at(cell, "evidence_gap"));
            let problems: Vec<&str> = [
                (
                    "language_unsupported",
                    language.as_deref().and_then(language_name).is_none(),
                ),
                ("field_missing", !missing.is_empty()),
                (
                    "disposition_unsupported",
                    !in_strings(&disposition, &DISPOSITIONS),
                ),
                ("owner_invalid", !issue(&at(cell, "owner"))),
                ("decided_in_invalid", !issue(&at(cell, "decided_in"))),
                ("rationale_missing", !text(&at(cell, "rationale"))),
                ("reference_required", claim && reference.is_null()),
                (
                    "reference_invalid",
                    !reference.is_null()
                        && !reference
                            .as_str()
                            .is_some_and(|text| text.starts_with("https://")),
                ),
                ("variant_required", claim && variant.is_null()),
                ("variant_invalid", !variant.is_null() && !is_array(&variant)),
                (
                    "gap_required",
                    !gap && (reference.is_null()
                        || at(cell, "native_capability").is_null()
                        || at(&variant, "version").is_null()),
                ),
            ]
            .into_iter()
            .filter_map(|(reason, failed)| failed.then_some(reason))
            .collect();
            for reason in &problems {
                let observed = if *reason == "field_missing" {
                    json!(missing)
                } else {
                    Value::Null
                };
                self.find("unsupported_values", id, reason, Value::Null, observed);
            }
            let platforms: Option<Vec<String>> = if is_array(&variant) {
                self.values(id, &at(&variant, "platforms"), &platform_names, "platform")
            } else {
                Some(Vec::new())
            };
            if !rows.contains_key(&seam) {
                self.gone(id, &seam);
                continue;
            }
            if !problems.is_empty() || platforms.is_none() {
                continue;
            }
            let current = &digests[&seam];
            if at(cell, "recorded_against") != json!(current) {
                self.find(
                    "stale_evidence",
                    id,
                    "row_changed",
                    at(cell, "recorded_against"),
                    json!(current),
                );
            }
            cells.insert(id.clone(), cell.clone());
        }
        cells
    }

    /// Reads each bundled pack's conformance file into records by catalogue row and language.
    fn evidence(
        &mut self,
        packs: &HashMap<String, Vec<Value>>,
        rows: &Obj,
    ) -> HashMap<String, Vec<Value>> {
        let mut evidence: HashMap<String, Vec<Value>> = HashMap::new();
        let mut order: Vec<&String> = packs.keys().collect();
        order.sort_by(|a, b| strnatcmp(a, b));
        // PHP walks `$packs` in the order `packs()` built it: the pack ID order of the first pack of each row.
        let mut walk: Vec<(&String, &Value)> = Vec::new();
        for row in &order {
            for pack in &packs[*row] {
                walk.push((row, pack));
            }
        }
        walk.sort_by(|a, b| {
            string_at(a.1, "id")
                .unwrap_or_default()
                .as_bytes()
                .cmp(string_at(b.1, "id").unwrap_or_default().as_bytes())
        });
        let sha_shape = Regex::new(r"^[a-f0-9]{64}$").expect("sha regex");
        for (row, pack) in walk {
            let pack_id = string_at(pack, "id").unwrap_or_default().to_owned();
            if let Some(error) = pack
                .get("conformance_error")
                .filter(|error| !error.is_null())
            {
                self.find(
                    "unsupported_values",
                    &pack_id,
                    "conformance_invalid",
                    json!("a JSON object"),
                    error.clone(),
                );
                continue;
            }
            let file = at(pack, "conformance");
            if file.is_null() {
                continue;
            }
            if file.get("schema_version").and_then(Value::as_i64)
                != Some(CONFORMANCE_SCHEMA_VERSION)
            {
                self.find(
                    "unsupported_values",
                    &pack_id,
                    "conformance_schema_unsupported",
                    json!(CONFORMANCE_SCHEMA_VERSION),
                    at(&file, "schema_version"),
                );
                continue;
            }
            if string_at(&file, "source_guide_id") != Some(row.as_str()) {
                self.find(
                    "drift",
                    &pack_id,
                    "conformance_row_mismatch",
                    json!(row),
                    at(&file, "source_guide_id"),
                );
                continue;
            }
            let malformed = malformed(&file);
            if !malformed.is_empty() {
                self.find(
                    "unsupported_values",
                    &pack_id,
                    "conformance_invalid",
                    Value::Null,
                    json!(malformed),
                );
                continue;
            }
            let (Ok(contract), Ok(statements)) = (
                canonical(&file["contract"]).map(|t| sha256_hex(t.as_bytes())),
                canonical(&file["invariants"]).map(|t| sha256_hex(t.as_bytes())),
            ) else {
                continue;
            };
            let invariants: Vec<String> = values_of(&file["invariants"])
                .iter()
                .filter_map(|item| string_at(item, "id").map(str::to_owned))
                .collect();
            let mut seen: HashSet<String> = HashSet::new();
            for (position, record) in entries_of(&file["variants"]) {
                let mut record = record;
                let record_id = match string_at(&record, "id") {
                    Some(name) => format!("{pack_id}/{name}"),
                    None => {
                        if let Some(map) = record.as_object_mut() {
                            map.remove("id");
                        }
                        format!("{pack_id}/variant#{position}")
                    }
                };
                if !seen.insert(record_id.clone()) {
                    self.find(
                        "duplicate_ids",
                        &record_id,
                        "evidence_duplicate",
                        Value::Null,
                        Value::Null,
                    );
                    continue;
                }
                let status = at(&record, "status");
                let language = at(&record, "language");
                let executed = in_strings(&status, &["PASS", "FAIL"]);
                let revision = at(&record, "revision");
                let revision = if is_array(&revision) {
                    Some(revision)
                } else {
                    None
                };
                let named = at(&record, "invariants");
                let named = if is_array(&named) { Some(named) } else { None };
                let record_keys = keys_of(&record);
                let missing: Vec<&str> = RECORD_FIELDS
                    .iter()
                    .copied()
                    .filter(|field| !record_keys.iter().any(|key| key == field))
                    .collect();
                let revision_keys = revision.as_ref().map(keys_of).unwrap_or_default();
                let artifact = at(&record, "artifact_sha256");
                let steps = at(&record, "steps");
                let pack_steps: Vec<String> = values_of(&at(pack, "steps"))
                    .iter()
                    .filter_map(|step| step.as_str().map(str::to_owned))
                    .collect();
                let php_executable = language.as_str() == Some("php")
                    && string_at(&rows[row.as_str()], "availability") == Some("executable");
                let passed = passed_steps(&steps);
                let problems: Vec<&str> = [
                    ("field_missing", !missing.is_empty()),
                    (
                        "language_unsupported",
                        !language
                            .as_str()
                            .is_some_and(|name| language_name(name).is_some()),
                    ),
                    (
                        "evidence_status_unsupported",
                        !in_strings(&status, &EVIDENCE_STATUSES),
                    ),
                    (
                        "blocker_required",
                        !executed && !text(&at(&record, "blocker")),
                    ),
                    ("limitation_missing", !text(&at(&record, "limitation"))),
                    (
                        "evidence_incomplete",
                        executed
                            && (revision.is_none()
                                || REVISION_FIELDS
                                    .iter()
                                    .any(|field| !revision_keys.iter().any(|key| key == field))
                                || !at(&record, "command").is_string()
                                || !at(&record, "exit_code").is_i64()
                                || !artifact
                                    .as_str()
                                    .is_some_and(|hash| sha_shape.is_match(hash))
                                || !is_array(&steps)
                                || values_of(&steps).is_empty()
                                || named
                                    .as_ref()
                                    .is_some_and(|list| values_of(list).is_empty())),
                    ),
                    (
                        "invariant_undefined",
                        match &named {
                            None => true,
                            Some(list) => values_of(list).iter().any(|item| {
                                !item.as_str().is_some_and(|name| {
                                    invariants.iter().any(|known| known == name)
                                })
                            }),
                        },
                    ),
                    ("executed_without_adapter", executed && !php_executable),
                    (
                        "revision_pack_mismatch",
                        executed
                            && revision.as_ref().map(|r| at(r, "pack")) != Some(json!(pack_id)),
                    ),
                    (
                        "pack_version_mismatch",
                        executed
                            && revision
                                .as_ref()
                                .map_or(Value::Null, |r| at(r, "pack_version"))
                                != at(pack, "pack_version"),
                    ),
                    (
                        "framework_version_mismatch",
                        executed
                            && language.as_str() == Some("php")
                            && !same_laravel_major(
                                &at(&record, "id"),
                                &revision.as_ref().map_or(Value::Null, |r| at(r, "packages")),
                            ),
                    ),
                    (
                        "pass_exit_nonzero",
                        status.as_str() == Some("PASS")
                            && at(&record, "exit_code").as_i64() != Some(0),
                    ),
                    (
                        "steps_incomplete",
                        status.as_str() == Some("PASS")
                            && pack_steps.iter().any(|step| !passed.contains(step)),
                    ),
                ]
                .into_iter()
                .filter_map(|(reason, failed)| failed.then_some(reason))
                .collect();
                for reason in &problems {
                    let observed = if *reason == "field_missing" {
                        json!(missing)
                    } else {
                        Value::Null
                    };
                    self.find(
                        "unsupported_values",
                        &record_id,
                        reason,
                        Value::Null,
                        observed,
                    );
                }
                if !problems.is_empty() {
                    continue;
                }
                let mut stale = false;
                if executed {
                    let revision = revision.unwrap_or(Value::Null);
                    for (key, current, reason) in [
                        ("pack_sha256", at(pack, "digest"), "pack_changed"),
                        ("contract_sha256", json!(contract), "contract_changed"),
                        ("invariants_sha256", json!(statements), "invariants_changed"),
                    ] {
                        if at(&revision, key) != current {
                            self.find(
                                "stale_evidence",
                                &record_id,
                                reason,
                                at(&revision, key),
                                current,
                            );
                            stale = true;
                        }
                    }
                }
                let mut kept = record.as_object().cloned().unwrap_or_default();
                kept.insert("pack".to_owned(), json!(pack_id));
                kept.insert("stale".to_owned(), json!(stale));
                let language = language.as_str().unwrap_or_default();
                evidence
                    .entry(format!("{row}/{language}"))
                    .or_default()
                    .push(Value::Object(kept));
            }
        }
        for records in evidence.values_mut() {
            records.sort_by(|a, b| {
                let key = |value: &Value| {
                    (
                        string_at(value, "id").unwrap_or_default().to_owned(),
                        string_at(value, "pack").unwrap_or_default().to_owned(),
                    )
                };
                let (left, right) = (key(a), key(b));
                left.0
                    .as_bytes()
                    .cmp(right.0.as_bytes())
                    .then(left.1.as_bytes().cmp(right.1.as_bytes()))
            });
        }
        evidence
    }
}

/// The top-level keys of a conformance file whose value does not have the shape Molly reads.
fn malformed(file: &Value) -> Vec<&'static str> {
    let contract = at(file, "contract");
    let invariants = at(file, "invariants");
    let variants = at(file, "variants");
    let mut found = Vec::new();
    if !matches!(&contract, Value::Object(map) if !map.is_empty()) {
        found.push("contract");
    }
    let bad_invariants = match &invariants {
        Value::Array(items) => {
            !items
                .iter()
                .all(|item| is_array(item) && text(&at(item, "id")) && text(&at(item, "statement")))
                || items
                    .iter()
                    .map(|item| at(item, "id").as_str().unwrap_or_default().to_owned())
                    .collect::<HashSet<_>>()
                    .len()
                    != items.len()
        }
        _ => true,
    };
    if bad_invariants {
        found.push("invariants");
    }
    if !matches!(&variants, Value::Array(items) if items.iter().all(is_array)) {
        found.push("variants");
    }
    found
}

/// The step IDs a record's attempts passed.
fn passed_steps(steps: &Value) -> Vec<String> {
    if !is_array(steps) {
        return Vec::new();
    }
    values_of(steps)
        .iter()
        .filter(|step| is_array(step) && string_at(step, "state") == Some("PASS"))
        .filter_map(|step| string_at(step, "step").map(str::to_owned))
        .collect()
}

/// A PHP record's ID names the Laravel major its recorded `laravel/framework` version belongs to.
fn same_laravel_major(id: &Value, packages: &Value) -> bool {
    let version = if is_array(packages) {
        at(packages, "laravel/framework")
    } else {
        Value::Null
    };
    let named = Regex::new(r"^php:laravel-([0-9]+):").expect("id regex");
    let installed = Regex::new(r"^v?([0-9]+)\.").expect("version regex");
    match (id.as_str(), version.as_str()) {
        (Some(id), Some(version)) => match (named.captures(id), installed.captures(version)) {
            (Some(left), Some(right)) => left[1] == right[1],
            _ => false,
        },
        _ => false,
    }
}

struct Context<'a> {
    families: &'a [String],
    platforms: &'a [String],
    pack: Option<&'a Value>,
    owner: &'a Value,
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(true) => "1".to_owned(),
        _ => String::new(),
    }
}

fn variant_id(language: &str, variant: &Value) -> String {
    let part = |key: &str, default: &str| match at(variant, key) {
        Value::Null => default.to_owned(),
        other => scalar_text(&other),
    };
    let platforms = values_of(&at(variant, "platforms"))
        .iter()
        .map(scalar_text)
        .collect::<Vec<_>>()
        .join("+");
    let platforms = if platforms.is_empty() {
        "unspecified".to_owned()
    } else {
        platforms
    };
    [
        language.to_owned(),
        part("framework", "unspecified"),
        part("runtime", "unspecified"),
        part("version", "unpinned"),
        platforms,
    ]
    .join(":")
}

/// A catalogue-derived PHP decision: native when the catalogue pins a PHP upstream test.
fn php_decision(row: &Value, context: &Context<'_>) -> Obj {
    let package = package(row).unwrap_or_default();
    let name = string_at(row, "name").unwrap_or_default();
    let upstream = string_at(row, "upstream_test").unwrap_or_default();
    let guide = string_at(row, "source_guide_id").unwrap_or_default();
    let mut decision = Obj::new();
    decision.insert("owner".to_owned(), at(row, "parent"));
    decision.insert("decided_in".to_owned(), json!(guide));
    decision.insert("upstream_reference".to_owned(), json!(upstream));
    if !url_path(upstream).ends_with(".php") {
        decision.insert("disposition".to_owned(), json!("unknown"));
        decision.insert("native_capability".to_owned(), Value::Null);
        decision.insert("variant".to_owned(), Value::Null);
        decision.insert(
            "rationale".to_owned(),
            json!(format!("The pinned upstream test for {name} is not a PHP file, so the catalogue does not establish a PHP disposition.")),
        );
        decision.insert(
            "evidence_gap".to_owned(),
            json!("A person must record the PHP disposition with a PHP upstream reference."),
        );
        return decision;
    }
    let version = match context.pack.map(|pack| at(pack, "versions")) {
        Some(value) if !value.is_null() => Some(value),
        _ => {
            let blob = Regex::new(r"/blob/([0-9a-f]{40})/").expect("blob regex");
            blob.captures(upstream).map(|found| json!(&found[1]))
        }
    };
    let mut rationale = format!(
        "Catalogue guide {guide} defines {name} in {package} and pins its upstream PHP test."
    );
    if let Some(pack) = context.pack {
        rationale.push_str(&format!(
            " Pack {} supports {package} {}.",
            string_at(pack, "id").unwrap_or_default(),
            scalar_text(&at(pack, "versions"))
        ));
    }
    decision.insert("disposition".to_owned(), json!("native"));
    decision.insert(
        "native_capability".to_owned(),
        json!(format!("{package}: {name}")),
    );
    decision.insert("rationale".to_owned(), json!(rationale));
    decision.insert(
        "evidence_gap".to_owned(),
        if version.is_none() {
            json!("The upstream test URL names no commit and no bundled pack names a version.")
        } else {
            Value::Null
        },
    );
    decision.insert(
        "variant".to_owned(),
        json!({
            "framework": package, "runtime": "php", "version": version.unwrap_or(Value::Null),
            "platforms": context.platforms, "pack": context.pack.map_or(Value::Null, |pack| at(pack, "id")),
        }),
    );
    decision
}

fn unknown_decision(row: &Value, language: &str, owner: &Value) -> Obj {
    let name = language_name(language).unwrap_or_default();
    let row_name = string_at(row, "name").unwrap_or_default();
    let mut decision = Obj::new();
    decision.insert("owner".to_owned(), owner.clone());
    decision.insert("decided_in".to_owned(), Value::Null);
    decision.insert("disposition".to_owned(), json!("unknown"));
    decision.insert("native_capability".to_owned(), Value::Null);
    decision.insert("upstream_reference".to_owned(), Value::Null);
    decision.insert("variant".to_owned(), Value::Null);
    decision.insert(
        "evidence_gap".to_owned(),
        json!(format!("No upstream {name} reference is recorded.")),
    );
    decision.insert(
        "rationale".to_owned(),
        json!(format!("No {name} reference has been reviewed for {row_name}. Molly does not infer an equivalent from the PHP behavior.")),
    );
    decision
}

fn cell(
    row: &Value,
    row_digest: &str,
    language: &str,
    context: &Context<'_>,
    stored: Option<&Value>,
    evidence: &[Value],
) -> Value {
    let php = language == "php";
    let decision: Obj = match stored {
        Some(cell) => cell.as_object().cloned().unwrap_or_default(),
        None if php => php_decision(row, context),
        None => unknown_decision(row, language, context.owner),
    };
    let field = |name: &str| decision.get(name).cloned().unwrap_or(Value::Null);
    let named = field("variant");
    let variant = if named.is_null() {
        Value::Null
    } else {
        json!({
            "id": variant_id(language, &named), "language": language, "framework": at(&named, "framework"),
            "runtime": at(&named, "runtime"), "version": at(&named, "version"), "platforms": at(&named, "platforms"),
            "pack": at(&named, "pack"),
        })
    };
    let implementation = if php {
        at(row, "availability")
    } else {
        json!("not_implemented")
    };
    let verification = if php {
        at(row, "verification_state")
    } else {
        json!("NOT_RUN")
    };
    let stale = stored.is_some_and(|cell| at(cell, "recorded_against") != json!(row_digest));
    let disposition = field("disposition");
    let next: Option<&str> = if stale {
        Some("review")
    } else if disposition == "unknown" {
        Some("adjudicate")
    } else if !in_strings(&disposition, &CLAIMS) {
        None
    } else if implementation != "executable" {
        Some("implement")
    } else if verification == "NOT_RUN" {
        Some("verify")
    } else {
        None
    };
    let tracked = match next {
        None => Value::Null,
        Some(action) if stored.is_none() && php => match action {
            "implement" => at(row, "generator"),
            "verify" => at(row, "verification"),
            _ => at(row, "parent"),
        },
        Some(_) => field("owner"),
    };
    let mapping = if disposition != "unknown" {
        "mapped"
    } else if !variant.is_null() {
        "candidate"
    } else {
        "unmapped"
    };
    let recorded = match stored.map(|cell| at(cell, "recorded_against")) {
        Some(value) if !value.is_null() => value,
        _ if php => json!(row_digest),
        _ => Value::Null,
    };
    let guide = string_at(row, "source_guide_id").unwrap_or_default();
    json!({
        "id": format!("{guide}/{language}"), "source_guide_id": guide, "language": language,
        "families": context.families, "disposition": disposition, "mapping": mapping,
        "implementation": implementation, "verification": verification, "evidence": evidence,
        "owner": field("owner"), "rationale": field("rationale"), "variant": variant,
        "native_capability": field("native_capability"), "upstream_reference": field("upstream_reference"),
        "evidence_gap": field("evidence_gap"), "decided_in": field("decided_in"),
        "source": if stored.is_some() { "adjudication" } else if php { "catalogue" } else { "none" },
        "recorded_against": recorded, "stale": stale, "next_action": next, "tracked_by": tracked,
    })
}

/// Counts values in a fixed key order. A value outside it was already reported and is appended.
fn tally(cells: &[&Value], field: &str, keys: &[&str]) -> Value {
    let mut counts = Obj::new();
    for key in keys {
        counts.insert((*key).to_owned(), json!(0));
    }
    for cell in cells {
        let key = scalar_text(&at(cell, field));
        let current = counts.get(&key).and_then(Value::as_i64).unwrap_or(0);
        counts.insert(key, json!(current + 1));
    }
    Value::Object(counts)
}

fn counts(rows: &Obj, cells: &[Value]) -> Value {
    let core = rows
        .values()
        .filter(|row| package(row).as_deref() == Some(CORE_PACKAGE))
        .count();
    let all: Vec<&Value> = cells.iter().collect();
    let tallies = |cells: &[&Value]| {
        json!({
            "disposition": tally(cells, "disposition", &DISPOSITIONS), "mapping": tally(cells, "mapping", &MAPPING),
            "implementation": tally(cells, "implementation", &IMPLEMENTATION),
            "verification": tally(cells, "verification", &VERIFICATION),
        })
    };
    let mut languages = Obj::new();
    for (language, _) in LANGUAGES {
        let subset: Vec<&Value> = all
            .iter()
            .copied()
            .filter(|cell| string_at(cell, "language") == Some(language))
            .collect();
        languages.insert(language.to_owned(), tallies(&subset));
    }
    let mut counts = Obj::new();
    counts.insert("rows".to_owned(), json!(rows.len()));
    counts.insert("core".to_owned(), json!(core));
    counts.insert("ecosystem".to_owned(), json!(rows.len() - core));
    counts.insert("languages".to_owned(), json!(LANGUAGES.len()));
    counts.insert("cells".to_owned(), json!(cells.len()));
    if let Value::Object(map) = tallies(&all) {
        counts.extend(map);
    }
    counts.insert("by_language".to_owned(), Value::Object(languages));
    Value::Object(counts)
}

fn families(families: &Obj, seams: &[(String, Vec<String>)], cells: &[Value]) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    for (id, family) in families {
        let mut variants: Vec<String> = Vec::new();
        for cell in cells {
            let member = values_of(&cell["families"]).iter().any(|name| name == id);
            if !cell["variant"].is_null() && member {
                let name = scalar_text(&cell["variant"]["id"]);
                if !variants.contains(&name) {
                    variants.push(name);
                }
            }
        }
        variants.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let members: Vec<&String> = seams
            .iter()
            .filter(|(_, list)| list.contains(id))
            .map(|(name, _)| name)
            .collect();
        let primary = seams
            .iter()
            .filter(|(_, list)| list.first() == Some(id))
            .count();
        rows.push(json!({"id": id, "name": at(family, "name"), "seams": members, "primary": primary, "variants": variants}));
    }
    rows.sort_by(|a, b| {
        string_at(a, "id")
            .unwrap_or_default()
            .as_bytes()
            .cmp(string_at(b, "id").unwrap_or_default().as_bytes())
    });
    Value::Array(rows)
}

fn queues(cells: &[Value]) -> Value {
    let mut queues: Vec<(String, Obj)> = Vec::new();
    for cell in cells {
        let Some(action) = cell["next_action"].as_str() else {
            continue;
        };
        let first = cell["families"].get(0).and_then(Value::as_str);
        let language = cell["language"].as_str().unwrap_or_default();
        let key = format!("{}/{language}", first.unwrap_or("unclassified"));
        let position = match queues.iter().position(|(name, _)| *name == key) {
            Some(position) => position,
            None => {
                let mut actions = Obj::new();
                for name in ACTIONS {
                    actions.insert(name.to_owned(), json!(0));
                }
                let mut queue = Obj::new();
                queue.insert("id".to_owned(), json!(key));
                queue.insert(
                    "family".to_owned(),
                    first.map_or(Value::Null, |name| json!(name)),
                );
                queue.insert("language".to_owned(), json!(language));
                queue.insert("actions".to_owned(), Value::Object(actions));
                queue.insert("issues".to_owned(), Value::Object(Obj::new()));
                queue.insert("cells".to_owned(), json!([]));
                queues.push((key.clone(), queue));
                queues.len() - 1
            }
        };
        let queue = &mut queues[position].1;
        if let Some(Value::Object(actions)) = queue.get_mut("actions") {
            let count = actions.get(action).and_then(Value::as_i64).unwrap_or(0);
            actions.insert(action.to_owned(), json!(count + 1));
        }
        let issue = cell["tracked_by"]
            .as_str()
            .unwrap_or("untracked")
            .to_owned();
        if let Some(Value::Object(issues)) = queue.get_mut("issues") {
            let count = issues.get(&issue).and_then(Value::as_i64).unwrap_or(0);
            issues.insert(issue, json!(count + 1));
        }
        if let Some(Value::Array(list)) = queue.get_mut("cells") {
            list.push(cell["id"].clone());
        }
    }
    queues.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    Value::Array(
        queues
            .into_iter()
            .map(|(_, mut queue)| {
                if let Some(Value::Object(issues)) = queue.get("issues") {
                    let mut entries: Vec<(String, Value)> =
                        issues.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    entries.sort_by(|a, b| strnatcmp(&a.0, &b.0));
                    queue.insert(
                        "issues".to_owned(),
                        Value::Object(entries.into_iter().collect()),
                    );
                }
                Value::Object(queue)
            })
            .collect(),
    )
}

fn provenance(
    rows: &Obj,
    digests: &HashMap<String, String>,
    seams: &[(String, Vec<String>)],
    platforms: &HashMap<String, Vec<String>>,
    packs: &HashMap<String, Vec<Value>>,
) -> Value {
    Value::Array(
        rows.values()
            .map(|row| {
                let guide = string_at(row, "source_guide_id").unwrap_or_default();
                let name = package(row).unwrap_or_default();
                let layer = values_of(&at(row, "labels"))
                    .iter()
                    .filter_map(|label| label.as_str().map(str::to_owned))
                    .find(|label| !label.starts_with("package:"))
                    .filter(|label| !label.is_empty() && label != "0");
                let listed = seams.iter().find(|(id, _)| id == guide).map(|(_, list)| list.clone()).unwrap_or_default();
                let pack_ids: Vec<Value> = packs.get(guide).map(|list| list.iter().map(|pack| at(pack, "id")).collect()).unwrap_or_default();
                json!({
                    "id": guide, "name": at(row, "name"), "package": name, "layer": layer,
                    "core": name == CORE_PACKAGE, "guide_url": at(row, "guide_url"), "upstream_test": at(row, "upstream_test"),
                    "tickets": {"parent": at(row, "parent"), "generator": at(row, "generator"), "verification": at(row, "verification")},
                    "packs": pack_ids, "families": listed, "platforms": platforms.get(&name).cloned().unwrap_or_default(),
                    "row_sha256": digests[guide],
                })
            })
            .collect(),
    )
}

/// `SeamCoverage::project`.
pub fn project(
    catalogue: &Value,
    coverage: &Value,
    blob: &str,
    packs: &[Value],
) -> Result<Value, SeamError> {
    let catalogue = php_assoc(catalogue);
    let coverage = php_assoc(coverage);
    let packs: Vec<Value> = packs.iter().map(php_assoc).collect();
    for (file, value, version) in [
        (CATALOGUE, &catalogue, CATALOGUE_SCHEMA_VERSION),
        (COVERAGE, &coverage, SCHEMA_VERSION),
    ] {
        if value.get("schema_version").and_then(Value::as_i64) != Some(version) {
            return Err(SeamError::new(
                "COVERAGE_SCHEMA_UNSUPPORTED",
                "Molly reads one schema version of this file. Review the schema change and migrate the coverage projection before relying on it.",
                file,
            )
            .expected(json!(version))
            .observed(at(value, "schema_version")));
        }
    }
    let mut projector = Projector {
        findings: CHECKS.iter().map(|_| Vec::new()).collect(),
        refused: HashSet::new(),
    };
    let (rows, digests) =
        projector.rows(&catalogue.get("seams").cloned().unwrap_or_else(|| json!([])))?;
    let frozen = match coverage.get("catalogue") {
        Some(value) if is_array(value) => value.clone(),
        _ => json!([]),
    };
    let sha256 = digest(&catalogue)?;
    for (key, observed) in [("sha256", sha256.as_str()), ("blob", blob)] {
        if at(&frozen, key) != json!(observed) {
            projector.find(
                "drift",
                "catalogue",
                &format!("catalogue_{key}_changed"),
                at(&frozen, key),
                json!(observed),
            );
        }
    }
    let family_entries = projector.index(&at(&coverage, "families"), "family");
    for (id, family) in &family_entries {
        if !at(family, "name").is_string() {
            projector.find(
                "unsupported_values",
                id,
                "field_missing",
                Value::Null,
                json!(["name"]),
            );
        }
    }
    let platform_entries = projector.index(&at(&coverage, "platforms"), "package");
    let platforms = projector.platforms(&platform_entries, &rows);
    let seam_entries = projector.index(&at(&coverage, "seams"), "seam");
    let seams = projector.seams(&seam_entries, &rows, &digests, &family_entries);
    let mut owner = at(&coverage, "default_owner");
    if !issue(&owner) {
        projector.find(
            "unsupported_values",
            "default_owner",
            "owner_invalid",
            json!("an issue ID"),
            owner.clone(),
        );
        owner = Value::Null;
    }
    let packs = projector.packs(&packs, &rows);
    let cell_entries = projector.index(&at(&coverage, "cells"), "cell");
    let stored = projector.cells(&cell_entries, &rows, &digests);
    let evidence = projector.evidence(&packs, &rows);

    let mut cells: Vec<Value> = Vec::new();
    for (id, row) in &rows {
        let listed: Vec<String> = seams
            .iter()
            .find(|(name, _)| name == id)
            .map(|(_, list)| list.clone())
            .unwrap_or_default();
        let name = package(row).unwrap_or_default();
        let row_platforms = platforms.get(&name).cloned().unwrap_or_default();
        let context = Context {
            families: &listed,
            platforms: &row_platforms,
            pack: packs.get(id).and_then(|list| list.first()),
            owner: &owner,
        };
        for (language, _) in LANGUAGES {
            let key = format!("{id}/{language}");
            let records = evidence.get(&key).map(Vec::as_slice).unwrap_or_default();
            cells.push(cell(
                row,
                &digests[id],
                language,
                &context,
                stored.get(&key),
                records,
            ));
        }
    }
    let mut checks = Obj::new();
    for (index, check) in CHECKS.iter().enumerate() {
        let mut findings: Vec<&Finding> = projector.findings[index].iter().collect();
        findings.sort_by(|a, b| {
            a.id.as_bytes()
                .cmp(b.id.as_bytes())
                .then(a.reason.as_bytes().cmp(b.reason.as_bytes()))
        });
        let status = if findings.is_empty() { "pass" } else { "fail" };
        let listed: Vec<Value> = findings
            .iter()
            .map(|f| json!({"id": f.id, "reason": f.reason, "expected": f.expected, "observed": f.observed}))
            .collect();
        checks.insert(
            (*check).to_owned(),
            json!({"status": status, "findings": listed}),
        );
    }
    let any = projector.findings.iter().any(|list| !list.is_empty());
    let output = json!({
        "schema_version": SCHEMA_VERSION, "version": VERSION, "status": if any { "fail" } else { "pass" },
        "catalogue": {
            "path": CATALOGUE, "epic": at(&catalogue, "epic"), "sha256": sha256, "blob": blob,
            "frozen": {"sha256": at(&frozen, "sha256"), "blob": at(&frozen, "blob"), "commit": at(&frozen, "commit"), "commit_checked": false},
        },
        "checks": checks, "counts": counts(&rows, &cells), "families": families(&family_entries, &seams, &cells),
        "queues": queues(&cells), "seams": provenance(&rows, &digests, &seams, &platforms, &packs), "cells": cells,
    });
    let mut projection = Obj::new();
    projection.insert("digest".to_owned(), json!(digest(&output)?));
    if let Value::Object(map) = output {
        projection.extend(map);
    }
    Ok(Value::Object(projection))
}

/// `SeamCoverage::view`.
pub fn view(
    projection: &Value,
    seam: Option<&str>,
    family: Option<&str>,
) -> Result<Value, SeamError> {
    let mut view = projection.as_object().cloned().unwrap_or_default();
    let seams = view.remove("seams").unwrap_or_else(|| json!([]));
    let cells = view.remove("cells").unwrap_or_else(|| json!([]));
    if seam.is_none() && family.is_none() {
        return Ok(Value::Object(view));
    }
    let seam_rows = values_of(&seams);
    if let Some(wanted) = seam
        && !seam_rows
            .iter()
            .any(|row| string_at(row, "id") == Some(wanted))
    {
        return Err(SeamError::new(
            "INPUT_INVALID",
            "No catalogue row has this ID. Run molly:seam coverage --json and use a source_guide_id from it.",
            "seam",
        )
        .observed(json!(wanted)));
    }
    let family_rows = values_of(&projection["families"]);
    if let Some(wanted) = family
        && !family_rows
            .iter()
            .any(|row| string_at(row, "id") == Some(wanted))
    {
        let ids: Vec<Value> = family_rows.iter().map(|row| at(row, "id")).collect();
        return Err(
            SeamError::new("INPUT_INVALID", "No behavior family has this ID.", "family")
                .expected(Value::Array(ids))
                .observed(json!(wanted)),
        );
    }
    let kept: Vec<Value> = seam_rows
        .into_iter()
        .filter(|row| {
            seam.is_none_or(|wanted| string_at(row, "id") == Some(wanted))
                && family.is_none_or(|wanted| {
                    values_of(&row["families"])
                        .iter()
                        .any(|name| name == wanted)
                })
        })
        .collect();
    let ids: Vec<Value> = kept.iter().map(|row| at(row, "id")).collect();
    let listed: Vec<Value> = values_of(&cells)
        .into_iter()
        .filter(|cell| ids.contains(&cell["source_guide_id"]))
        .collect();
    view.insert("filter".to_owned(), json!({"seam": seam, "family": family}));
    view.insert("seams".to_owned(), Value::Array(kept));
    view.insert("cells".to_owned(), Value::Array(listed));
    Ok(Value::Object(view))
}

/// The `coverage` operation of `SeamWorkflow::handle`.
pub fn coverage(
    config: &MollyConfig,
    seam: Option<&str>,
    family: Option<&str>,
) -> Result<Value, SeamError> {
    let projection = project(
        &packs::catalogue(&config.package_root)?,
        &packs::coverage(&config.package_root)?,
        &packs::catalogue_blob(&config.package_root)?,
        &packs::bundled_manifests(&config.package_root)?,
    )?;
    view(&projection, seam, family)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, upstream: &str) -> Value {
        json!({
            "source_guide_id": id, "name": format!("Name {id}"), "parent": "MME-1", "generator": "MME-2",
            "verification": "MME-3", "labels": ["package:acme/pkg", "Layer"], "availability": "pending_adapter",
            "guide_url": "https://example.test/g", "upstream_test": upstream, "fixtures_and_cases": "none",
            "verification_state": "NOT_RUN",
        })
    }

    fn fixture(rows: Vec<Value>) -> (Value, Value) {
        let catalogue = json!({"schema_version": 1, "epic": "MME-0", "seams": rows});
        let coverage = json!({
            "schema_version": 1, "catalogue": {}, "default_owner": "MME-9",
            "families": [{"id": "fam", "name": "Family"}], "platforms": [{"id": "acme/pkg", "platforms": ["any"]}],
            "seams": [], "cells": [],
        });
        (catalogue, coverage)
    }

    #[test]
    fn natural_order_puts_shorter_numbers_first() {
        let mut ids = vec!["MME-10", "MME-9", "MME-100", "MME-1"];
        ids.sort_by(|a, b| strnatcmp(a, b));
        assert_eq!(ids, ["MME-1", "MME-9", "MME-10", "MME-100"]);
        assert_eq!(strnatcmp("a", "a"), Ordering::Equal);
        assert_eq!(strnatcmp("MME-6421/go", "MME-6421/php"), Ordering::Less);
    }

    #[test]
    fn url_paths_ignore_the_fragment_and_query() {
        assert_eq!(
            url_path("https://github.com/o/r/blob/abc/tests/A.php#L1-L2"),
            "/o/r/blob/abc/tests/A.php"
        );
        assert_eq!(url_path("https://example.test"), "");
        assert_eq!(url_path("https://example.test/a.js?x=1.php"), "/a.js");
    }

    #[test]
    fn an_unadjudicated_catalogue_derives_php_and_leaves_other_languages_unknown() {
        let sha = "a".repeat(40);
        let (catalogue, coverage) = fixture(vec![
            row(
                "MME-2",
                &format!("https://github.com/o/r/blob/{sha}/tests/A.php#L1"),
            ),
            row("MME-1", "https://x.test/readme.md"),
        ]);
        let projection = project(&catalogue, &coverage, "blob", &[]).expect("projects");
        assert_eq!(projection["status"], "fail");
        let ids: Vec<&str> = projection["seams"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids, ["MME-1", "MME-2"]);
        let cells = projection["cells"].as_array().unwrap();
        assert_eq!(cells.len(), 8);
        let native = cells.iter().find(|cell| cell["id"] == "MME-2/php").unwrap();
        assert_eq!(native["disposition"], "native");
        assert_eq!(native["variant"]["version"], sha);
        assert_eq!(native["next_action"], "implement");
        assert_eq!(native["tracked_by"], "MME-2");
        let not_php = cells.iter().find(|cell| cell["id"] == "MME-1/php").unwrap();
        assert_eq!(not_php["disposition"], "unknown");
        assert_eq!(not_php["next_action"], "adjudicate");
        let rust = cells
            .iter()
            .find(|cell| cell["id"] == "MME-2/rust")
            .unwrap();
        assert_eq!(rust["source"], "none");
        assert_eq!(rust["owner"], "MME-9");
        let omissions = projection["checks"]["omissions"]["findings"]
            .as_array()
            .unwrap();
        assert_eq!(omissions.len(), 2);
        assert_eq!(
            projection["checks"]["drift"]["findings"][0]["reason"],
            "catalogue_blob_changed"
        );
    }

    #[test]
    fn refused_rows_and_schema_changes_are_reported_not_projected() {
        let (mut catalogue, coverage) = fixture(vec![
            row("MME-1", "https://x.test/a.php"),
            json!({"source_guide_id": "MME-5"}),
        ]);
        let projection = project(&catalogue, &coverage, "blob", &[]).expect("projects");
        assert_eq!(projection["counts"]["rows"], 1);
        let unsupported = projection["checks"]["unsupported_values"]["findings"]
            .as_array()
            .unwrap();
        assert_eq!(unsupported[0]["id"], "MME-5");
        assert_eq!(unsupported[0]["reason"], "field_missing");
        catalogue["schema_version"] = json!(2);
        let failure = project(&catalogue, &coverage, "blob", &[]).expect_err("schema");
        assert_eq!(failure.code, "COVERAGE_SCHEMA_UNSUPPORTED");
    }

    #[test]
    fn views_filter_by_seam_and_family_and_reject_unknown_values() {
        let (catalogue, mut coverage) = fixture(vec![row("MME-1", "https://x.test/a.php")]);
        let digest = row_digest(&catalogue["seams"][0]).expect("digest");
        coverage["seams"] = json!([{"id": "MME-1", "families": ["fam"], "row_sha256": digest}]);
        let projection = project(&catalogue, &coverage, "blob", &[]).expect("projects");
        let default = view(&projection, None, None).expect("default view");
        assert!(default.get("seams").is_none() && default.get("cells").is_none());
        let filtered = view(&projection, Some("MME-1"), Some("fam")).expect("filtered");
        assert_eq!(
            filtered["filter"],
            json!({"seam": "MME-1", "family": "fam"})
        );
        assert_eq!(filtered["cells"].as_array().unwrap().len(), 4);
        assert_eq!(
            view(&projection, Some("nope"), None)
                .expect_err("seam")
                .code,
            "INPUT_INVALID"
        );
        let unknown_family = view(&projection, None, Some("nope")).expect_err("family");
        assert_eq!(unknown_family.expected, json!(["fam"]));
    }
}
