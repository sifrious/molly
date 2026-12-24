//! `molly_lesson`, ported from `src/Mcp/MollyLesson.php`, `src/Actions/FindLessons.php` and
//! `src/Lessons/LessonMap.php`.
//!
//! The tool names the Tuitor lesson for a Tarpit check, a catalogue seam or one saved finding. It
//! reads the bundled map, the seam catalogue, and the SHA-256 of each file in the learner's local
//! Tuitor pack. It returns no lesson text and writes nothing.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::seam;
use crate::seam_error::SeamFailure;
use crate::seam_graph;
use crate::server::{MollyConfig, ToolOutcome};
use crate::validator::{Rule, Rules, validate};

pub const SCHEMA_VERSION: i64 = 1;
pub const MAP_PATH: &str = "resources/tuitor/lessons.json";
pub const TARPIT_CODES: [&str; 7] = ["A", "B", "C", "D", "E", "F", "G"];
const FIELDS: [&str; 4] = ["subject", "revision", "finding", "workspace"];
const IGNORED_FILE: &str = ".DS_Store";
/// `PackFiles::read` refuses files over `config('molly-seams.max_file_bytes')`.
const MAX_FILE_BYTES: u64 = 262_144;

fn rules() -> Rules {
    vec![
        (
            "subject",
            vec![
                Rule::Sometimes,
                Rule::String,
                Rule::Max(20),
                Rule::Prohibits("finding"),
            ],
        ),
        ("revision", vec![Rule::RequiredWith("finding"), Rule::Uuid]),
        (
            "finding",
            vec![Rule::RequiredWith("revision"), Rule::String, Rule::Max(100)],
        ),
        (
            "workspace",
            vec![Rule::RequiredWith("finding"), Rule::String],
        ),
    ]
}

/// `MollyLesson::handle`.
pub fn call(config: &MollyConfig, arguments: &Value) -> ToolOutcome {
    match handle(config, arguments) {
        Ok(value) => ToolOutcome::Structured(value),
        Err(failure) => seam::failure_outcome(&failure),
    }
}

fn map_invalid(problem: &str, observed: Value) -> SeamFailure {
    SeamFailure::new(
        "LESSON_MAP_INVALID",
        &format!("The bundled lesson map {problem}"),
        MAP_PATH,
    )
    .observed(observed)
    .repair(&format!("Restore {MAP_PATH} from the Molly release."))
}

/// `FindLessons::handle`.
pub fn handle(config: &MollyConfig, input: &Value) -> Result<Value, SeamFailure> {
    let failures = validate(input, &rules());
    let unknown = input
        .as_object()
        .is_some_and(|map| map.keys().any(|key| !FIELDS.contains(&key.as_str())));
    if !failures.is_empty() || unknown {
        return Err(SeamFailure::new(
            "INPUT_INVALID",
            "Pass a subject, or a revision and a finding with their workspace, or nothing to list every entry.",
            "request",
        )
        .expected(json!(FIELDS))
        .observed(failures.to_value())
        .repair("Send only the documented fields."));
    }

    let path = config.package_root.join(MAP_PATH);
    let bytes = read_map(&path).map_err(|_| {
        SeamFailure::new(
            "LESSON_MAP_INVALID",
            "The bundled lesson map is missing or unreadable.",
            MAP_PATH,
        )
        .repair(&format!("Restore {MAP_PATH} from the Molly release."))
    })?;
    let map = decode(&bytes)?;
    let seam_ids = catalogue_guide_ids(config)?;
    let problems = problems(&map, &seam_ids);
    if !problems.is_empty() {
        return Err(SeamFailure::new(
            "LESSON_MAP_INVALID",
            "The bundled lesson map does not cover every Tarpit check and catalogue seam exactly once.",
            MAP_PATH,
        )
        .expected(json!([]))
        .observed(json!(problems))
        .repair(&format!("Restore {MAP_PATH} from the Molly release.")));
    }

    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let finding = match text("finding") {
        Some(key) => Some(finding_for(
            config,
            text("workspace").unwrap_or_default(),
            text("revision").unwrap_or_default(),
            key,
        )?),
        None => None,
    };
    let subjects = subjects(&map, text("subject"), finding.as_ref())?;
    let root = config.tuitor_packs.as_deref();
    let local = root
        .filter(|root| !root.as_os_str().is_empty() && root.is_dir())
        .map(|root| local_packs(root, &refs(&map, &subjects)));

    let subject_rows: Vec<Value> = subjects
        .iter()
        .map(|(kind, id)| subject(&map, kind, id, local.as_ref()))
        .collect();
    Ok(json!({
        "schema_version": SCHEMA_VERSION,
        "map": {"path": MAP_PATH, "sha256": format!("{:x}", Sha256::digest(bytes.as_bytes()))},
        "tuitor": {
            "packs": root.map(|root| root.to_string_lossy().into_owned()),
            "found": local.is_some(),
        },
        "finding": finding.unwrap_or(Value::Null),
        "subjects": subject_rows,
    }))
}

/// `PackFiles::read`: a regular file, readable, within the size limit, valid UTF-8.
fn read_map(path: &Path) -> Result<String, ()> {
    let meta = fs::symlink_metadata(path).map_err(|_| ())?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(());
    }
    fs::read_to_string(path).map_err(|_| ())
}

/// The catalogue's `source_guide_id` values, in catalogue order (`array_column($catalogue['seams'], ...)`).
fn catalogue_guide_ids(config: &MollyConfig) -> Result<Vec<String>, SeamFailure> {
    let path = config.package_root.join("resources/seams/catalogue.json");
    let text = read_map(&path).map_err(|_| {
        SeamFailure::new(
            "INSTRUCTION_PACK_INVALID",
            "A required instruction file is missing or unreadable.",
            &path.to_string_lossy(),
        )
        .expected(json!("readable regular file"))
        .observed(json!("missing"))
    })?;
    let catalogue: Value = serde_json::from_str(&text).map_err(|_| {
        SeamFailure::new(
            "INSTRUCTION_PACK_INVALID",
            "The instruction file contains invalid JSON.",
            "catalogue.json",
        )
    })?;
    let seams = catalogue
        .get("seams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(seams
        .iter()
        .filter_map(|seam| {
            seam.get("source_guide_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect())
}

/// `LessonMap::decode`: one JSON object whose objects repeat no key.
pub fn decode(bytes: &str) -> Result<Value, SeamFailure> {
    let map: Value = serde_json::from_str(bytes)
        .map_err(|error| map_invalid("is not valid JSON.", json!(error.to_string())))?;
    if !map.is_object() || !bytes.trim_start().starts_with('{') {
        return Err(map_invalid("must be a JSON object.", json!(php_type(&map))));
    }
    let repeated = repeated_keys(bytes);
    if !repeated.is_empty() {
        return Err(map_invalid(
            "repeats a key within one object.",
            json!(repeated),
        ));
    }
    Ok(map)
}

fn php_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "array",
    }
}

/// Every key that appears twice in one object of valid JSON text.
fn repeated_keys(json_text: &str) -> Vec<String> {
    let bytes = json_text.as_bytes();
    let mut tokens: Vec<(char, usize, usize)> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                let start = index;
                index += 1;
                while index < bytes.len() && bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                tokens.push(('"', start, (index + 1).min(bytes.len())));
                index += 1;
            }
            byte @ (b'{' | b'}' | b'[' | b']' | b':') => {
                tokens.push((byte as char, index, index + 1));
                index += 1;
            }
            _ => index += 1,
        }
    }
    let mut open: Vec<Vec<String>> = Vec::new();
    let mut repeated = Vec::new();
    for (position, (kind, start, end)) in tokens.iter().enumerate() {
        match kind {
            '{' | '[' => open.push(Vec::new()),
            '}' | ']' => {
                open.pop();
            }
            '"' if tokens.get(position + 1).is_some_and(|next| next.0 == ':') => {
                let key: String =
                    serde_json::from_str(&json_text[*start..*end]).unwrap_or_default();
                if let Some(keys) = open.last_mut() {
                    if keys.contains(&key) {
                        repeated.push(key.clone());
                    }
                    keys.push(key);
                }
            }
            _ => {}
        }
    }
    repeated
}

fn object<'a>(map: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    map.get(key).and_then(Value::as_object)
}

fn is_pack_ref(text: &str) -> bool {
    let Some((id, version)) = text.split_once('@') else {
        return false;
    };
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !version.is_empty()
        && version.bytes().all(|b| b.is_ascii_digit())
        && !version.starts_with('0')
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `LessonMap::problems`: everything that would let an identifier resolve to no entry.
pub fn problems(map: &Value, seam_ids: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    if map.get("schema_version") != Some(&json!(SCHEMA_VERSION)) {
        problems.push(format!("schema_version must be {SCHEMA_VERSION}."));
    }
    let empty = Map::new();
    let packs = object(map, "packs").unwrap_or(&empty);
    for (reference, digest) in packs {
        if !is_pack_ref(reference) || !digest.as_str().is_some_and(is_sha256) {
            problems.push(format!(
                "packs: {reference} needs a pack_id@version key and a lowercase SHA-256 digest."
            ));
        }
    }
    let mut used: Vec<String> = Vec::new();
    let mut all: BTreeMap<String, Value> = BTreeMap::new();
    let tarpit: Vec<String> = TARPIT_CODES.iter().map(|code| (*code).to_owned()).collect();
    let seams: Vec<String> = seam_ids.to_vec();
    for (section, expected) in [("tarpit", &tarpit), ("seams", &seams)] {
        let entries = object(map, section).unwrap_or(&empty);
        for (id, value) in entries {
            all.entry(id.clone()).or_insert_with(|| value.clone());
        }
        for id in expected {
            if !entries.contains_key(id) {
                problems.push(format!("{section}: {id} has no entry."));
            }
        }
        for id in entries.keys() {
            if !expected.contains(id) {
                problems.push(format!("{section}: {id} is not a known identifier."));
            }
        }
        for (id, refs) in entries {
            let listed: Option<Vec<&Value>> = refs.as_array().map(|items| items.iter().collect());
            let valid = listed.as_ref().is_some_and(|items| {
                let names: Vec<Option<&str>> = items.iter().map(|item| item.as_str()).collect();
                let distinct = names
                    .iter()
                    .enumerate()
                    .all(|(index, name)| !names[..index].contains(name));
                distinct
                    && names
                        .iter()
                        .all(|name| name.is_some_and(|name| packs.contains_key(name)))
            });
            if !valid {
                problems.push(format!(
                    "{section}: {id} must list distinct packs from packs; an empty list means unmapped."
                ));
                continue;
            }
            for item in listed.unwrap_or_default() {
                if let Some(name) = item.as_str()
                    && !used.iter().any(|seen| seen == name)
                {
                    used.push(name.to_owned());
                }
            }
        }
    }
    for reference in packs.keys() {
        if !used.contains(reference) {
            problems.push(format!("packs: {reference} is not named by any entry."));
        }
    }
    match map.get("withheld") {
        None => {}
        Some(Value::Object(withheld)) => {
            for (id, reason) in withheld {
                let entry_empty = all
                    .get(id)
                    .is_some_and(|entry| entry.as_array().is_some_and(Vec::is_empty));
                if !entry_empty
                    || !reason
                        .as_str()
                        .is_some_and(|reason| !reason.trim().is_empty())
                {
                    problems.push(format!(
                        "withheld: {id} must name a Tarpit check or seam with an empty entry, and give a public reason."
                    ));
                }
            }
        }
        Some(Value::Array(items)) if items.is_empty() => {}
        Some(_) => problems.push("withheld must map identifiers to reasons.".to_owned()),
    }
    problems
}

type Subject = (String, String);

/// `LessonMap::subjects`.
fn subjects(
    map: &Value,
    subject: Option<&str>,
    finding: Option<&Value>,
) -> Result<Vec<Subject>, SeamFailure> {
    let seams = object(map, "seams").cloned().unwrap_or_default();
    if let Some(finding) = finding {
        let Some(code) = finding.get("code").and_then(Value::as_str) else {
            return Err(SeamFailure::new(
                "FINDING_CODE_INVALID",
                "This finding has no Tarpit code from A to G, so Molly cannot choose a lesson for it.",
                "finding",
            )
            .expected(json!(TARPIT_CODES))
            .repair("Choose a finding whose code is A to G."));
        };
        let mut rows = vec![("tarpit".to_owned(), code.to_owned())];
        if let Some(seam) = finding.get("seam").and_then(Value::as_str)
            && seams.contains_key(seam)
        {
            rows.push(("seam".to_owned(), seam.to_owned()));
        }
        return Ok(rows);
    }
    if let Some(subject) = subject {
        if TARPIT_CODES.contains(&subject) {
            return Ok(vec![("tarpit".to_owned(), subject.to_owned())]);
        }
        if seams.contains_key(subject) {
            return Ok(vec![("seam".to_owned(), subject.to_owned())]);
        }
        return Err(SeamFailure::new(
            "LESSON_SUBJECT_UNKNOWN",
            "Name a Tarpit check from A to G or a catalogue seam ID such as MME-6461.",
            "subject",
        )
        .expected(json!("A to G or a catalogue seam ID"))
        .observed(json!(subject))
        .repair("Run molly:lesson without a subject to list every entry."));
    }
    let mut rows: Vec<Subject> = TARPIT_CODES
        .iter()
        .map(|code| ("tarpit".to_owned(), (*code).to_owned()))
        .collect();
    rows.extend(seams.keys().map(|id| ("seam".to_owned(), id.clone())));
    Ok(rows)
}

fn entry<'a>(map: &'a Value, kind: &str, id: &str) -> Vec<&'a str> {
    let section = if kind == "tarpit" { "tarpit" } else { "seams" };
    object(map, section)
        .and_then(|entries| entries.get(id))
        .and_then(Value::as_array)
        .map(|refs| refs.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// `LessonMap::refs`: each pack reference the subjects name, once, in order.
fn refs(map: &Value, subjects: &[Subject]) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    for (kind, id) in subjects {
        for reference in entry(map, kind, id) {
            if !refs.iter().any(|seen| seen == reference) {
                refs.push(reference.to_owned());
            }
        }
    }
    refs
}

fn pack(reference: &str) -> (String, i64) {
    let (id, version) = reference.split_once('@').unwrap_or((reference, "0"));
    (id.to_owned(), version.parse().unwrap_or(0))
}

struct Local {
    digests: BTreeMap<String, String>,
    versions: BTreeMap<String, Vec<i64>>,
    unreadable: Vec<String>,
}

/// `LessonMap::subject`.
fn subject(map: &Value, kind: &str, id: &str, local: Option<&Local>) -> Value {
    let refs = entry(map, kind, id);
    let withheld = object(map, "withheld")
        .and_then(|withheld| withheld.get(id))
        .cloned();
    let status = if !refs.is_empty() {
        "mapped"
    } else if withheld.as_ref().is_some_and(|reason| !reason.is_null()) {
        "withheld"
    } else {
        "unmapped"
    };
    let lessons: Vec<Value> = refs
        .iter()
        .map(|reference| {
            let checked = object(map, "packs")
                .and_then(|packs| packs.get(*reference))
                .and_then(Value::as_str)
                .unwrap_or_default();
            lesson(reference, checked, local)
        })
        .collect();
    json!({
        "kind": kind,
        "id": id,
        "status": status,
        "reason": withheld.unwrap_or(Value::Null),
        "lessons": lessons,
    })
}

fn lesson(reference: &str, checked: &str, local: Option<&Local>) -> Value {
    let (id, version) = pack(reference);
    let installed = local.and_then(|local| local.digests.get(reference));
    let (availability, reason) = match (local, installed) {
        (None, _) => ("unavailable", Some("TUITOR_PACKS_NOT_FOUND")),
        (Some(local), _) if local.unreadable.iter().any(|item| item == reference) => {
            ("unavailable", Some("PACK_UNREADABLE"))
        }
        (Some(_), None) => ("unavailable", Some("PACK_NOT_INSTALLED")),
        (Some(_), Some(installed)) if installed != checked => {
            ("stale", Some("PACK_DIGEST_CHANGED"))
        }
        _ => ("current", None),
    };
    let newer: Vec<i64> = local
        .and_then(|local| local.versions.get(&id))
        .map(|versions| {
            versions
                .iter()
                .copied()
                .filter(|other| *other > version)
                .collect()
        })
        .unwrap_or_default();
    json!({
        "pack_id": id,
        "version": version,
        "checked_digest": checked,
        "installed_digest": installed,
        "availability": availability,
        "reason": reason,
        "newer_versions": newer,
        "command": format!("tuitor start {reference}"),
    })
}

/// `LessonMap::packDigest`: SHA-256 over one `<sha256>  <path>\n` line per file, in byte order.
pub fn pack_digest(hashes: &BTreeMap<String, String>) -> String {
    let mut paths: Vec<&String> = hashes
        .keys()
        .filter(|path| path.rsplit('/').next() != Some(IGNORED_FILE))
        .collect();
    paths.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    let lines: String = paths
        .iter()
        .map(|path| format!("{}  {}\n", hashes[*path].to_lowercase(), path))
        .collect();
    format!("{:x}", Sha256::digest(lines.as_bytes()))
}

/// `FindLessons::local`: the version folders and file hashes of each mapped pack.
fn local_packs(root: &Path, refs: &[String]) -> Local {
    let mut local = Local {
        digests: BTreeMap::new(),
        versions: BTreeMap::new(),
        unreadable: Vec::new(),
    };
    for reference in refs {
        let (id, version) = pack(reference);
        match versions(root, &id) {
            Ok(found) => {
                local.versions.insert(id.clone(), found.clone());
                if found.contains(&version) {
                    match hashes(&root.join(&id).join(version.to_string())) {
                        Ok(hashes) => {
                            local
                                .digests
                                .insert(reference.clone(), pack_digest(&hashes));
                        }
                        Err(()) => local.unreadable.push(reference.clone()),
                    }
                }
            }
            Err(()) => local.unreadable.push(reference.clone()),
        }
    }
    local
}

fn versions(root: &Path, id: &str) -> Result<Vec<i64>, ()> {
    fs::read_dir(root).map_err(|_| ())?;
    let folder = root.join(id);
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut found: Vec<i64> = Vec::new();
    for item in fs::read_dir(&folder).map_err(|_| ())? {
        let item = item.map_err(|_| ())?;
        let name = item.file_name().to_string_lossy().into_owned();
        let numeric =
            !name.is_empty() && !name.starts_with('0') && name.bytes().all(|b| b.is_ascii_digit());
        if numeric && item.path().is_dir() {
            found.push(name.parse().map_err(|_| ())?);
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// Every regular file under the folder, as Tuitor hashes it: symbolic links are left out.
fn hashes(folder: &Path) -> Result<BTreeMap<String, String>, ()> {
    let mut hashes = BTreeMap::new();
    walk(folder, folder, &mut hashes)?;
    Ok(hashes)
}

fn walk(root: &Path, folder: &Path, hashes: &mut BTreeMap<String, String>) -> Result<(), ()> {
    for item in fs::read_dir(folder).map_err(|_| ())? {
        let item = item.map_err(|_| ())?;
        let path = item.path();
        let meta = fs::symlink_metadata(&path).map_err(|_| ())?;
        if meta.is_dir() {
            walk(root, &path, hashes)?;
        } else if meta.is_file() {
            let bytes = fs::read(&path).map_err(|_| ())?;
            let relative = path
                .strip_prefix(root)
                .map_err(|_| ())?
                .to_string_lossy()
                .replace('\\', "/");
            hashes.insert(relative, format!("{:x}", Sha256::digest(&bytes)));
        }
    }
    Ok(())
}

/// `FindLessons::finding`: the finding's code, seam, graph reference and snapshot state.
fn finding_for(
    config: &MollyConfig,
    workspace: &str,
    revision: &str,
    key: &str,
) -> Result<Value, SeamFailure> {
    let db = crate::connections::open_database(config)
        .map_err(|message| SeamFailure::from_message(&message))?;
    let known: bool = db
        .query_row(
            "select 1 from molly_seam_revisions where id = ?1",
            [revision],
            |_| Ok(true),
        )
        .unwrap_or(false);
    if !known {
        return Err(SeamFailure::new(
            "REVISION_UNKNOWN",
            "No saved seam revision has this ID.",
            "revision",
        )
        .observed(json!(revision))
        .repair("Pass the revision ID that molly:seam plan returned for this workspace."));
    }
    let graph = seam_graph::graph(config, workspace, Some(revision))?;
    let located = locate_finding(&graph, key)?;
    let mut row = Map::new();
    row.insert("revision".into(), json!(revision));
    row.insert("key".into(), json!(key));
    if let Value::Object(located) = located {
        row.extend(located);
    }
    row.insert(
        "graph_digest".into(),
        graph.get("digest").cloned().unwrap_or(Value::Null),
    );
    Ok(Value::Object(row))
}

/// `LessonMap::finding`.
pub fn locate_finding(graph: &Value, key: &str) -> Result<Value, SeamFailure> {
    let nodes = graph
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let by_id = |id: &str| {
        nodes
            .iter()
            .find(|node| node.get("id").and_then(Value::as_str) == Some(id))
    };
    let Some(finding) = nodes.iter().find(|node| {
        node.get("type").and_then(Value::as_str) == Some("finding")
            && node.get("key").and_then(Value::as_str) == Some(key)
    }) else {
        return Err(SeamFailure::new(
            "FINDING_UNKNOWN",
            "This revision has no finding with that key.",
            "finding",
        )
        .observed(json!(key))
        .repair("Read the finding keys with molly:seam graph --revision."));
    };
    let edges = graph
        .get("edges")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let relation = |edge: &Value| {
        edge.get("relation")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let packs: Vec<&str> = edges
        .iter()
        .filter(|edge| relation(edge).as_deref() == Some("instance_of"))
        .filter_map(|edge| edge.get("to").and_then(Value::as_str))
        .collect();
    let seam = edges
        .iter()
        .find(|edge| {
            relation(edge).as_deref() == Some("implements")
                && edge
                    .get("from")
                    .and_then(Value::as_str)
                    .is_some_and(|from| packs.contains(&from))
        })
        .and_then(|edge| edge.get("to").and_then(Value::as_str))
        .and_then(by_id)
        .and_then(|node| node.get("key").cloned())
        .unwrap_or(Value::Null);
    let metadata = |name: &str| {
        finding["metadata"]
            .get(name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    Ok(json!({
        "code": metadata("code"),
        "seam": seam,
        "reference": metadata("reference"),
        "reason": metadata("reason"),
        "snapshot": graph["coverage"]["revision"].get("snapshot").cloned().unwrap_or(Value::Null),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_keys_are_found_per_object() {
        assert_eq!(
            repeated_keys(r#"{"a":1,"b":{"a":2},"a":3}"#),
            vec!["a".to_owned()]
        );
        assert!(repeated_keys(r#"{"a":1,"b":{"a":2}}"#).is_empty());
    }

    #[test]
    fn pack_digest_hashes_sorted_lines_without_ds_store() {
        let mut hashes = BTreeMap::new();
        hashes.insert("b.txt".to_owned(), "BB".to_owned());
        hashes.insert("a.txt".to_owned(), "aa".to_owned());
        hashes.insert("x/.DS_Store".to_owned(), "cc".to_owned());
        let expected = format!("{:x}", Sha256::digest(b"aa  a.txt\nbb  b.txt\n"));
        assert_eq!(pack_digest(&hashes), expected);
    }

    #[test]
    fn problems_name_missing_and_unknown_entries() {
        let map = json!({
            "schema_version": 1,
            "packs": {"p-1@1": "a".repeat(64)},
            "tarpit": {"A": ["p-1@1"], "B": [], "C": [], "D": [], "E": [], "F": [], "G": [], "Z": []},
            "seams": {"MME-1": []},
        });
        let found = problems(&map, &["MME-1".to_owned(), "MME-2".to_owned()]);
        assert_eq!(
            found,
            vec![
                "tarpit: Z is not a known identifier.",
                "seams: MME-2 has no entry."
            ]
        );
    }

    #[test]
    fn pack_references_split_into_id_and_version() {
        assert_eq!(pack("laravel-02@1"), ("laravel-02".to_owned(), 1));
        assert!(is_pack_ref("laravel-02@1"));
        assert!(!is_pack_ref("Laravel@1"));
        assert!(!is_pack_ref("laravel@0"));
    }
}
