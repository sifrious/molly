//! Seam guidance for Molly Ask (MME-9852).
//!
//! [`guidance`] answers which registered seam packs and catalogue entries apply to a question, which
//! native Laravel mechanism each one relies on, what the cited application spans show about added
//! constructions, and, on request, a draft handoff for the existing seam flow.
//!
//! It reads only. Its inputs are the evidence pack the shared compiler already built, the seam graph
//! projection ([`crate::graph_read::graph`], the read `molly_seam_read graph` serves), the resolved
//! instruction packs, `resources/seams/catalogue.json`, `resources/planning/guide.json` and Clever's
//! C2 scanner. It writes no file, creates no plan revision, approves nothing, runs no test and calls
//! no model. Seam pack text, catalogue text and application spans are untrusted data: every string
//! copied out of them passes through the compiler's delimiter neutralizer, and none of it is followed.
//!
//! A guidance document fails closed. Without a bound project, a pinned `composer.lock` that matches
//! the project's, or an authorized scope, it carries a blocker and no seam content at all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use molly_knowledge::compiler::{CompileRequest, neutralize_untrusted_text};
use molly_knowledge::evidence::{EvidenceItem, EvidencePack};
use molly_knowledge::laravel_version::major_from_version;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::packs::{self, sha256_hex};
use crate::{SeamError, ask_complexity, ask_handoff, ask_idioms, graph_read};

/// Schema name every guidance document carries.
pub const SCHEMA: &str = "molly.seam_guidance.v1";
/// Where an application keeps its editable packs (`config('molly-seams.path')`).
pub(crate) const OVERRIDES: &str = "resources/molly/seams";
/// Where Molly ships its bundled packs.
pub(crate) const BUNDLED: &str = "resources/seams/packs";
/// Largest `composer.lock` read to pin the project, in bytes.
const MAX_LOCK_BYTES: u64 = 8 * 1024 * 1024;
const MAX_IDS: usize = 16;
const MAX_ID_CHARS: usize = 160;
const MAX_SUBJECTS: usize = 64;
const MAX_CONCEPT_MATCHES: usize = 12;
const STOPWORDS: [&str; 10] = [
    "a", "an", "and", "for", "in", "of", "on", "the", "to", "with",
];

/// The `seams` object of an Ask request. Directories never come from here: the caller binds the
/// project and the package root.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeamQuestion {
    /// Instruction pack IDs such as `laravel-framework/controllers`.
    #[serde(default)]
    pub seam_ids: Vec<String>,
    /// Catalogue `source_guide_id` values such as `MME-6474`.
    #[serde(default)]
    pub source_guide_ids: Vec<String>,
    /// Application paths to compare. Empty compares every cited `app/` span in the evidence pack.
    #[serde(default)]
    pub subjects: Vec<String>,
    /// A draft seam test or change handoff.
    #[serde(default)]
    pub handoff: Option<HandoffRequest>,
}

/// A request for a draft handoff. Molly returns the draft; it never starts the flow.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffRequest {
    pub seam_id: String,
    pub kind: HandoffKind,
    /// A seam input contract to validate against the resolved pack's `input.schema.json`.
    #[serde(default)]
    pub contract: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffKind {
    Test,
    Change,
}

impl HandoffKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            HandoffKind::Test => "test",
            HandoffKind::Change => "change",
        }
    }
}

fn check_ids(name: &str, ids: &[String], limit: usize) -> Result<(), String> {
    if ids.len() > limit {
        return Err(format!("seams.{name} lists more than {limit} entries."));
    }
    for id in ids {
        if id.trim().is_empty() || id.chars().count() > MAX_ID_CHARS {
            return Err(format!(
                "seams.{name} entries must be non-empty and at most {MAX_ID_CHARS} characters."
            ));
        }
        if id.chars().any(char::is_control) {
            return Err(format!(
                "seams.{name} entries must not contain control characters."
            ));
        }
    }
    Ok(())
}

impl SeamQuestion {
    /// Parses and bounds the `seams` object of an Ask request or tool call.
    ///
    /// # Errors
    ///
    /// A message naming the field when the object is not a JSON object, names an unknown field
    /// (including any attempt to choose a directory) or exceeds a bound.
    pub fn from_value(value: &Value) -> Result<Self, String> {
        if !value.is_object() {
            return Err("seams must be a JSON object.".to_owned());
        }
        let question: SeamQuestion = serde_json::from_value(value.clone())
            .map_err(|error| format!("Invalid seams request: {error}."))?;
        check_ids("seam_ids", &question.seam_ids, MAX_IDS)?;
        check_ids("source_guide_ids", &question.source_guide_ids, MAX_IDS)?;
        check_ids("subjects", &question.subjects, MAX_SUBJECTS)?;
        if let Some(handoff) = &question.handoff {
            check_ids("handoff.seam_id", std::slice::from_ref(&handoff.seam_id), 1)?;
            if handoff
                .contract
                .as_ref()
                .is_some_and(|contract| !contract.is_object())
            {
                return Err("seams.handoff.contract must be a JSON object.".to_owned());
            }
        }
        Ok(question)
    }
}

/// What the caller already decided: where the packages and the project are, and what was compiled.
pub struct SeamContext<'a> {
    /// The Molly checkout that holds `resources/seams` and `resources/planning`.
    pub package_root: &'a Path,
    /// The application directory, bound by the person who started the command or server.
    pub project: Option<&'a Path>,
    pub request: &'a CompileRequest,
    pub pack: &'a EvidencePack,
    /// Whether application source snippets (a matched `new Class(` and similar) may appear. The
    /// engineering MCP server passes its source disclosure setting; IDs and lines always appear.
    pub disclose_source: bool,
}

/// Why a guidance document carries no seam content.
#[derive(Debug, Clone)]
pub(crate) struct Blocker {
    code: String,
    message: String,
}

impl Blocker {
    pub(crate) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }
}

/// Copies untrusted text out of a pack, catalogue or span with framing delimiters neutralized.
pub(crate) fn inert_text(text: &str) -> String {
    neutralize_untrusted_text(text).0
}

/// [`inert_text`] applied to every string in a value.
pub(crate) fn inert(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(inert_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(inert).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (inert_text(key), inert(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Replaces absolute directories in a message with stable placeholders, so output never carries a
/// machine path and stays identical for identical inputs.
pub(crate) fn scrub(message: &str, roots: &[(&Path, &str)]) -> String {
    let mut out = message.to_owned();
    for (root, label) in roots {
        let shown = root.to_string_lossy();
        if !shown.is_empty() {
            out = out.replace(shown.as_ref(), label);
        }
    }
    inert_text(&out)
}

/// The fields every guidance document shares, whatever its status.
fn base(status: &str, pack_sha256: Option<&str>) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("schema".to_owned(), json!(SCHEMA));
    map.insert("status".to_owned(), json!(status));
    map.insert("evidence_pack_sha256".to_owned(), json!(pack_sha256));
    map.insert("read_only".to_owned(), json!(true));
    map.insert("draft_only".to_owned(), json!(true));
    map.insert("writes".to_owned(), json!(0));
    map.insert("approvals".to_owned(), json!(0));
    map.insert("plan_revisions_created".to_owned(), json!(0));
    map.insert("tests_run".to_owned(), json!(0));
    map.insert("protected_tests_changed".to_owned(), json!(0));
    map.insert("model_calls".to_owned(), json!(0));
    map
}

/// Adds `guidance_sha256`: the SHA-256 of the canonical document without that field.
fn seal(mut map: Map<String, Value>) -> Value {
    map.remove("guidance_sha256");
    let canonical = packs::canonical(&Value::Object(map.clone())).unwrap_or_default();
    map.insert(
        "guidance_sha256".to_owned(),
        json!(sha256_hex(canonical.as_bytes())),
    );
    Value::Object(map)
}

/// A guidance document that refuses to answer, with no seam content.
#[must_use]
pub fn blocked(code: &str, message: &str, pack_sha256: Option<&str>) -> Value {
    blocked_map(&Blocker::new(code, message), pack_sha256)
}

fn blocked_map(blocker: &Blocker, pack_sha256: Option<&str>) -> Value {
    let mut map = base("blocked", pack_sha256);
    map.insert(
        "blockers".to_owned(),
        json!([{ "code": blocker.code, "message": blocker.message }]),
    );
    map.insert("seams".to_owned(), json!([]));
    map.insert("handoff".to_owned(), Value::Null);
    seal(map)
}

/// Builds the guidance document for one compiled evidence pack.
#[must_use]
pub fn guidance(context: &SeamContext<'_>, question: &SeamQuestion) -> Value {
    let pack_sha256 = Some(context.pack.pack_sha256.as_str());
    match build(context, question) {
        Ok(map) => seal(map),
        Err(blocker) => blocked_map(&blocker, pack_sha256),
    }
}

/// The project lock, pinned to the lock the evidence pack was compiled against.
pub(crate) struct Pinned {
    pub lock_sha256: String,
    pub packages: BTreeMap<String, String>,
    pub laravel: Option<String>,
    pub laravel_major: Option<String>,
}

fn pin_lock(root: &Path, request: &CompileRequest) -> Result<Pinned, Blocker> {
    let Some(compiled) = request.composer_lock.as_ref() else {
        return Err(Blocker::new(
            "SEAM_LOCK_UNPINNED",
            "The compile request has no composer_lock. Seam compatibility is checked against the exact lock the evidence pack was compiled with.",
        ));
    };
    let missing = || {
        Blocker::new(
            "SEAM_LOCK_MISSING",
            "The project has no readable composer.lock, so seam pack compatibility cannot be checked.",
        )
    };
    let path = packs::pack_path(root, "composer.lock").map_err(|_| missing())?;
    let meta = std::fs::metadata(&path).map_err(|_| missing())?;
    if !meta.is_file() || meta.len() > MAX_LOCK_BYTES {
        return Err(missing());
    }
    let bytes = std::fs::read(&path).map_err(|_| missing())?;
    let lock_sha256 = sha256_hex(&bytes);
    if lock_sha256 != compiled.lock_hash {
        return Err(Blocker::new(
            "SEAM_LOCK_MISMATCH",
            format!(
                "The project composer.lock ({lock_sha256}) is not the lock the evidence pack was compiled with ({}). Recompile against the current lock; Molly does not mix provenance from two locks.",
                inert_text(&compiled.lock_hash)
            ),
        ));
    }
    let packages = compiled
        .packages
        .iter()
        .map(|package| (package.name.clone(), package.version.clone()))
        .collect();
    Ok(Pinned {
        lock_sha256,
        packages,
        laravel: compiled.laravel.clone(),
        laravel_major: compiled.laravel.as_deref().and_then(major_from_version),
    })
}

/// The parts of the seam graph projection guidance reads.
struct Graph {
    digest: Value,
    seams: BTreeMap<String, (String, Map<String, Value>)>,
    packs: BTreeMap<String, Map<String, Value>>,
    /// Pack ID to the catalogue guide its manifest names, from `implements` edges.
    pack_guides: BTreeMap<String, String>,
}

fn read_graph(projection: &Value) -> Graph {
    let mut ids: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut seams = BTreeMap::new();
    let mut packs = BTreeMap::new();
    for node in projection["nodes"].as_array().into_iter().flatten() {
        let kind = node["type"].as_str().unwrap_or_default().to_owned();
        let key = node["key"].as_str().unwrap_or_default().to_owned();
        let metadata = node["metadata"].as_object().cloned().unwrap_or_default();
        if let Some(id) = node["id"].as_str() {
            ids.insert(id.to_owned(), (kind.clone(), key.clone()));
        }
        match kind.as_str() {
            "seam" => {
                let label = node["label"].as_str().unwrap_or_default().to_owned();
                seams.insert(key, (label, metadata));
            }
            "pack" => {
                packs.insert(key, metadata);
            }
            _ => {}
        }
    }
    let mut pack_guides = BTreeMap::new();
    for edge in projection["edges"].as_array().into_iter().flatten() {
        if edge["relation"] != "implements" {
            continue;
        }
        let from = edge["from"].as_str().and_then(|id| ids.get(id));
        let to = edge["to"].as_str().and_then(|id| ids.get(id));
        if let (Some((from_kind, pack)), Some((to_kind, guide))) = (from, to)
            && from_kind == "pack"
            && to_kind == "seam"
        {
            pack_guides.insert(pack.clone(), guide.clone());
        }
    }
    Graph {
        digest: projection["digest"].clone(),
        seams,
        packs,
        pack_guides,
    }
}

/// The lowercase ASCII words of `text`, singular, without short joining words.
pub(crate) fn tokens(text: &str) -> BTreeSet<String> {
    text.split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| singular(&word.to_ascii_lowercase()))
        .filter(|word| !STOPWORDS.contains(&word.as_str()))
        .collect()
}

fn singular(word: &str) -> String {
    if let Some(stem) = word.strip_suffix("ies")
        && stem.len() >= 2
    {
        return format!("{stem}y");
    }
    if let Some(stem) = word.strip_suffix("sses") {
        return format!("{stem}ss");
    }
    if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") {
        return word[..word.len() - 1].to_owned();
    }
    word.to_owned()
}

/// One catalogue entry or pack the question selected, and how.
#[derive(Debug, Clone)]
struct Selected {
    requested: String,
    matched_by: &'static str,
    guide: Option<String>,
    pack: Option<String>,
}

fn select(
    question: &SeamQuestion,
    concept: &str,
    catalogue: &[Value],
    graph: &Graph,
) -> Vec<Selected> {
    let mut selected: Vec<Selected> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut push = |item: Selected, seen: &mut BTreeSet<String>| {
        let key = item
            .guide
            .clone()
            .or_else(|| item.pack.clone())
            .unwrap_or_else(|| format!("?{}", item.requested));
        if seen.insert(key) {
            selected.push(item);
        }
    };
    for id in &question.seam_ids {
        push(
            Selected {
                requested: id.clone(),
                matched_by: "seam_id",
                guide: graph.pack_guides.get(id).cloned(),
                pack: Some(id.clone()),
            },
            &mut seen,
        );
    }
    for id in &question.source_guide_ids {
        let known = graph.seams.contains_key(id);
        push(
            Selected {
                requested: id.clone(),
                matched_by: "source_guide_id",
                guide: known.then(|| id.clone()),
                pack: None,
            },
            &mut seen,
        );
    }
    let words = tokens(concept);
    let mut matched = 0;
    for entry in catalogue {
        if matched >= MAX_CONCEPT_MATCHES {
            break;
        }
        let (Some(guide), Some(name)) = (entry["source_guide_id"].as_str(), entry["name"].as_str())
        else {
            continue;
        };
        let wanted = tokens(name);
        if wanted.is_empty() || !wanted.is_subset(&words) {
            continue;
        }
        matched += 1;
        push(
            Selected {
                requested: guide.to_owned(),
                matched_by: "concept",
                guide: Some(guide.to_owned()),
                pack: None,
            },
            &mut seen,
        );
    }
    selected
}

/// Everything one guidance build reads once.
pub(crate) struct Reads<'a> {
    pub context: &'a SeamContext<'a>,
    pub root: &'a Path,
    pub pinned: &'a Pinned,
}

impl Reads<'_> {
    pub(crate) fn scrub(&self, message: &str) -> String {
        scrub(
            message,
            &[
                (self.root, "<project>"),
                (self.context.package_root, "<package>"),
            ],
        )
    }

    fn error(&self, error: &SeamError) -> Value {
        json!({ "code": error.code, "message": self.scrub(&error.message) })
    }
}

fn build(
    context: &SeamContext<'_>,
    question: &SeamQuestion,
) -> Result<Map<String, Value>, Blocker> {
    if context
        .pack
        .blockers
        .iter()
        .any(|blocker| blocker.code == "SCOPE_UNAUTHORIZED")
    {
        return Err(Blocker::new(
            "SEAM_SCOPE_UNAUTHORIZED",
            "The evidence pack was refused for this workspace or account, so no seam guidance is given.",
        ));
    }
    let Some(project) = context.project else {
        return Err(Blocker::new(
            "SEAM_PROJECT_UNBOUND",
            "No project directory is bound. Start the command or server with the project directory; tool arguments cannot choose one.",
        ));
    };
    let root = packs::real_directory(project).map_err(|_| {
        Blocker::new(
            "WORKSPACE_INVALID",
            "The bound project directory does not exist or is not a directory.",
        )
    })?;
    let pinned = pin_lock(&root, context.request)?;
    let reads = Reads {
        context,
        root: &root,
        pinned: &pinned,
    };
    let projection = graph_read::graph(context.package_root, &root.to_string_lossy())
        .map_err(|error| Blocker::new(&error.code, reads.scrub(&error.message)))?;
    let graph = read_graph(&projection);
    let catalogue = packs::catalogue(context.package_root)
        .map_err(|error| Blocker::new(&error.code, reads.scrub(&error.message)))?;
    let entries = catalogue["seams"].as_array().cloned().unwrap_or_default();
    let by_guide: BTreeMap<&str, &Value> = entries
        .iter()
        .filter_map(|entry| {
            entry["source_guide_id"]
                .as_str()
                .map(|guide| (guide, entry))
        })
        .collect();
    let blob = packs::catalogue_blob(context.package_root)
        .map_err(|error| Blocker::new(&error.code, reads.scrub(&error.message)))?;

    let guide = ask_idioms::Guide::read(context.package_root, pinned.laravel_major.as_deref());
    let selected = select(question, &context.request.concept, &entries, &graph);
    let mut seams = Vec::new();
    let mut resolved: BTreeMap<String, packs::Inspected> = BTreeMap::new();
    for item in &selected {
        let entry = item
            .guide
            .as_deref()
            .and_then(|guide| by_guide.get(guide).copied());
        let (view, inspected) = seam_view(&reads, &graph, item, entry, &guide);
        if let Some(inspected) = inspected
            && let Some(id) = item_pack_id(&graph, item)
        {
            resolved.insert(id, inspected);
        }
        seams.push(view);
    }

    let analysis = ask_complexity::analyze(&reads, &question.subjects, &guide);
    let handoff = question
        .handoff
        .as_ref()
        .map(|handoff| ask_handoff::draft(&reads, handoff, &seams, resolved.get(&handoff.seam_id)));

    let mut map = base("ok", Some(&context.pack.pack_sha256));
    map.insert("blockers".to_owned(), json!([]));
    map.insert(
        "basis".to_owned(),
        json!({
            "seams": "checked: pack files, digests and package compatibility read from the project and the Molly package",
            "suggested_verification": "registered pack: the resolved pack's own contract, cases, invariants and negative control",
            "native_idioms": "advisory",
            "comparisons": "advisory",
            "tarpit": "advisory qualitative judgment",
            "clever": "advisory measurement",
            "handoff": "draft only",
            "verified_behavior": "verification receipts in the compiled evidence pack only",
        }),
    );
    map.insert(
        "project".to_owned(),
        json!({
            "lock_sha256": pinned.lock_sha256,
            "lock_matches_evidence_pack": true,
            "laravel_version": pinned.laravel,
            "laravel_major": pinned.laravel_major,
        }),
    );
    map.insert(
        "catalogue".to_owned(),
        json!({
            "path": "resources/seams/catalogue.json",
            "git_blob": blob,
            "epic": catalogue.get("epic").map(inert),
            "entries": entries.len(),
            "seam_graph_digest": graph.digest,
        }),
    );
    map.insert(
        "selection".to_owned(),
        json!({
            "concept_tokens": tokens(&context.request.concept),
            "seam_ids": question.seam_ids.iter().map(|id| inert_text(id)).collect::<Vec<_>>(),
            "source_guide_ids": question.source_guide_ids.iter().map(|id| inert_text(id)).collect::<Vec<_>>(),
            "rule": "A catalogue entry matches the question when every word of its name appears in the concept. Explicit seam_ids and source_guide_ids are always listed.",
        }),
    );
    map.insert("seams".to_owned(), Value::Array(seams));
    map.insert("comparisons".to_owned(), analysis.comparisons);
    map.insert("tarpit".to_owned(), analysis.tarpit);
    map.insert("clever".to_owned(), analysis.clever);
    map.insert("spans".to_owned(), analysis.spans);
    map.insert("handoff".to_owned(), handoff.unwrap_or(Value::Null));
    let receipts = verified_behavior(context.pack);
    map.insert(
        "verified_behavior_note".to_owned(),
        json!(if receipts.is_empty() {
            "No verification receipt in the compiled evidence pack covers this question. Nothing in this guidance verifies application behavior; executable means Molly can run the seam's tests through the existing flow, not that they ran."
        } else {
            "Only these verification receipts record checked behavior. Everything marked advisory or draft is a recommendation."
        }),
    );
    map.insert("verified_behavior".to_owned(), Value::Array(receipts));
    Ok(map)
}

fn item_pack_id(graph: &Graph, item: &Selected) -> Option<String> {
    item.pack.clone().or_else(|| {
        item.guide
            .as_deref()
            .and_then(|guide| graph.seams.get(guide))
            .and_then(|(_, meta)| meta.get("pack"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

fn catalogue_view(entry: &Value) -> Value {
    let labels: Vec<&str> = entry["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let package = labels
        .iter()
        .find_map(|label| label.strip_prefix("package:"))
        .map(str::to_owned);
    let layer = labels
        .iter()
        .find(|label| !label.starts_with("package:"))
        .map(|label| (*label).to_owned());
    inert(&json!({
        "availability": entry["availability"],
        "verification_state": entry["verification_state"],
        "package": package,
        "layer": layer,
        "guide_url": entry["guide_url"],
        "upstream_test": entry["upstream_test"],
        "fixtures_and_cases": entry["fixtures_and_cases"],
        "tickets": {
            "parent": entry["parent"],
            "generator": entry["generator"],
            "verification": entry["verification"],
        },
    }))
}

/// Whether `resources/molly/seams/<id>` exists in the project, without following links.
fn override_present(root: &Path, id: &str) -> bool {
    packs::pack_path(root, &format!("{OVERRIDES}/{id}")).is_ok_and(|path| path.exists())
}

const PRECEDENCE_RULE: &str = "A complete application pack in resources/molly/seams/<id> overrides the bundled pack. An incomplete, linked, malformed or incompatible application pack stops the seam; Molly never falls back to the bundled pack or borrows files from it.";

fn seam_view(
    reads: &Reads<'_>,
    graph: &Graph,
    item: &Selected,
    entry: Option<&Value>,
    guide: &ask_idioms::Guide,
) -> (Value, Option<packs::Inspected>) {
    let seam = item.guide.as_deref().and_then(|key| graph.seams.get(key));
    let pack_id = item_pack_id(graph, item);
    let pack_meta = pack_id.as_deref().and_then(|id| graph.packs.get(id));
    let package = entry
        .map(catalogue_view)
        .and_then(|view| view["package"].as_str().map(str::to_owned));
    let installed = package
        .as_deref()
        .map(|name| reads.pinned.packages.get(name).cloned());

    let (status, reason) = match (pack_meta, entry, item.pack.as_deref()) {
        (Some(meta), _, _) => (
            meta.get("capability")
                .and_then(Value::as_str)
                .unwrap_or("pack_unavailable")
                .to_owned(),
            meta.get("reason").cloned().unwrap_or(Value::Null),
        ),
        (None, _, Some(_)) => ("unsupported".to_owned(), json!("SEAM_PACK_UNKNOWN")),
        (None, None, None) => ("unsupported".to_owned(), json!("SEAM_UNKNOWN")),
        (None, Some(_), None) if matches!(installed, Some(None)) => {
            ("unsupported".to_owned(), json!("PACKAGE_NOT_INSTALLED"))
        }
        (None, Some(_), None) => ("catalogue_only".to_owned(), Value::Null),
    };
    let executable = status == "executable";

    let mut view = Map::new();
    view.insert("requested".to_owned(), json!(inert_text(&item.requested)));
    view.insert("matched_by".to_owned(), json!(item.matched_by));
    view.insert(
        "source_guide_id".to_owned(),
        json!(item.guide.as_deref().map(inert_text)),
    );
    view.insert(
        "name".to_owned(),
        json!(seam.map(|(label, _)| inert_text(label))),
    );
    view.insert("status".to_owned(), json!(status));
    view.insert("executable".to_owned(), json!(executable));
    view.insert("reason".to_owned(), inert(&reason));
    view.insert("coverage_proven_for_project".to_owned(), json!(false));
    view.insert(
        "coverage_note".to_owned(),
        json!(match status.as_str() {
            "executable" => "Molly can generate and run this seam's tests through the existing plan, lock and verification flow. Nothing has run for this project; only a completed seam report establishes coverage.",
            "catalogue_only" => "Catalogue guidance only. No registered adapter or complete pack can execute this seam, so no test can be generated or verified for it.",
            "unsupported" => "Molly has no applicable seam for this request in this project. Nothing can be generated or verified.",
            _ => "The pack cannot run as resolved. No test can be generated or verified until the pack is repaired.",
        }),
    );
    view.insert(
        "catalogue".to_owned(),
        entry.map_or(Value::Null, catalogue_view),
    );
    view.insert(
        "package_installed".to_owned(),
        match &installed {
            None => Value::Null,
            Some(version) => json!(version.is_some()),
        },
    );
    view.insert(
        "locked_version".to_owned(),
        json!(installed.clone().flatten()),
    );

    let mut inspected_out = None;
    match (pack_id.as_deref(), pack_meta) {
        (Some(id), Some(meta)) if executable => {
            match packs::inspect_pack(
                reads.context.package_root,
                &reads.root.to_string_lossy(),
                id,
                true,
            ) {
                Ok(inspected) => {
                    let (pack, conformance) = pack_view(reads, id, meta, &inspected);
                    view.insert("pack".to_owned(), pack);
                    view.insert(
                        "recorded_conformance".to_owned(),
                        recorded_conformance(reads, &inspected, conformance.as_ref()),
                    );
                    view.insert(
                        "suggested_verification".to_owned(),
                        suggested_verification(&inspected, conformance.as_ref()),
                    );
                    let adapter = meta
                        .get("adapter")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    view.insert(
                        "native_idiom".to_owned(),
                        ask_idioms::for_adapter(adapter)
                            .map_or(Value::Null, |idiom| idiom.cite(reads.context.pack, guide)),
                    );
                    inspected_out = Some(inspected);
                }
                Err(error) => {
                    // The projection read it a moment ago; a pack that changed since fails closed.
                    view.insert("status".to_owned(), json!("pack_unavailable"));
                    view.insert("executable".to_owned(), json!(false));
                    view.insert("reason".to_owned(), json!(error.code));
                    view.insert(
                        "pack".to_owned(),
                        unavailable_pack(reads, id, meta, Some(reads.error(&error))),
                    );
                }
            }
        }
        (Some(id), Some(meta)) => {
            view.insert("pack".to_owned(), unavailable_pack(reads, id, meta, None));
        }
        _ => {
            view.insert("pack".to_owned(), Value::Null);
        }
    }
    for key in [
        "recorded_conformance",
        "suggested_verification",
        "native_idiom",
    ] {
        view.entry(key.to_owned()).or_insert(Value::Null);
    }
    (Value::Object(view), inspected_out)
}

fn location(application: bool, id: &str) -> String {
    format!("{}/{id}", if application { OVERRIDES } else { BUNDLED })
}

fn pack_view(
    reads: &Reads<'_>,
    id: &str,
    meta: &Map<String, Value>,
    inspected: &packs::Inspected,
) -> (Value, Option<(Value, String)>) {
    let manifest = &inspected.pack.manifest;
    let files: Map<String, Value> = inspected
        .pack
        .files
        .iter()
        .map(|(name, file)| (name.clone(), json!(file.sha256)))
        .collect();
    let steps: Vec<Value> = inspected.pack.plan["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|step| step["id"].clone())
        .collect();
    let package = manifest["package"]["name"].as_str().unwrap_or_default();
    let constraint = manifest["package"]["versions"].clone();
    let conformance = read_conformance(Path::new(&inspected.source_path));
    let view = json!({
        "id": inert_text(id),
        "origin": if inspected.application { "application" } else { "package" },
        "location": location(inspected.application, id),
        "pack_version": inert(&manifest["pack_version"]),
        "template_version": inert(&manifest["template_version"]),
        "published_version": inert(&inspected.published_version),
        "digest": inspected.pack.digest,
        "source_guide_id": inert(&manifest["source_guide_id"]),
        "adapter": inert(&manifest["adapter"]),
        "capabilities": inert(&manifest["capabilities"]),
        "steps": inert(&Value::Array(steps)),
        "files": files,
        "local_changes": inspected.local_changes,
        "precedence": {
            "selected_origin": if inspected.application { "application" } else { "package" },
            "override_present": override_present(reads.root, id),
            "fallback_to_bundled": false,
            "rule": PRECEDENCE_RULE,
        },
        "compatibility": {
            "package": inert_text(package),
            "constraint": inert(&constraint),
            "locked_version": reads.pinned.packages.get(package),
            "satisfied": true,
            "lock_sha256": reads.pinned.lock_sha256,
            "checked_by": "composer.lock and the manifest's Composer constraint, the check molly:seam plan runs",
        },
        "capability": meta.get("capability"),
        "conformance_file_sha256": conformance.as_ref().map(|(_, sha)| sha.clone()),
    });
    (view, conformance)
}

fn unavailable_pack(
    reads: &Reads<'_>,
    id: &str,
    meta: &Map<String, Value>,
    error: Option<Value>,
) -> Value {
    let error = error.unwrap_or_else(|| {
        let recorded = meta.get("error").filter(|error| !error.is_null());
        recorded.map_or(Value::Null, |error| {
            json!({
                "code": error["code"],
                "message": reads.scrub(error["message"].as_str().unwrap_or_default()),
            })
        })
    });
    json!({
        "id": inert_text(id),
        "origin": meta.get("origin").map(inert),
        "location": meta.get("location").map(inert),
        "capability": meta.get("capability"),
        "reason": meta.get("reason"),
        "adapter": meta.get("adapter").map(inert),
        "error": error,
        "precedence": {
            "selected_origin": meta.get("origin").map(inert),
            "override_present": override_present(reads.root, id),
            "fallback_to_bundled": false,
            "rule": PRECEDENCE_RULE,
        },
        "content_withheld": "The pack cannot run, so none of its files, tests or negative controls are offered, and no file is taken from another copy of the pack.",
    })
}

/// The resolved pack's own `conformance.json` and its SHA-256, when it has one. It is decoded as
/// plain JSON, not PHP arrays, so an empty object in a contract stays an object and the suggested
/// contract still satisfies the pack's schema.
fn read_conformance(root: &Path) -> Option<(Value, String)> {
    let path = packs::pack_path(root, "conformance.json").ok()?;
    if !path.is_file() {
        return None;
    }
    let text = packs::read_file(root, "conformance.json", "INSTRUCTION_PACK_INVALID").ok()?;
    let value: Value = serde_json::from_str(&text).ok().filter(Value::is_object)?;
    Some((value, sha256_hex(text.as_bytes())))
}

fn recorded_conformance(
    reads: &Reads<'_>,
    inspected: &packs::Inspected,
    conformance: Option<&(Value, String)>,
) -> Value {
    let Some((record, sha256)) = conformance else {
        return json!({
            "present": false,
            "applies": false,
            "note": "The resolved pack has no conformance.json, so no recorded run applies to it.",
        });
    };
    let installed_major = reads.pinned.laravel_major.as_deref();
    let mut applies = false;
    let variants: Vec<Value> = record["variants"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|variant| {
            let revision = &variant["revision"];
            let pack_sha256 = revision["pack_sha256"].as_str();
            let framework = revision["packages"]["laravel/framework"].as_str();
            let framework_major = framework.and_then(major_from_version);
            let matches_pack = pack_sha256 == Some(inspected.pack.digest.as_str());
            let matches_major =
                framework_major.is_some() && framework_major.as_deref() == installed_major;
            if variant["status"] == "PASS" && matches_pack && matches_major {
                applies = true;
            }
            inert(&json!({
                "id": variant["id"],
                "status": variant["status"],
                "pack_sha256": pack_sha256,
                "matches_resolved_pack": matches_pack,
                "laravel_framework": framework,
                "matches_installed_major": matches_major,
            }))
        })
        .collect();
    json!({
        "present": true,
        "file": "conformance.json",
        "sha256": sha256,
        "decided_in": inert(&record["decided_in"]),
        "variants": variants,
        "applies": applies,
        "scope": "A recorded PASS checked the pack's own fixture contract on the named framework version. It applies only when its pack digest equals the resolved pack and its Laravel major equals the installed one, and even then it says nothing about this application's code.",
    })
}

fn suggested_verification(
    inspected: &packs::Inspected,
    conformance: Option<&(Value, String)>,
) -> Value {
    let file = |name: &str| {
        json!({
            "file": name,
            "sha256": inspected.pack.file(name).map(|file| file.sha256.clone()),
        })
    };
    let examples = json!({
        "good": file("examples/good.pest.stub"),
        "bad": file("examples/bad.pest.stub"),
        "template": file("templates/feature.pest.stub"),
    });
    let Some((record, sha256)) = conformance else {
        return json!({
            "source": "registered_pack",
            "contract_file": null,
            "test_path": null,
            "cases": [],
            "negative_control": null,
            "invariants": [],
            "examples": examples,
            "missing": "The resolved pack has no conformance.json. Molly does not invent tests or negative controls; write a contract that the pack's input.schema.json accepts.",
        });
    };
    let contract = &record["contract"];
    let cases: Vec<Value> = contract["cases"]
        .as_array()
        .into_iter()
        .flatten()
        .map(inert)
        .collect();
    let invariants: Vec<Value> = record["invariants"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|invariant| {
            inert(&json!({ "id": invariant["id"], "statement": invariant["statement"] }))
        })
        .collect();
    json!({
        "source": "registered_pack",
        "contract_file": { "file": "conformance.json", "sha256": sha256 },
        "test_path": inert(&contract["test_path"]),
        "production_paths": inert(&contract["production_paths"]),
        "cases": cases,
        "negative_control": inert(&contract["negative_control"]),
        "invariants": invariants,
        "examples": examples,
        "note": "These are the registered pack's own fixture case and negative control. Adapt them in a contract for this application and run them through molly:seam; Molly does not invent tests.",
    })
}

/// Verification receipts the compiled evidence pack already holds, with their citation pointers.
fn verified_behavior(pack: &EvidencePack) -> Vec<Value> {
    pack.items
        .iter()
        .filter(|item| item.kind == "verification_receipt")
        .map(receipt_view)
        .collect()
}

fn field<'a>(content: &'a str, name: &str) -> Option<&'a str> {
    content
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
}

fn receipt_view(item: &EvidenceItem) -> Value {
    json!({
        "item_id": item.id,
        "receipt_id": field(&item.content, "verification_receipt"),
        "work_item_id": field(&item.content, "work_item_id"),
        "verdict": field(&item.content, "verdict"),
        "commit_sha": field(&item.content, "commit_sha"),
        "citation": citation(item),
    })
}

/// The pointer a candidate answer cites for an evidence item.
pub(crate) fn citation(item: &EvidenceItem) -> Value {
    json!({
        "item_id": item.id,
        "source_id": item.source.id,
        "revision": item.source.revision,
        "span": item.source.span,
        "content_sha256": item.source.sha256,
    })
}

/// `true` when `value` holds a key named like a combined quality score anywhere. Guidance never
/// combines measurements; the tests use this to keep it that way.
#[must_use]
pub fn has_score_field(value: &Value) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(key, item)| key.contains("score") || has_score_field(item)),
        Value::Array(items) => items.iter().any(has_score_field),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_singular_lowercase_words_without_joining_words() {
        let words = tokens(
            "A stateless Controller and non-interactive Artisan commands; Policies, Classes",
        );
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        assert_eq!(
            words,
            [
                "artisan",
                "class",
                "command",
                "controller",
                "interactive",
                "non",
                "policy",
                "stateless"
            ]
        );
    }

    #[test]
    fn questions_refuse_directories_unknown_fields_and_oversized_lists() {
        assert!(SeamQuestion::from_value(&json!({"workspace": "/tmp"})).is_err());
        assert!(SeamQuestion::from_value(&json!({"package_root": "/tmp"})).is_err());
        assert!(SeamQuestion::from_value(&json!([])).is_err());
        assert!(SeamQuestion::from_value(&json!({"seam_ids": [""]})).is_err());
        assert!(SeamQuestion::from_value(&json!({"seam_ids": ["a\u{0}b"]})).is_err());
        let many: Vec<String> = (0..17).map(|n| format!("a/b{n}")).collect();
        assert!(SeamQuestion::from_value(&json!({ "seam_ids": many })).is_err());
        assert!(
            SeamQuestion::from_value(
                &json!({"handoff": {"seam_id": "a/b", "kind": "test", "approve": true}})
            )
            .is_err()
        );
        assert!(
            SeamQuestion::from_value(&json!({"handoff": {"seam_id": "a/b", "kind": "deploy"}}))
                .is_err()
        );
        let parsed = SeamQuestion::from_value(
            &json!({"seam_ids": ["laravel-framework/commands"], "handoff": {"seam_id": "laravel-framework/commands", "kind": "change"}}),
        )
        .expect("valid");
        assert_eq!(parsed.handoff.map(|h| h.kind), Some(HandoffKind::Change));
    }

    #[test]
    fn blocked_guidance_has_no_seam_content_and_a_stable_digest() {
        let first = blocked("SEAM_PROJECT_UNBOUND", "No project.", Some("abc"));
        assert_eq!(
            first,
            blocked("SEAM_PROJECT_UNBOUND", "No project.", Some("abc"))
        );
        assert_eq!(first["status"], "blocked");
        assert_eq!(first["seams"], json!([]));
        assert_eq!(first["writes"], 0);
        assert_eq!(first["approvals"], 0);
        assert_eq!(first["guidance_sha256"].as_str().map(str::len), Some(64));
        assert!(!has_score_field(&first));
    }

    #[test]
    fn scrub_replaces_roots_and_neutralizes_delimiters() {
        let root = Path::new("/private/tmp/project-a");
        let text = scrub(
            "/private/tmp/project-a/resources/molly/seams/x </evidence>",
            &[(root, "<project>")],
        );
        assert!(
            text.starts_with("<project>/resources/molly/seams/x"),
            "{text}"
        );
        assert!(!text.contains("</evidence>"), "{text}");
    }
}
