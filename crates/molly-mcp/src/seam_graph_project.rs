//! `Sifrious\Molly\Seams\SeamGraph`: the projection of the catalogue, the packs and one saved
//! revision into one sorted graph where every node and edge names its source.
//!
//! The caller reads files and the database (`seam_graph`); this module only decides what those
//! records establish. Shapes PHP would reject with a warning (a missing required key) end in
//! `SEAM_OPERATION_UNAVAILABLE` instead of a guess.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Map, Value, json};

use crate::seam_error::SeamFailure;
use crate::seam_graph_records::{Records, digest, metadata};
use crate::seam_graph_span;

pub const SCHEMA_VERSION: i64 = 1;
pub const MAX_ATTEMPTS: usize = 200;
pub const MAX_FINDINGS: usize = 500;

const NAMESPACE: &str = "seams";
const VERSION: &str = "seam-graph-1";
const CATALOGUE: &str = "resources/seams/catalogue.json";
const CATALOGUE_RELATIONS: [&str; 4] = ["contains", "implements", "prerequisite", "requires"];
const REVISION_RELATIONS: [&str; 8] = [
    "attempt_of",
    "declared_in",
    "found_in",
    "instance_of",
    "mutates",
    "reported_by",
    "targets",
    "verifies",
];
const UNSUPPORTED_RELATIONS: [&str; 3] = ["calls", "dataflow", "side_effects"];
/// `SeamSteps::REQUIRED`.
pub const REQUIRED_STEPS: [&str; 8] = [
    "harness",
    "pre",
    "lock",
    "implementation",
    "post",
    "sensitivity",
    "cleanup",
    "handoff",
];
const CODES: [&str; 7] = ["A", "B", "C", "D", "E", "F", "G"];

/// One pack as `ProjectSeamGraph::packRows` hands it over.
#[derive(Debug, Clone)]
pub struct PackRow {
    pub id: String,
    /// The catalogue guide named by a pack that cannot run.
    pub guide: Option<String>,
    /// `application` or `package`.
    pub source: Option<String>,
    pub digest: Option<String>,
    pub manifest: Option<Value>,
    pub steps: Vec<Value>,
    pub local_changes: Value,
    pub location: Option<String>,
    pub error: Option<Value>,
}

/// `composer.lock`, as packages by name and the SHA-256 of the file.
#[derive(Debug, Clone, Default)]
pub struct Lock {
    pub packages: HashMap<String, String>,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    pub number: i64,
    pub digest: String,
    pub status: Option<String>,
    pub plan_id: String,
    pub task_id: Option<String>,
    pub seam_id: String,
}

#[derive(Debug, Clone)]
pub struct Attempt {
    pub id: String,
    pub status: String,
    pub report: Value,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub tree_digest: Value,
    pub files: Value,
}

#[derive(Debug, Clone)]
pub struct Inspection {
    pub completed: bool,
    pub blockers: Value,
    pub allowed_actions: Value,
    pub next_step: Value,
    pub guard_error: Option<String>,
    pub candidate: Option<Candidate>,
}

#[derive(Debug, Clone)]
pub struct Target {
    pub contents: Option<Vec<u8>>,
    pub sha256: Option<String>,
    pub reason: Option<String>,
}

/// What a verified snapshot adds.
#[derive(Debug, Clone)]
pub struct Frozen {
    pub inspection: Inspection,
    pub artifacts_verified: HashMap<String, bool>,
    pub contract: Value,
    pub steps: Vec<Value>,
    pub pack_digest: Value,
    pub test_sha256: Value,
    pub test_current_sha256: Option<String>,
    pub baseline_files: Value,
    pub baseline_tree_digest: Value,
    pub target: Target,
}

#[derive(Debug, Clone)]
pub struct RevisionInput {
    pub row: Row,
    /// The results by step, an object, or `[]` when there are none.
    pub results: Value,
    pub results_sha256: String,
    /// Newest first.
    pub attempts: Vec<Attempt>,
    pub attempts_total: usize,
    /// `None` when the snapshot failed its digest.
    pub frozen: Option<Box<Frozen>>,
}

pub struct Input<'a> {
    pub catalogue: &'a Value,
    pub packs: &'a [PackRow],
    pub adapters: &'a [&'a str],
    pub lock: &'a Lock,
    pub revision: Option<&'a RevisionInput>,
}

pub fn closed(reason: &str) -> SeamFailure {
    SeamFailure::unavailable("graph", reason)
}

fn text(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

/// `$value[$key] ?? null`.
fn at<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|found| !found.is_null())
}

fn or_null(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

fn string_or_null(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |text| json!(text))
}

/// `$value[$key]` where PHP would warn about a missing key.
fn required<'a>(value: &'a Value, key: &str, what: &str) -> Result<&'a Value, SeamFailure> {
    value.get(key).ok_or_else(|| {
        closed(&format!(
            "{what} has no {key}, where PHP raises an exception."
        ))
    })
}

fn required_str<'a>(value: &'a Value, key: &str, what: &str) -> Result<&'a str, SeamFailure> {
    required(value, key, what)?
        .as_str()
        .ok_or_else(|| closed(&format!("{what} has a {key} that is not text.")))
}

fn map(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert(key.to_owned(), value);
    }
    map
}

/// The entries of a PHP list. A JSON object stands for a PHP array with named keys, which keeps its keys in PHP.
fn list<'a>(value: &'a Value, what: &str) -> Result<&'a Vec<Value>, SeamFailure> {
    value
        .as_array()
        .ok_or_else(|| closed(&format!("{what} is not a list.")))
}

/// The values of a PHP array, in order.
fn values(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    }
}

struct PackInfo {
    digest: Option<String>,
    guide: Option<String>,
    capability: &'static str,
    reason: Value,
    node: String,
    source: String,
}

/// The saved results a plan step is drawn from.
struct Saved<'a> {
    results: &'a Value,
    verified: &'a HashMap<String, bool>,
    fresh: bool,
}

struct Projection {
    records: Records,
}

/// `SeamGraph::project`.
pub fn project(input: &Input) -> Result<Value, SeamFailure> {
    let projection = Projection {
        records: Records::new(NAMESPACE, VERSION),
    };
    projection.build(input)
}

impl Projection {
    fn build(mut self, input: &Input) -> Result<Value, SeamFailure> {
        let packs = self.packs(input.packs, input.adapters, input.lock)?;
        let catalogue = self.catalogue(input.catalogue, &packs)?;
        let revision = input.revision;
        let revision_state = match revision {
            None => "not_requested",
            Some(revision) if revision.frozen.is_none() => "not_projected",
            Some(_) => "computed",
        };
        let mut relations = Map::new();
        for name in CATALOGUE_RELATIONS {
            relations.insert(name.to_owned(), json!("computed"));
        }
        for name in REVISION_RELATIONS {
            relations.insert(name.to_owned(), json!(revision_state));
        }
        for name in UNSUPPORTED_RELATIONS {
            relations.insert(name.to_owned(), json!("unsupported"));
        }
        if revision.is_some_and(|revision| revision.frozen.is_none()) {
            // A rejected snapshot still has its run records, so attempts and their reviews project; files, cases and steps do not.
            relations.insert("attempt_of".to_owned(), json!("computed"));
            relations.insert("reported_by".to_owned(), json!("computed"));
        }
        let (revision_coverage, freshness) = match revision {
            None => (Value::Null, Value::Null),
            Some(revision) => self.revision(revision, &packs)?,
        };
        let coverage = json!({
            "catalogue": catalogue,
            "relations": relations,
            "unsupported_reason": "No call, side-effect or dataflow analyzer feeds this projection. Those relations are absent, not empty.",
            "revision": revision_coverage,
        });
        let rows = self.records.serialize();
        let output = json!({
            "schema_version": SCHEMA_VERSION, "namespace": NAMESPACE, "version": VERSION,
            "coverage": coverage, "freshness": freshness,
            "limits": {"attempts": MAX_ATTEMPTS, "findings": MAX_FINDINGS},
            "sources": rows.sources, "nodes": rows.nodes, "edges": rows.edges,
        });
        // The digest covers the whole result, so any change a client could see changes it.
        let Value::Object(output) = output else {
            return Err(closed("the graph is not an object."));
        };
        let mut result = Map::new();
        result.insert(
            "digest".to_owned(),
            json!(digest(&Value::Object(output.clone()))?),
        );
        result.extend(output);

        Ok(Value::Object(result))
    }

    /// A pack is executable only when the caller could load and validate it and its adapter is registered.
    fn packs(
        &mut self,
        rows: &[PackRow],
        adapters: &[&str],
        lock: &Lock,
    ) -> Result<BTreeMap<String, PackInfo>, SeamFailure> {
        let lock_source = self.records.source(
            "lockfile",
            "composer.lock",
            "Workspace composer.lock",
            lock.sha256.as_deref(),
            metadata(Map::new()),
            None,
        )?;
        let mut packs = BTreeMap::new();
        for row in rows {
            let source = self.records.source(
                "pack",
                &row.id,
                &format!("Seam pack {}", row.id),
                row.digest.as_deref(),
                metadata(Map::new()),
                row.location.as_deref(),
            )?;
            let manifest = row.manifest.as_ref();
            let (capability, reason) = match (&row.error, manifest) {
                (Some(error), _) => ("pack_unavailable", or_null(at(error, "code"))),
                (None, Some(manifest))
                    if !text(manifest.get("adapter"))
                        .is_some_and(|adapter| adapters.contains(&adapter)) =>
                {
                    ("adapter_unregistered", json!("HANDLER_UNAVAILABLE"))
                }
                (None, None) => ("adapter_unregistered", json!("HANDLER_UNAVAILABLE")),
                _ => ("executable", Value::Null),
            };
            let from_manifest = |key: &str| manifest.and_then(|manifest| at(manifest, key));
            let node = self.records.node(
                "pack",
                &row.id,
                &row.id,
                std::slice::from_ref(&source),
                map(vec![
                    ("pack_version", or_null(from_manifest("pack_version"))),
                    (
                        "template_version",
                        or_null(from_manifest("template_version")),
                    ),
                    ("adapter", or_null(from_manifest("adapter"))),
                    (
                        "capabilities",
                        from_manifest("capabilities")
                            .cloned()
                            .unwrap_or_else(|| json!([])),
                    ),
                    ("origin", string_or_null(row.source.as_deref())),
                    ("location", string_or_null(row.location.as_deref())),
                    ("local_changes", row.local_changes.clone()),
                    ("capability", json!(capability)),
                    ("reason", reason.clone()),
                    ("error", or_null(row.error.as_ref())),
                    ("evidence", json!("observed")),
                ]),
            )?;
            if let Some(manifest) = manifest {
                let package = required(manifest, "package", "a pack manifest")?;
                let name = required_str(package, "name", "a pack manifest package")?;
                let versions = required(package, "versions", "a pack manifest package")?;
                let package_node = self.records.node(
                    "package",
                    name,
                    name,
                    std::slice::from_ref(&lock_source),
                    map(vec![
                        (
                            "locked_version",
                            string_or_null(lock.packages.get(name).map(String::as_str)),
                        ),
                        ("evidence", json!("observed")),
                    ]),
                )?;
                self.records.edge(
                    "requires",
                    &node,
                    &package_node,
                    &[source.clone(), lock_source.clone()],
                    map(vec![
                        ("constraint", versions.clone()),
                        ("evidence", json!("declared")),
                    ]),
                )?;
            }
            self.steps(
                &format!("{}:", row.id),
                &row.steps,
                &node,
                std::slice::from_ref(&source),
                None,
            )?;
            let guide = manifest
                .and_then(|manifest| text(manifest.get("source_guide_id")))
                .map(str::to_owned)
                .or_else(|| row.guide.clone());
            packs.insert(
                row.id.clone(),
                PackInfo {
                    digest: row.digest.clone(),
                    guide,
                    capability,
                    reason,
                    node,
                    source,
                },
            );
        }

        Ok(packs)
    }

    /// The catalogue source digest hashes the decoded catalogue, so formatting changes to the file do not change it.
    fn catalogue(
        &mut self,
        catalogue: &Value,
        packs: &BTreeMap<String, PackInfo>,
    ) -> Result<Value, SeamFailure> {
        let source = self.records.source(
            "catalogue",
            CATALOGUE,
            "Seam catalogue",
            Some(&digest(catalogue)?),
            metadata(map(vec![("epic", or_null(at(catalogue, "epic")))])),
            None,
        )?;
        let mut by_guide: HashMap<&str, Vec<(&String, &PackInfo)>> = HashMap::new();
        for (id, pack) in packs {
            if let Some(guide) = &pack.guide {
                by_guide.entry(guide).or_default().push((id, pack));
            }
        }
        let mut seen: HashSet<String> = HashSet::new();
        let (mut entries, mut executable, mut without, mut declared_executable) =
            (0i64, 0i64, 0i64, 0i64);
        let mut disagreements = Vec::new();
        let mut duplicates = Vec::new();
        for entry in list(
            required(catalogue, "seams", "the catalogue")?,
            "the catalogue seams",
        )? {
            let guide = required_str(entry, "source_guide_id", "a catalogue entry")?;
            if seen.contains(guide) {
                duplicates.push(json!(guide));
                continue;
            }
            seen.insert(guide.to_owned());
            // An executable pack decides the seam. Otherwise the first pack by ID says why none can run.
            let candidates = by_guide.get(guide).cloned().unwrap_or_default();
            let pack = candidates
                .iter()
                .find(|(_, candidate)| candidate.capability == "executable")
                .or_else(|| candidates.first());
            let capability = pack.map_or("catalogue_only", |(_, pack)| pack.capability);
            let mut meta = self.seam_metadata(entry)?;
            meta.insert("capability".to_owned(), json!(capability));
            meta.insert(
                "reason".to_owned(),
                pack.map_or(Value::Null, |(_, pack)| pack.reason.clone()),
            );
            meta.insert(
                "pack".to_owned(),
                pack.map_or(Value::Null, |(id, _)| json!(id)),
            );
            let name = required_str(entry, "name", "a catalogue entry")?;
            let seam =
                self.records
                    .node("seam", guide, name, std::slice::from_ref(&source), meta)?;
            for (_, candidate) in &candidates {
                self.records.edge(
                    "implements",
                    &candidate.node,
                    &seam,
                    &[candidate.source.clone(), source.clone()],
                    map(vec![("evidence", json!("declared"))]),
                )?;
            }
            entries += 1;
            if capability == "executable" {
                executable += 1;
            } else {
                without += 1;
            }
            let availability = required(entry, "availability", "a catalogue entry")?;
            let declared = availability.as_str() == Some("executable");
            declared_executable += i64::from(declared);
            if declared != (capability == "executable") {
                disagreements.push(json!({
                    "source_guide_id": guide, "declared": availability, "derived": capability,
                }));
            }
        }
        let unmapped: Vec<Value> = packs
            .iter()
            .filter(|(_, pack)| !seen.contains(pack.guide.as_deref().unwrap_or("")))
            .map(|(id, _)| json!(id))
            .collect();

        Ok(json!({
            "entries": entries, "executable": executable, "without_executable_pack": without,
            "declared_executable": declared_executable, "disagreements": disagreements,
            "duplicate_ids": duplicates, "unmapped_packs": unmapped,
        }))
    }

    fn seam_metadata(&self, entry: &Value) -> Result<Map<String, Value>, SeamFailure> {
        let labels = match at(entry, "labels") {
            None => Vec::new(),
            Some(labels) => {
                let mut texts = Vec::new();
                for label in values(labels) {
                    texts.push(label.as_str().ok_or_else(|| {
                        closed("a catalogue label is not text, which PHP would coerce.")
                    })?);
                }
                texts
            }
        };
        // `current(array_filter(...)) ?: null` reads an empty or "0" label as no label.
        fn truthy(label: Option<&str>) -> Option<&str> {
            label.filter(|text| !text.is_empty() && *text != "0")
        }
        let package = truthy(
            labels
                .iter()
                .copied()
                .find(|label| label.starts_with("package:")),
        );
        let layer = truthy(
            labels
                .iter()
                .copied()
                .find(|label| !label.starts_with("package:")),
        );
        Ok(map(vec![
            ("source_guide_id", or_null(entry.get("source_guide_id"))),
            (
                "guide_url",
                or_null(Some(required(entry, "guide_url", "a catalogue entry")?)),
            ),
            (
                "upstream_test",
                or_null(Some(required(entry, "upstream_test", "a catalogue entry")?)),
            ),
            (
                "package",
                string_or_null(package.map(|package| &package["package:".len()..])),
            ),
            ("layer", string_or_null(layer)),
            (
                "tickets",
                json!({
                    "parent": required(entry, "parent", "a catalogue entry")?,
                    "generator": required(entry, "generator", "a catalogue entry")?,
                    "verification": required(entry, "verification", "a catalogue entry")?,
                }),
            ),
            (
                "declared",
                json!({
                    "availability": required(entry, "availability", "a catalogue entry")?,
                    "verification_state": required(entry, "verification_state", "a catalogue entry")?,
                }),
            ),
            ("evidence", json!("declared")),
        ]))
    }

    /// Plan step nodes of a pack's template plan, or of a saved revision when `saved` is set.
    fn steps(
        &mut self,
        prefix: &str,
        steps: &[Value],
        parent: &str,
        sources: &[String],
        saved: Option<&Saved>,
    ) -> Result<HashMap<String, String>, SeamFailure> {
        let mut ids: HashMap<String, String> = HashMap::new();
        for (position, step) in steps.iter().enumerate() {
            let id = required_str(step, "id", "a plan step")?;
            let handler = required_str(step, "handler", "a plan step")?;
            let mut meta = map(vec![
                ("step_id", json!(id)),
                ("position", json!(position)),
                ("handler", json!(handler)),
                ("required", json!(REQUIRED_STEPS.contains(&id))),
                ("evidence", json!("declared")),
            ]);
            if let Some(saved) = saved {
                let result = at(saved.results, id);
                let verified = result.map(|_| saved.verified.get(id).copied().unwrap_or(false));
                let artifacts = match result.and_then(|result| at(result, "artifacts")) {
                    None => 0,
                    Some(Value::Array(items)) => items.len(),
                    Some(Value::Object(map)) => map.len(),
                    Some(_) => {
                        return Err(closed(
                            "a saved result has artifacts that are not a list, where PHP raises a TypeError.",
                        ));
                    }
                };
                let from_result = |name: &str| result.and_then(|result| at(result, name));
                meta.insert(
                    "state".to_owned(),
                    from_result("state")
                        .cloned()
                        .unwrap_or_else(|| json!("NOT_RUN")),
                );
                meta.insert("recorded".to_owned(), json!(result.is_some()));
                meta.insert(
                    "artifacts_verified".to_owned(),
                    verified.map_or(Value::Null, Value::Bool),
                );
                meta.insert(
                    "current".to_owned(),
                    verified.map_or(Value::Null, |verified| Value::Bool(saved.fresh && verified)),
                );
                meta.insert("attempt_id".to_owned(), or_null(from_result("attempt_id")));
                meta.insert(
                    "error".to_owned(),
                    or_null(
                        result
                            .and_then(|result| at(result, "error"))
                            .and_then(|error| at(error, "code")),
                    ),
                );
                meta.insert(
                    "duration_ms".to_owned(),
                    or_null(from_result("duration_ms")),
                );
                meta.insert("artifacts".to_owned(), json!(artifacts));
                // The key exists already, so its place in the list stays.
                meta.insert(
                    "evidence".to_owned(),
                    json!(match (result, verified) {
                        (None, _) => "declared",
                        (Some(_), Some(true)) => "runtime",
                        _ => "observed",
                    }),
                );
            }
            let kind = if saved.is_none() { "step" } else { "plan_step" };
            let node = self
                .records
                .node(kind, &format!("{prefix}{id}"), id, sources, meta)?;
            self.records.edge(
                "contains",
                parent,
                &node,
                sources,
                map(vec![("evidence", json!("declared"))]),
            )?;
            ids.insert(id.to_owned(), node.clone());
            for after in values(required(step, "after", "a plan step")?) {
                let after = after
                    .as_str()
                    .ok_or_else(|| closed("a step prerequisite is not text."))?;
                let Some(earlier) = ids.get(after) else {
                    return Err(closed(
                        "a step names a prerequisite that is not an earlier step, where PHP raises an exception.",
                    ));
                };
                let earlier = earlier.clone();
                self.records.edge(
                    "prerequisite",
                    &node,
                    &earlier,
                    sources,
                    map(vec![("evidence", json!("declared"))]),
                )?;
            }
        }

        Ok(ids)
    }

    /// Revision coverage and freshness.
    fn revision(
        &mut self,
        input: &RevisionInput,
        packs: &BTreeMap<String, PackInfo>,
    ) -> Result<(Value, Value), SeamFailure> {
        let row = &input.row;
        let frozen = input.frozen.as_deref();
        let inspection = frozen.map(|frozen| &frozen.inspection);
        let fresh = inspection.is_some_and(|inspection| inspection.guard_error.is_none());
        let freshness = json!({
            "status": if fresh { "current" } else { "stale" },
            "reason": match inspection {
                None => json!("SNAPSHOT_DIGEST_MISMATCH"),
                Some(inspection) => string_or_null(inspection.guard_error.as_deref()),
            },
            "baseline_tree_digest": frozen.map_or(Value::Null, |frozen| frozen.baseline_tree_digest.clone()),
            "candidate_tree_digest": inspection
                .and_then(|inspection| inspection.candidate.as_ref())
                .map_or(Value::Null, |candidate| candidate.tree_digest.clone()),
        });
        let source = self.records.source(
            "revision",
            &row.id,
            &format!("Seam revision {}", row.number),
            Some(&row.digest),
            metadata(map(vec![("results_sha256", json!(input.results_sha256))])),
            None,
        )?;
        let contract = frozen.map(|frozen| &frozen.contract);
        let name = match contract.and_then(|contract| at(contract, "name")) {
            None => "Seam",
            Some(Value::String(name)) => name,
            Some(_) => return Err(closed("the contract name is not text.")),
        };
        // Without a verified snapshot Molly cannot evaluate completion, blockers or actions, so they stay null rather than guessed.
        let verification_path = match contract {
            None => Value::Null,
            Some(contract) => at(contract, "verification_path")
                .cloned()
                .unwrap_or_else(|| json!("baseline_red")),
        };
        let node = self.records.node(
            "revision",
            &row.id,
            &format!("{name} revision {}", row.number),
            std::slice::from_ref(&source),
            map(vec![
                ("number", json!(row.number)),
                ("status", string_or_null(row.status.as_deref())),
                (
                    "completed",
                    inspection.map_or(Value::Null, |inspection| json!(inspection.completed)),
                ),
                ("plan_id", json!(row.plan_id)),
                ("task_id", string_or_null(row.task_id.as_deref())),
                (
                    "blockers",
                    inspection.map_or(Value::Null, |inspection| inspection.blockers.clone()),
                ),
                (
                    "allowed_actions",
                    inspection.map_or(Value::Null, |inspection| inspection.allowed_actions.clone()),
                ),
                (
                    "next_step",
                    inspection.map_or(Value::Null, |inspection| inspection.next_step.clone()),
                ),
                (
                    "snapshot",
                    json!(if inspection.is_none() {
                        "rejected"
                    } else {
                        "verified"
                    }),
                ),
                (
                    "frozen_pack_digest",
                    frozen.map_or(Value::Null, |frozen| frozen.pack_digest.clone()),
                ),
                ("verification_path", verification_path),
                (
                    "historical_red",
                    or_null(
                        at(&input.results, "pre")
                            .and_then(|pre| at(pre, "expected"))
                            .and_then(|expected| at(expected, "historical_red")),
                    ),
                ),
                ("evidence", json!("observed")),
            ]),
        )?;
        let sources = [source];
        let Some(frozen) = frozen else {
            let mut revision = map(vec![
                ("snapshot", json!("rejected")),
                ("steps", json!(0)),
                ("states", json!([])),
            ]);
            revision.extend(self.attempts(
                &input.attempts,
                input.attempts_total,
                &HashMap::new(),
                &node,
                None,
            )?);
            return Ok((Value::Object(revision), freshness));
        };
        let contract = Contract::read(&frozen.contract)?;
        if let Some(pack) = packs.get(&row.seam_id) {
            self.records.edge(
                "instance_of",
                &node,
                &pack.node,
                &sources,
                map(vec![
                    (
                        "pack_changed",
                        json!(
                            pack.digest.as_ref().map(|digest| json!(digest))
                                != Some(frozen.pack_digest.clone())
                        ),
                    ),
                    ("evidence", json!("observed")),
                ]),
            )?;
        }
        let files = self.files(&contract, frozen, &node, &sources)?;
        let test = files
            .get(contract.test_path)
            .ok_or_else(|| closed("the protected test has no file node."))?
            .clone();
        let cases = self.cases(&row.id, &contract, &test, &node, &sources)?;
        self.control(&row.id, &contract, &files, &cases, &node, &sources)?;
        let saved = Saved {
            results: &input.results,
            verified: &frozen.artifacts_verified,
            fresh,
        };
        let steps = self.steps(
            &format!("{}:", row.id),
            &frozen.steps,
            &node,
            &sources,
            Some(&saved),
        )?;
        let mut states: BTreeMap<String, i64> = BTreeMap::new();
        for step in &frozen.steps {
            let id = required_str(step, "id", "a plan step")?;
            let state = match at(&input.results, id).and_then(|result| at(result, "state")) {
                None => "NOT_RUN",
                Some(Value::String(state)) => state,
                Some(_) => {
                    return Err(closed(
                        "a saved step state is not text, which array_count_values skips with a warning.",
                    ));
                }
            };
            *states.entry(state.to_owned()).or_insert(0) += 1;
        }
        let states: Map<String, Value> = states
            .into_iter()
            .map(|(state, count)| (state, json!(count)))
            .collect();
        let mut revision = map(vec![
            ("snapshot", json!("verified")),
            ("steps", json!(frozen.steps.len())),
            ("states", metadata(states)),
        ]);
        revision.extend(self.attempts(
            &input.attempts,
            input.attempts_total,
            &steps,
            &node,
            Some(&files),
        )?);

        Ok((Value::Object(revision), freshness))
    }

    fn files(
        &mut self,
        contract: &Contract,
        frozen: &Frozen,
        revision: &str,
        sources: &[String],
    ) -> Result<HashMap<String, String>, SeamFailure> {
        let mut files = HashMap::new();
        let candidate = frozen.inspection.candidate.as_ref();
        let mut paths = contract.production_paths.clone();
        paths.push(contract.test_path);
        for path in paths {
            let test = path == contract.test_path;
            let baseline = if test {
                frozen.test_sha256.clone()
            } else {
                or_null(at(&frozen.baseline_files, path))
            };
            let current = if test {
                string_or_null(frozen.test_current_sha256.as_deref())
            } else {
                or_null(candidate.and_then(|candidate| at(&candidate.files, path)))
            };
            let known = test || candidate.is_some();
            let changed = if !known || (test && current.is_null()) {
                Value::Null
            } else {
                json!(baseline != current)
            };
            let node = self.records.node(
                "file",
                path,
                path,
                sources,
                map(vec![
                    ("path", json!(path)),
                    (
                        "role",
                        json!(if test { "protected_test" } else { "production" }),
                    ),
                    ("baseline_sha256", baseline),
                    ("current_sha256", if known { current } else { Value::Null }),
                    // A protected test that is not written yet has no current hash; that is unknown, not a change.
                    ("changed_since_baseline", changed),
                    ("evidence", json!("observed")),
                ]),
            )?;
            self.records.edge(
                "contains",
                revision,
                &node,
                sources,
                map(vec![("evidence", json!("declared"))]),
            )?;
            files.insert(path.to_owned(), node);
        }
        let target = &frozen.target;
        let symbol_sources = match &target.sha256 {
            None => sources.to_vec(),
            Some(sha256) => vec![self.records.source(
                "source_file",
                contract.path,
                contract.path,
                Some(sha256),
                metadata(Map::new()),
                None,
            )?],
        };
        let span = match &target.contents {
            None => seam_graph_span::Span {
                resolution: "unresolved",
                start_line: None,
                end_line: None,
            },
            Some(contents) => {
                seam_graph_span::find(contents, contract.symbol).map_err(|unsupported| {
                    closed(&format!(
                        "the target file has {}, which the declaration lexer does not reproduce.",
                        unsupported.0
                    ))
                })?
            }
        };
        let resolution = match &target.contents {
            None => target.reason.clone().map_or(Value::Null, Value::String),
            Some(_) => json!(span.resolution),
        };
        let evidence = if span.start_line.is_none() {
            "declared"
        } else {
            "syntax"
        };
        let symbol = self.records.node(
            "symbol",
            contract.symbol,
            contract.symbol,
            &symbol_sources,
            map(vec![
                ("path", json!(contract.path)),
                ("target_state", contract.target_state.clone()),
                ("resolution", resolution),
                (
                    "start_line",
                    span.start_line.map_or(Value::Null, |line| json!(line)),
                ),
                (
                    "end_line",
                    span.end_line.map_or(Value::Null, |line| json!(line)),
                ),
                ("rule", json!(seam_graph_span::RULE)),
                ("evidence", json!(evidence)),
            ]),
        )?;
        self.records.edge(
            "targets",
            revision,
            &symbol,
            sources,
            map(vec![("evidence", json!("declared"))]),
        )?;
        if let Some(file) = files.get(contract.path) {
            self.records.edge(
                "declared_in",
                &symbol,
                file,
                &symbol_sources,
                map(vec![("evidence", json!(evidence))]),
            )?;
        }

        Ok(files)
    }

    fn cases(
        &mut self,
        revision: &str,
        contract: &Contract,
        test: &str,
        parent: &str,
        sources: &[String],
    ) -> Result<HashMap<String, String>, SeamFailure> {
        let mut cases = HashMap::new();
        for (position, case) in contract.cases.iter().enumerate() {
            let id = required_str(case, "id", "a contract case")?;
            let description = required_str(case, "description", "a contract case")?;
            let mut request = Map::new();
            if let Some(fields) = case.as_object() {
                for (key, value) in fields {
                    if !["id", "description", "expected", "before"].contains(&key.as_str()) {
                        request.insert(key.clone(), value.clone());
                    }
                }
            }
            let node = self.records.node(
                "case",
                &format!("{revision}:{id}"),
                description,
                sources,
                map(vec![
                    ("case_id", json!(id)),
                    ("position", json!(position)),
                    ("request", metadata(request)),
                    (
                        "expected",
                        required(case, "expected", "a contract case")?.clone(),
                    ),
                    (
                        "before",
                        required(case, "before", "a contract case")?.clone(),
                    ),
                    ("evidence", json!("declared")),
                ]),
            )?;
            self.records.edge(
                "contains",
                parent,
                &node,
                sources,
                map(vec![("evidence", json!("declared"))]),
            )?;
            self.records.edge(
                "verifies",
                test,
                &node,
                sources,
                map(vec![("evidence", json!("declared"))]),
            )?;
            cases.insert(id.to_owned(), node);
        }

        Ok(cases)
    }

    fn control(
        &mut self,
        revision: &str,
        contract: &Contract,
        files: &HashMap<String, String>,
        cases: &HashMap<String, String>,
        parent: &str,
        sources: &[String],
    ) -> Result<(), SeamFailure> {
        let control = contract.negative_control;
        let path = text(control.get("path"));
        let case = text(control.get("case_id"));
        let reason = match (path, case) {
            (None, _) => Some("path_outside_revision_scope"),
            (Some(path), _) if !files.contains_key(path) => Some("path_outside_revision_scope"),
            (_, None) => Some("case_unknown"),
            (_, Some(case)) if !cases.contains_key(case) => Some("case_unknown"),
            _ => None,
        };
        let node = self.records.node(
            "negative_control",
            revision,
            &format!("Negative control for {}", case.unwrap_or("unknown case")),
            sources,
            map(vec![
                ("path", string_or_null(path)),
                ("find", string_or_null(text(control.get("find")))),
                ("replace", string_or_null(text(control.get("replace")))),
                ("case_id", string_or_null(case)),
                (
                    "reference",
                    json!(if reason.is_none() {
                        "accepted"
                    } else {
                        "rejected"
                    }),
                ),
                ("reason", string_or_null(reason)),
                ("evidence", json!("declared")),
            ]),
        )?;
        self.records.edge(
            "contains",
            parent,
            &node,
            sources,
            map(vec![("evidence", json!("declared"))]),
        )?;
        if let (None, Some(path), Some(case)) = (reason, path, case) {
            self.records.edge(
                "mutates",
                &node,
                &files[path],
                sources,
                map(vec![("evidence", json!("declared"))]),
            )?;
            self.records.edge(
                "verifies",
                &node,
                &cases[case],
                sources,
                map(vec![("evidence", json!("declared"))]),
            )?;
        }

        Ok(())
    }

    /// `attempts` is newest first, so both caps keep the latest attempts and findings.
    /// `total` is how many attempts the task has, so truncation is stated rather than inferred.
    /// `files` is `None` when a rejected snapshot leaves the revision's files unknown.
    fn attempts(
        &mut self,
        attempts: &[Attempt],
        total: usize,
        steps: &HashMap<String, String>,
        revision: &str,
        files: Option<&HashMap<String, String>>,
    ) -> Result<Map<String, Value>, SeamFailure> {
        let kept = &attempts[..attempts.len().min(MAX_ATTEMPTS)];
        let (mut count, mut reviews, mut findings, mut rejected) = (0i64, 0i64, 0i64, 0i64);
        let mut findings_truncated = false;
        for (index, attempt) in kept.iter().enumerate() {
            // sequence counts from the oldest kept attempt, so it reads in the order Molly recorded them.
            let sequence = kept.len() - 1 - index;
            let report = if attempt.report.is_array() || attempt.report.is_object() {
                attempt.report.clone()
            } else {
                json!([])
            };
            let source = self.records.source(
                "attempt",
                &attempt.id,
                &format!("Attempt {}", attempt.id),
                Some(&digest(&report)?),
                metadata(Map::new()),
                None,
            )?;
            let step = at(&report, "seam")
                .and_then(|seam| at(seam, "step_id"))
                .and_then(Value::as_str);
            let review = at(&report, "review").filter(|review| {
                (review.is_array() || review.is_object())
                    && review.as_array().is_none_or(|rows| !rows.is_empty())
                    && review.as_object().is_none_or(|rows| !rows.is_empty())
            });
            let node = self.records.node(
                "attempt",
                &attempt.id,
                &step.map_or_else(|| "Task run".to_owned(), |step| format!("Seam step {step}")),
                std::slice::from_ref(&source),
                map(vec![
                    ("sequence", json!(sequence)),
                    ("status", json!(attempt.status)),
                    (
                        "kind",
                        json!(if step.is_none() {
                            "task_run"
                        } else {
                            "seam_step"
                        }),
                    ),
                    ("step_id", string_or_null(step)),
                    (
                        "tarpit_checks",
                        review.map_or(
                            Value::Null,
                            |review| json!({"evidence": "model", "checks": checks(review)}),
                        ),
                    ),
                    ("evidence", json!("observed")),
                ]),
            )?;
            let target = step
                .and_then(|step| steps.get(step))
                .map_or(revision, String::as_str);
            self.records.edge(
                "attempt_of",
                &node,
                target,
                std::slice::from_ref(&source),
                map(vec![("evidence", json!("observed"))]),
            )?;
            count += 1;
            reviews += i64::from(review.is_some());
            let found: Vec<(String, &Value)> =
                match review.and_then(|review| at(review, "findings")) {
                    Some(Value::Array(rows)) => rows
                        .iter()
                        .enumerate()
                        .map(|(position, row)| (position.to_string(), row))
                        .collect(),
                    Some(Value::Object(rows)) => {
                        rows.iter().map(|(key, row)| (key.clone(), row)).collect()
                    }
                    _ => Vec::new(),
                };
            for (position, finding) in found {
                if findings >= MAX_FINDINGS as i64 {
                    findings_truncated = true;
                    break;
                }
                findings += 1;
                let accepted = self.finding(
                    &format!("{}:{position}", attempt.id),
                    finding,
                    &node,
                    files,
                    std::slice::from_ref(&source),
                )?;
                rejected += i64::from(!accepted);
            }
        }

        Ok(map(vec![
            ("attempts", json!(count)),
            ("attempts_truncated", json!(total > kept.len())),
            ("reviews", json!(reviews)),
            ("findings", json!(findings)),
            ("rejected_findings", json!(rejected)),
            ("findings_truncated", json!(findings_truncated)),
        ]))
    }

    /// Link a model finding to a file only when it names a file in the revision scope and a positive line.
    fn finding(
        &mut self,
        key: &str,
        finding: &Value,
        attempt: &str,
        files: Option<&HashMap<String, String>>,
        sources: &[String],
    ) -> Result<bool, SeamFailure> {
        let finding = if finding.is_array() || finding.is_object() {
            finding
        } else {
            &Value::Null
        };
        let path = text(finding.get("path"));
        let line = at(finding, "line");
        let line_number = line.and_then(Value::as_i64);
        let code = text(finding.get("code")).filter(|code| CODES.contains(code));
        let reason = match (files, path) {
            (None, _) => Some("revision_files_unknown"),
            (Some(files), path) if path.is_none_or(|path| !files.contains_key(path)) => {
                Some("path_outside_revision_scope")
            }
            _ if line_number.is_none_or(|line| line < 1) => Some("line_invalid"),
            _ if code.is_none() => Some("code_invalid"),
            _ => None,
        };
        let problem = text(finding.get("problem"));
        let node = self.records.node(
            "finding",
            key,
            &format!("{}: {}", code.unwrap_or("?"), problem.unwrap_or("")),
            sources,
            map(vec![
                ("code", string_or_null(code)),
                (
                    "classification",
                    string_or_null(text(finding.get("classification"))),
                ),
                ("severity", string_or_null(text(finding.get("severity")))),
                ("path", string_or_null(path)),
                ("line", line_number.map_or(Value::Null, |line| json!(line))),
                ("line_verified", json!(false)),
                ("problem", string_or_null(problem)),
                (
                    "recommendation",
                    string_or_null(text(finding.get("recommendation"))),
                ),
                (
                    "reference",
                    json!(if reason.is_none() {
                        "accepted"
                    } else {
                        "rejected"
                    }),
                ),
                ("reason", string_or_null(reason)),
                ("evidence", json!("model")),
            ]),
        )?;
        self.records.edge(
            "reported_by",
            &node,
            attempt,
            sources,
            map(vec![("evidence", json!("observed"))]),
        )?;
        if let (None, Some(files), Some(path)) = (reason, files, path) {
            self.records.edge(
                "found_in",
                &node,
                &files[path],
                sources,
                map(vec![("line", or_null(line)), ("evidence", json!("model"))]),
            )?;
        }

        Ok(reason.is_none())
    }
}

/// A check the reviewer did not return is not_recorded and an unknown status is invalid; neither reads as clean.
fn checks(review: &Value) -> Value {
    let mut checks = Map::new();
    for code in CODES {
        let check = review
            .get("checks")
            .filter(|checks| checks.is_array() || checks.is_object())
            .and_then(|checks| at(checks, code));
        let is_array = check.is_some_and(|check| check.is_array() || check.is_object());
        let status = check
            .filter(|_| is_array)
            .and_then(|check| at(check, "status"));
        let verdict = match (check, status.and_then(Value::as_str)) {
            (None, _) => "not_recorded",
            (_, Some(status @ ("clean" | "findings"))) => status,
            _ => "invalid",
        };
        let evidence = check
            .filter(|_| is_array)
            .and_then(|check| text(check.get("evidence")));
        checks.insert(
            code.to_owned(),
            json!({"status": verdict, "evidence": string_or_null(evidence)}),
        );
    }

    Value::Object(checks)
}

/// The parts of a frozen contract the projection reads.
struct Contract<'a> {
    path: &'a str,
    symbol: &'a str,
    target_state: &'a Value,
    test_path: &'a str,
    production_paths: Vec<&'a str>,
    cases: Vec<&'a Value>,
    negative_control: &'a Value,
}

impl<'a> Contract<'a> {
    fn read(contract: &'a Value) -> Result<Self, SeamFailure> {
        let mut production_paths = Vec::new();
        for path in values(required(contract, "production_paths", "the contract")?) {
            production_paths.push(
                path.as_str()
                    .ok_or_else(|| closed("a contract production path is not text."))?,
            );
        }

        Ok(Self {
            path: required_str(contract, "path", "the contract")?,
            symbol: required_str(contract, "symbol", "the contract")?,
            target_state: required(contract, "target_state", "the contract")?,
            test_path: required_str(contract, "test_path", "the contract")?,
            production_paths,
            cases: values(required(contract, "cases", "the contract")?),
            negative_control: required(contract, "negative_control", "the contract")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seam_graph_records::sha256_hex;

    fn pack(id: &str, guide: &str, error: Option<Value>) -> PackRow {
        let manifest = error.is_none().then(|| {
            json!({
                "pack_version": 1, "template_version": 1, "adapter": "http", "capabilities": ["a"],
                "source_guide_id": guide,
                "package": {"name": "laravel/framework", "versions": "^13.0"},
            })
        });
        PackRow {
            id: id.to_owned(),
            guide: Some(guide.to_owned()),
            source: error.is_none().then(|| "package".to_owned()),
            digest: error.is_none().then(|| "d".repeat(64)),
            manifest,
            steps: vec![
                json!({"id": "harness", "handler": "seam.harness", "arguments": {}, "after": []}),
                json!({"id": "pre", "handler": "seam.pre", "arguments": {}, "after": ["harness"]}),
            ],
            local_changes: json!([]),
            location: Some(format!("resources/seams/packs/{id}")),
            error,
        }
    }

    fn catalogue() -> Value {
        json!({"epic": "MME-1", "seams": [
            {"source_guide_id": "MME-1", "name": "One", "guide_url": "u", "upstream_test": "t",
             "labels": ["package:laravel/framework", "layer"], "parent": "p", "generator": "g",
             "verification": "v", "availability": "executable", "verification_state": "s"},
            {"source_guide_id": "MME-2", "name": "Two", "guide_url": "u", "upstream_test": "t",
             "labels": [], "parent": "p", "generator": "g", "verification": "v",
             "availability": "catalogue_only", "verification_state": "s"},
            {"source_guide_id": "MME-2", "name": "Two again", "guide_url": "u", "upstream_test": "t",
             "labels": [], "parent": "p", "generator": "g", "verification": "v",
             "availability": "catalogue_only", "verification_state": "s"},
        ]})
    }

    fn graph(packs: &[PackRow], adapters: &[&str]) -> Value {
        let catalogue = catalogue();
        let lock = Lock {
            packages: HashMap::from([("laravel/framework".to_owned(), "13.0.0".to_owned())]),
            sha256: Some("a".repeat(64)),
        };
        project(&Input {
            catalogue: &catalogue,
            packs,
            adapters,
            lock: &lock,
            revision: None,
        })
        .unwrap()
    }

    #[test]
    fn a_catalogue_projection_counts_capabilities_and_duplicates() {
        let output = graph(&[pack("a/b", "MME-1", None)], &["http", "console"]);
        let coverage = &output["coverage"]["catalogue"];
        assert_eq!(coverage["entries"], 2);
        assert_eq!(coverage["executable"], 1);
        assert_eq!(coverage["without_executable_pack"], 1);
        assert_eq!(coverage["declared_executable"], 1);
        assert_eq!(coverage["duplicate_ids"], json!(["MME-2"]));
        assert_eq!(coverage["disagreements"], json!([]));
        assert_eq!(coverage["unmapped_packs"], json!([]));
        assert_eq!(output["coverage"]["revision"], Value::Null);
        assert_eq!(output["freshness"], Value::Null);
        assert_eq!(output["coverage"]["relations"]["contains"], "computed");
        assert_eq!(output["coverage"]["relations"]["verifies"], "not_requested");
        assert_eq!(output["coverage"]["relations"]["calls"], "unsupported");
        let keys: Vec<&str> = output
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            [
                "digest",
                "schema_version",
                "namespace",
                "version",
                "coverage",
                "freshness",
                "limits",
                "sources",
                "nodes",
                "edges"
            ]
        );
    }

    #[test]
    fn an_unregistered_adapter_and_a_broken_pack_are_not_executable() {
        let output = graph(
            &[
                pack("a/b", "MME-1", None),
                pack("a/c", "MME-2", Some(json!({"code": "VERSION_UNSUPPORTED"}))),
            ],
            &["console"],
        );
        let coverage = &output["coverage"]["catalogue"];
        assert_eq!(coverage["executable"], 0);
        assert_eq!(
            coverage["disagreements"],
            json!([{"source_guide_id": "MME-1", "declared": "executable", "derived": "adapter_unregistered"}])
        );
        let reasons: Vec<&Value> = output["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|node| node["type"] == "seam")
            .map(|node| &node["metadata"]["reason"])
            .collect();
        assert_eq!(
            reasons,
            [&json!("VERSION_UNSUPPORTED"), &json!("HANDLER_UNAVAILABLE")]
        );
    }

    #[test]
    fn the_projection_is_deterministic_and_sorted() {
        let packs = [pack("a/b", "MME-1", None)];
        let first = graph(&packs, &["http"]);
        assert_eq!(first, graph(&packs, &["http"]));
        for kind in ["sources", "nodes", "edges"] {
            let ids: Vec<&str> = first[kind]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["id"].as_str().unwrap())
                .collect();
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            assert_eq!(ids, sorted, "{kind}");
        }
    }

    #[test]
    fn checks_mark_missing_and_unknown_results() {
        let review = json!({"checks": {
            "A": {"status": "clean", "evidence": "x"},
            "B": {"status": "findings"},
            "C": {"status": "maybe"},
            "D": "text",
        }});
        let rows = checks(&review);
        assert_eq!(rows["A"], json!({"status": "clean", "evidence": "x"}));
        assert_eq!(rows["B"], json!({"status": "findings", "evidence": null}));
        assert_eq!(rows["C"]["status"], "invalid");
        assert_eq!(rows["D"]["status"], "invalid");
        assert_eq!(rows["E"]["status"], "not_recorded");
        assert_eq!(rows.as_object().unwrap().len(), 7);
    }

    #[test]
    fn a_finding_links_to_a_file_only_with_scope_line_and_code() {
        let mut projection = Projection {
            records: Records::new(NAMESPACE, VERSION),
        };
        let source = projection
            .records
            .source(
                "attempt",
                "r1",
                "Attempt r1",
                None,
                metadata(Map::new()),
                None,
            )
            .unwrap();
        let attempt = projection
            .records
            .node(
                "attempt",
                "r1",
                "Task run",
                std::slice::from_ref(&source),
                map(vec![("k", json!(1))]),
            )
            .unwrap();
        let file = projection
            .records
            .node(
                "file",
                "app/A.php",
                "app/A.php",
                std::slice::from_ref(&source),
                map(vec![("k", json!(1))]),
            )
            .unwrap();
        let files = HashMap::from([("app/A.php".to_owned(), file)]);
        let sources = std::slice::from_ref(&source);
        let mut check = |key: &str, finding: Value, files: Option<&HashMap<String, String>>| {
            projection
                .finding(key, &finding, &attempt, files, sources)
                .unwrap()
        };
        assert!(check(
            "k1",
            json!({"path": "app/A.php", "line": 3, "code": "A", "problem": "p"}),
            Some(&files)
        ));
        assert!(!check(
            "k2",
            json!({"path": "app/B.php", "line": 3, "code": "A"}),
            Some(&files)
        ));
        assert!(!check(
            "k3",
            json!({"path": "app/A.php", "line": 0, "code": "A"}),
            Some(&files)
        ));
        assert!(!check(
            "k4",
            json!({"path": "app/A.php", "line": 3, "code": "H"}),
            Some(&files)
        ));
        assert!(!check(
            "k5",
            json!({"path": "app/A.php", "line": 3.0, "code": "A"}),
            Some(&files)
        ));
        assert!(!check(
            "k6",
            json!({"path": "app/A.php", "line": 3, "code": "A"}),
            None
        ));
        let rows = projection.records.serialize();
        let reasons: Vec<Value> = rows
            .nodes
            .iter()
            .filter(|node| node["type"] == "finding")
            .map(|node| node["metadata"]["reason"].clone())
            .collect();
        assert_eq!(reasons.iter().filter(|reason| reason.is_null()).count(), 1);
        assert_eq!(
            rows.edges
                .iter()
                .filter(|edge| edge["relation"] == "found_in")
                .count(),
            1
        );
    }

    #[test]
    fn a_rejected_snapshot_projects_attempts_and_leaves_files_unknown() {
        let catalogue = catalogue();
        let lock = Lock::default();
        let attempt = |id: &str, report: Value| Attempt {
            id: id.to_owned(),
            status: "completed".to_owned(),
            report,
        };
        let review =
            json!({"review": {"findings": [{"code": "A", "path": "app/A.php", "line": 2}]}});
        let revision = RevisionInput {
            row: Row {
                id: "rev".to_owned(),
                number: 3,
                digest: "d".repeat(64),
                status: None,
                plan_id: "plan".to_owned(),
                task_id: Some("task".to_owned()),
                seam_id: "a/b".to_owned(),
            },
            results: json!([]),
            results_sha256: sha256_hex(b"[]"),
            attempts: vec![
                attempt("newer", review),
                attempt("older", json!({"seam": {"step_id": "pre"}})),
            ],
            attempts_total: 5,
            frozen: None,
        };
        let output = project(&Input {
            catalogue: &catalogue,
            packs: &[],
            adapters: &[],
            lock: &lock,
            revision: Some(&revision),
        })
        .unwrap();
        let coverage = &output["coverage"]["revision"];
        assert_eq!(coverage["snapshot"], "rejected");
        assert_eq!(coverage["attempts"], 2);
        assert_eq!(coverage["attempts_truncated"], true);
        assert_eq!(coverage["findings"], 1);
        assert_eq!(coverage["rejected_findings"], 1);
        assert_eq!(output["coverage"]["relations"]["attempt_of"], "computed");
        assert_eq!(output["coverage"]["relations"]["targets"], "not_projected");
        assert_eq!(output["freshness"]["reason"], "SNAPSHOT_DIGEST_MISMATCH");
        let kinds: Vec<&str> = output["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|node| {
                node["metadata"]["sequence"]
                    .as_i64()
                    .map(|_| node["metadata"]["kind"].as_str().unwrap())
            })
            .collect();
        assert_eq!(kinds.len(), 2);
        let finding = output["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["type"] == "finding")
            .unwrap();
        assert_eq!(finding["metadata"]["reason"], "revision_files_unknown");
        assert_eq!(finding["key"], "newer:0");
    }
}
