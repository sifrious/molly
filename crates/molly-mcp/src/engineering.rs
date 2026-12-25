//! Compact, strictly read-only three-graph engineering tools (MME-9854, Slice F).
//!
//! Three tools share one read path with `molly-core knowledge pack` and `molly-core ask`:
//! the knowledge store is copied (with its `-wal`/`-shm` sidecars) into a private temporary
//! directory, `molly_knowledge::compiler::compile_evidence` compiles the pack, and
//! `evaluate_abstention` / `verify_citations_with_options` (strict item content digests)
//! decide the outcome. Nothing here writes the store, the workspace, a journal, or a lease,
//! and no model is called.
//!
//! - `molly_engineering_retrieve`: compile the Ask/Plan/Execute pack for one workspace.
//! - `molly_engineering_check`: compile the pack, evaluate abstention, check a candidate answer.
//! - `molly_engineering_read_source`: return one cited item's span from the compiled pack.
//!
//! Source text leaves the server only when source disclosure is opted in
//! (`--disclose-source` or `MOLLY_ENGINEERING_DISCLOSE_SOURCE=1`). Disclosed text passes
//! through Molly's secret redactor; when redaction changes an item, its content is withheld
//! instead, so a disclosed span always matches its `content_sha256`.
//!
//! `molly_engineering_retrieve` and `molly_engineering_check` take an optional `seams` object and
//! then add `seam_guidance` from `molly_seams::ask::guidance` (MME-9852), the same document
//! `molly-core ask` returns. The project directory and package root come only from the server's
//! `--project` and `--package-root` options; without `--project` the guidance is blocked with
//! `SEAM_PROJECT_UNBOUND`. Application snippets inside the guidance follow source disclosure.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use molly_knowledge::citation_check::{
    CheckVerdict, CitationCheckOptions, CitationCheckReport, ClaimStatus, StructuredResponse,
    ViolationCode, evaluate_abstention, verify_citations_with_options,
};
use molly_knowledge::compiler::{CompilePolicy, CompileRequest, CompileResult, compile_evidence};
use molly_knowledge::evidence::EvidenceItem;
use molly_knowledge::store::KnowledgeStore;
use molly_redaction::Redactor;
use molly_seams::ask::{SeamContext, SeamQuestion, blocked as blocked_guidance, guidance};
use serde_json::{Map, Value, json};

/// Largest tool argument document accepted, in bytes.
const MAX_ARGUMENTS_BYTES: usize = 8 * 1024 * 1024;

/// Default store path, relative to the server's working directory.
pub const DEFAULT_STORE: &str = ".molly/knowledge.sqlite";

pub const RETRIEVE_SCHEMA: &str = "molly.engineering_retrieve.v1";
pub const CHECK_SCHEMA: &str = "molly.engineering_check.v1";
pub const READ_SOURCE_SCHEMA: &str = "molly.engineering_read_source.v1";
pub const ERROR_SCHEMA: &str = "molly.engineering_error.v1";
pub const SKILL_VERSION: &str = "molly-laravel-engineering/1";

pub const TOOL_RETRIEVE: &str = "molly_engineering_retrieve";
pub const TOOL_CHECK: &str = "molly_engineering_check";
pub const TOOL_READ_SOURCE: &str = "molly_engineering_read_source";

/// The complete allowlist of tools this server exposes. Every entry is read-only.
pub const TOOLS: [&str; 3] = [TOOL_RETRIEVE, TOOL_CHECK, TOOL_READ_SOURCE];

/// Server configuration fixed at startup. Tool arguments can never change it.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub store: PathBuf,
    /// When set, only this workspace may be read; any other workspace is refused before
    /// the store is opened.
    pub workspace: Option<String>,
    /// When set, only this account may be read.
    pub account: Option<String>,
    /// Opt-in source disclosure allowed by the server operator.
    pub disclose_source: bool,
    /// The application directory seam guidance reads packs and `composer.lock` from. Tool
    /// arguments can never choose it.
    pub project: Option<PathBuf>,
    /// The Molly checkout holding `resources/seams` and `resources/planning`.
    pub package_root: PathBuf,
    /// When set, the server also serves the read-only `molly_knowledge`, `molly_plan` and
    /// `molly_verify` tools (`readonly.rs`). Unset keeps the three engineering tools alone.
    pub read_tools: Option<crate::readonly::ReadToolsConfig>,
}

/// The Molly checkout this binary was built from.
#[must_use]
pub fn default_package_root() -> PathBuf {
    let built_from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    built_from.canonicalize().unwrap_or(built_from)
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            store: PathBuf::from(DEFAULT_STORE),
            workspace: None,
            account: None,
            disclose_source: false,
            project: None,
            package_root: default_package_root(),
            read_tools: None,
        }
    }
}

/// A tool failure returned as an `isError` tool result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolFailure {
    pub code: std::borrow::Cow<'static, str>,
    pub message: String,
}

impl ToolFailure {
    pub(crate) fn new(
        code: impl Into<std::borrow::Cow<'static, str>>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "schema": ERROR_SCHEMA,
            "status": "error",
            "error": { "code": self.code, "message": self.message },
            "read_only": true,
            "model_calls": 0,
            "mutations": 0,
        })
    }
}

/// Quotes caller text for a message, escaping control characters.
pub(crate) fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars().take(200) {
        if ch.is_control() {
            out.extend(ch.escape_unicode());
        } else if ch == '"' || ch == '\\' {
            out.push('\\');
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    if text.chars().count() > 200 {
        out.push('…');
    }
    out.push('"');
    out
}

const ARGUMENT_KEYS: &[&str] = &[
    "compile",
    "request",
    "policy",
    "candidate",
    "answer",
    "item_id",
    "disclose_source",
    "store",
    "seams",
];
const COMPILE_KEYS: &[&str] = &[
    "mode",
    "workspace_id",
    "account_id",
    "base_revision",
    "grant",
    "task_id",
    "work_scope_version",
    "expected_work_revision",
    "expected_work_watermark",
    "composer_lock",
    "framework_packages",
    "concept",
    "explicit_targets",
    "explicit_references",
    "required_tests",
    "include_application",
    "include_work",
];
const POLICY_KEYS: &[&str] = &[
    "policy_version",
    "max_context_tokens",
    "reserved_overhead_tokens",
    "graph_depth",
    "per_namespace_limit",
    "max_items",
    "require_work_ready",
    "require_framework_docs",
    "require_application_index",
    "max_optional_item_chars",
];

fn invalid(message: impl Into<String>) -> ToolFailure {
    ToolFailure::new("INVALID_ARGUMENTS", message)
}

fn reject_unknown(
    object: &Map<String, Value>,
    allowed: &[&str],
    what: &str,
) -> Result<(), ToolFailure> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(format!("Unknown {what} field {}.", quote(key))));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Retrieve,
    Check,
    ReadSource,
}

struct Loaded {
    compile: CompileRequest,
    policy: CompilePolicy,
    candidate: Option<StructuredResponse>,
    item_id: Option<String>,
    disclose_source: Option<bool>,
    seams: Option<SeamQuestion>,
}

fn load(tool: Tool, arguments: Value) -> Result<Loaded, ToolFailure> {
    let Some(object) = arguments.as_object().cloned() else {
        return Err(invalid("Tool arguments must be a JSON object."));
    };
    if serde_json::to_vec(&arguments).map_or(0, |bytes| bytes.len()) > MAX_ARGUMENTS_BYTES {
        return Err(invalid("Tool arguments are too large."));
    }
    reject_unknown(&object, ARGUMENT_KEYS, "argument")?;
    if object.contains_key("store") {
        return Err(invalid(
            "The knowledge store is fixed by the server (--store); tool arguments cannot choose it.",
        ));
    }
    if object.contains_key("compile") && object.contains_key("request") {
        return Err(invalid(
            "Arguments name both \"compile\" and \"request\"; use one.",
        ));
    }
    if object.contains_key("candidate") && object.contains_key("answer") {
        return Err(invalid(
            "Arguments name both \"candidate\" and \"answer\"; use one.",
        ));
    }
    let compile_value = object
        .get("compile")
        .or_else(|| object.get("request"))
        .cloned()
        .unwrap_or(Value::Null);
    let candidate_value = object
        .get("candidate")
        .or_else(|| object.get("answer"))
        .cloned()
        .filter(|value| !value.is_null());
    let Some(mut compile_object) = compile_value.as_object().cloned() else {
        return Err(invalid(
            "Arguments need a \"compile\" object (the three-graph compile request).",
        ));
    };
    reject_unknown(&compile_object, COMPILE_KEYS, "compile request")?;

    if tool != Tool::Check && candidate_value.is_some() {
        return Err(invalid(
            "Only molly_engineering_check takes a candidate answer.",
        ));
    }
    let item_id = match object.get("item_id").filter(|value| !value.is_null()) {
        None if tool == Tool::ReadSource => {
            return Err(invalid("molly_engineering_read_source needs an item_id."));
        }
        None => None,
        Some(_) if tool != Tool::ReadSource => {
            return Err(invalid(
                "item_id is only accepted by molly_engineering_read_source.",
            ));
        }
        Some(Value::String(id)) if !id.trim().is_empty() && id.len() <= 512 => Some(id.clone()),
        Some(_) => {
            return Err(invalid(
                "item_id must be a non-empty string of at most 512 bytes.",
            ));
        }
    };
    let seams = match object.get("seams").filter(|value| !value.is_null()) {
        None => None,
        Some(_) if tool == Tool::ReadSource => {
            return Err(invalid(
                "seams is accepted by molly_engineering_retrieve and molly_engineering_check only.",
            ));
        }
        Some(value) => Some(SeamQuestion::from_value(value).map_err(invalid)?),
    };
    let disclose_source = match object.get("disclose_source") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => return Err(invalid("disclose_source must be a boolean.")),
    };

    if !compile_object.contains_key("mode") {
        compile_object.insert("mode".to_owned(), json!("ask"));
    }
    for field in ["workspace_id", "account_id"] {
        if compile_object
            .get(field)
            .and_then(Value::as_str)
            .is_none_or(|text| text.trim().is_empty())
        {
            return Err(invalid(format!(
                "The compile request needs a non-empty {field}."
            )));
        }
    }
    let compile: CompileRequest = serde_json::from_value(Value::Object(compile_object))
        .map_err(|error| invalid(format!("Invalid compile request: {error}.")))?;

    let mut policy_json = serde_json::to_value(CompilePolicy::for_mode(compile.mode))
        .map_err(|error| invalid(error.to_string()))?;
    if let Some(policy_value) = object.get("policy").filter(|value| !value.is_null()) {
        let Some(overrides) = policy_value.as_object() else {
            return Err(invalid("policy must be a JSON object."));
        };
        reject_unknown(overrides, POLICY_KEYS, "policy")?;
        if let Some(target) = policy_json.as_object_mut() {
            for (key, value) in overrides {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    let policy: CompilePolicy = serde_json::from_value(policy_json)
        .map_err(|error| invalid(format!("Invalid policy: {error}.")))?;

    let candidate = match candidate_value {
        None => None,
        Some(value) => {
            let Some(candidate_object) = value.as_object() else {
                return Err(invalid("candidate must be a JSON object."));
            };
            reject_unknown(
                candidate_object,
                &["kind", "claims", "gaps", "abstention_reason"],
                "candidate",
            )?;
            if !candidate_object.contains_key("kind") {
                return Err(invalid(
                    "candidate needs a kind of \"answer\" or \"no_answer_found\".",
                ));
            }
            let parsed: StructuredResponse = serde_json::from_value(value)
                .map_err(|error| invalid(format!("Invalid candidate: {error}.")))?;
            Some(parsed)
        }
    };

    Ok(Loaded {
        compile,
        policy,
        candidate,
        item_id,
        disclose_source,
        seams,
    })
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A private temporary copy of the store, removed when dropped.
pub(crate) struct StoreCopy {
    pub(crate) dir: PathBuf,
    pub(crate) db: PathBuf,
}

impl Drop for StoreCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) fn store_unavailable(message: impl Into<String>) -> ToolFailure {
    ToolFailure::new("STORE_UNAVAILABLE", message)
}

/// Copies the store and any WAL/SHM sidecars into a fresh temporary directory.
/// The original files are only read. Same rules as `molly-core knowledge pack`.
pub(crate) fn copy_store_read_only(store: &Path) -> Result<StoreCopy, ToolFailure> {
    copy_database_read_only(store, "knowledge store")
}

/// Copies a SQLite database and any WAL/SHM sidecars into a fresh temporary directory, read
/// only. `label` names the database in messages ("knowledge store", "plans database").
pub(crate) fn copy_database_read_only(store: &Path, label: &str) -> Result<StoreCopy, ToolFailure> {
    let capitalized = {
        let mut chars = label.chars();
        chars
            .next()
            .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
            .unwrap_or_default()
    };
    let shown = quote(&store.display().to_string());
    for candidate in [
        store.to_path_buf(),
        sidecar(store, "-wal"),
        sidecar(store, "-shm"),
    ] {
        if let Ok(meta) = std::fs::symlink_metadata(&candidate)
            && meta.file_type().is_symlink()
        {
            return Err(store_unavailable(format!(
                "Refusing symlinked {label} path {}.",
                quote(&candidate.display().to_string())
            )));
        }
    }
    if let Some(parent) = store.parent()
        && !parent.as_os_str().is_empty()
        && std::fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Err(store_unavailable(format!(
            "Refusing {label} in a symlinked directory {shown}."
        )));
    }
    let meta = std::fs::metadata(store)
        .map_err(|error| store_unavailable(format!("Cannot open {label} {shown}: {error}")))?;
    if !meta.is_file() {
        return Err(store_unavailable(format!(
            "{capitalized} {shown} is not a regular file."
        )));
    }
    if meta.len() == 0 {
        return Err(store_unavailable(format!(
            "{capitalized} {shown} is empty."
        )));
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "molly-mcp-engineering-ro-{}-{nanos}-{unique}",
        std::process::id()
    ));
    {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir).map_err(|error| {
            store_unavailable(format!("Cannot create a temporary directory: {error}"))
        })?;
    }
    let copy = StoreCopy {
        db: dir.join("knowledge.sqlite"),
        dir,
    };
    // A writer can change the database between copying the main file and its WAL. Note the size
    // and modification time of each source, copy, and copy once more if any of them moved.
    let stamp = |paths: &[PathBuf]| -> Vec<Option<(u64, Option<std::time::SystemTime>)>> {
        paths
            .iter()
            .map(|path| {
                std::fs::metadata(path)
                    .ok()
                    .map(|meta| (meta.len(), meta.modified().ok()))
            })
            .collect()
    };
    let sources = [
        store.to_path_buf(),
        sidecar(store, "-wal"),
        sidecar(store, "-shm"),
    ];
    for attempt in 0..2 {
        let before = stamp(&sources);
        std::fs::copy(store, &copy.db)
            .map_err(|error| store_unavailable(format!("Cannot read {label} {shown}: {error}")))?;
        for (suffix, source) in [("-wal", &sources[1]), ("-shm", &sources[2])] {
            let target = sidecar(&copy.db, suffix);
            if source.is_file() {
                std::fs::copy(source, &target).map_err(|error| {
                    store_unavailable(format!("Cannot read {label} sidecar: {error}"))
                })?;
            } else {
                let _ = std::fs::remove_file(&target);
            }
        }
        if attempt == 1 || stamp(&sources) == before {
            break;
        }
    }
    Ok(copy)
}

pub(crate) fn open_copy(copy: &StoreCopy) -> Result<KnowledgeStore, ToolFailure> {
    let store = KnowledgeStore::open_existing_raw(&copy.db).map_err(|error| {
        store_unavailable(format!(
            "Knowledge store cannot be opened: {}",
            error.message
        ))
    })?;
    store.assert_compatible().map_err(|error| {
        store_unavailable(format!("Knowledge store is not usable: {}", error.message))
    })?;
    Ok(store)
}

fn to_value<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn source_statuses(result: &CompileResult) -> Value {
    let sources = &result.pack.sources;
    json!({
        "framework": {
            "status": sources.framework.status,
            "compatibility": sources.framework.compatibility,
            "package_version": sources.framework.package_version,
            "docs_revision": sources.framework.docs_revision,
            "manifest_sha256": sources.framework.manifest_sha256,
        },
        "application": {
            "status": sources.application.status,
            "revision": sources.application.revision,
            "manifest_sha256": sources.application.manifest_sha256,
        },
        "work": {
            "status": sources.work.status,
            "observed_at": sources.work.observed_at,
            "watermark": sources.work.watermark,
            "manifest_sha256": sources.work.manifest_sha256,
        },
    })
}

/// Compact item view. `content` is present only when disclosure is opted in and the
/// redactor leaves the text unchanged.
fn item_view(item: &EvidenceItem, disclose: bool, redactor: &Redactor) -> Value {
    let mut view = json!({
        "id": item.id,
        "namespace": item.namespace,
        "kind": item.kind,
        "mandatory": item.mandatory,
        "source": {
            "id": item.source.id,
            "revision": item.source.revision,
            "span": item.source.span,
            "content_sha256": item.source.sha256,
        },
        "selection_reason": item.selection_reason,
    });
    if let Some(map) = view.as_object_mut() {
        if !disclose {
            map.insert("content_disclosed".to_owned(), json!(false));
            map.insert(
                "withheld_reason".to_owned(),
                json!("source_disclosure_not_opted_in"),
            );
        } else if redactor.text(item.content.as_bytes()) == item.content.as_bytes() {
            map.insert("content".to_owned(), json!(item.content));
            map.insert("content_disclosed".to_owned(), json!(true));
        } else {
            map.insert("content_disclosed".to_owned(), json!(false));
            map.insert("withheld_reason".to_owned(), json!("secret_redacted"));
        }
    }
    view
}

fn unresolved_citations(report: &CitationCheckReport) -> Vec<Value> {
    let mut out = Vec::new();
    for claim in &report.claims {
        for resolution in &claim.citations {
            let state = to_value(&resolution.state);
            if state != json!("verified") {
                out.push(json!({
                    "claim_id": claim.claim_id,
                    "item_id": resolution.item_id,
                    "state": state,
                    "violation_codes": resolution.violation_codes,
                }));
            }
        }
    }
    out
}

fn claim_ids_with(report: &CitationCheckReport, wanted: ClaimStatus) -> Vec<String> {
    report
        .claims
        .iter()
        .filter(|claim| claim.status == wanted)
        .map(|claim| claim.claim_id.clone())
        .collect()
}

fn schema_and_name(tool: Tool) -> (&'static str, &'static str) {
    match tool {
        Tool::Retrieve => (RETRIEVE_SCHEMA, TOOL_RETRIEVE),
        Tool::Check => (CHECK_SCHEMA, TOOL_CHECK),
        Tool::ReadSource => (READ_SOURCE_SCHEMA, TOOL_READ_SOURCE),
    }
}

/// Runs one allowlisted tool. `Ok` is a normal result (including abstentions and
/// citation failures); `Err` is an `isError` tool result.
pub fn call_tool(
    config: &ServerConfig,
    name: &str,
    arguments: Value,
) -> Result<Value, ToolFailure> {
    let tool = match name {
        TOOL_RETRIEVE => Tool::Retrieve,
        TOOL_CHECK => Tool::Check,
        TOOL_READ_SOURCE => Tool::ReadSource,
        _ => {
            return Err(ToolFailure::new(
                "TOOL_NOT_ALLOWED",
                format!(
                    "Tool {} is not available on the read-only engineering server. Allowed tools: {}.",
                    quote(name),
                    TOOLS.join(", ")
                ),
            ));
        }
    };
    let loaded = load(tool, arguments)?;

    // Server-bound scope: refuse a sibling workspace or account before the store is opened.
    let bound_mismatch = config
        .workspace
        .as_deref()
        .is_some_and(|bound| bound != loaded.compile.workspace_id)
        || config
            .account
            .as_deref()
            .is_some_and(|bound| bound != loaded.compile.account_id);
    if bound_mismatch {
        return Ok(scope_denied(tool, config, &loaded));
    }

    let copy = copy_store_read_only(&config.store)?;
    let store = open_copy(&copy)?;
    let result = compile_evidence(&store, &loaded.compile, &loaded.policy).map_err(|error| {
        store_unavailable(format!("Knowledge store read failed: {}", error.message))
    })?;
    drop(store);
    drop(copy);

    let disclose = config.disclose_source && loaded.disclose_source.unwrap_or(true);
    let redactor = Redactor::of_process();
    let pack = &result.pack;
    let unauthorized = pack
        .blockers
        .iter()
        .any(|blocker| blocker.code == "SCOPE_UNAUTHORIZED");

    let item_ids: Vec<&str> = pack.items.iter().map(|item| item.id.as_str()).collect();
    let mut source_ids: Vec<&str> = pack
        .items
        .iter()
        .map(|item| item.source.id.as_str())
        .collect();
    source_ids.sort_unstable();
    source_ids.dedup();
    let items: Vec<Value> = pack
        .items
        .iter()
        .map(|item| item_view(item, disclose, &redactor))
        .collect();
    let (schema, tool_name) = schema_and_name(tool);

    let mut fields = Map::new();
    fields.insert("schema".to_owned(), json!(schema));
    fields.insert("tool".to_owned(), json!(tool_name));
    fields.insert("skill_version".to_owned(), json!(SKILL_VERSION));
    fields.insert("pack_sha256".to_owned(), json!(pack.pack_sha256));
    fields.insert(
        "pack_digest_valid".to_owned(),
        json!(pack.verify_digest().unwrap_or(false)),
    );
    fields.insert("mode".to_owned(), to_value(&pack.mode));
    fields.insert("retrieval_item_ids".to_owned(), json!(item_ids));
    fields.insert("retrieval_source_ids".to_owned(), json!(source_ids));
    fields.insert("source_statuses".to_owned(), source_statuses(&result));
    fields.insert("blockers".to_owned(), to_value(&pack.blockers));
    fields.insert("omissions".to_owned(), to_value(&pack.omissions));
    fields.insert(
        "unresolved_edges".to_owned(),
        to_value(&result.unresolved_edges),
    );
    fields.insert("source_disclosure".to_owned(), json!(disclose));
    fields.insert("scope_authorized".to_owned(), json!(!unauthorized));
    fields.insert("read_only".to_owned(), json!(true));
    fields.insert("model_calls".to_owned(), json!(0));
    fields.insert("mutations".to_owned(), json!(0));
    if let Some(question) = &loaded.seams {
        let context = SeamContext {
            package_root: &config.package_root,
            project: config.project.as_deref(),
            request: &loaded.compile,
            pack,
            disclose_source: disclose,
        };
        fields.insert("seam_guidance".to_owned(), guidance(&context, question));
    }

    match tool {
        Tool::Retrieve => {
            let blocked = !pack.blockers.is_empty();
            fields.insert(
                "status".to_owned(),
                json!(if blocked { "blocked" } else { "ok" }),
            );
            fields.insert("items".to_owned(), json!(items));
            fields.insert("cross_namespace_edges".to_owned(), to_value(&result.edges));
        }
        Tool::ReadSource => {
            let wanted = loaded.item_id.clone().unwrap_or_default();
            fields.insert("item_id".to_owned(), json!(wanted));
            match pack
                .items
                .iter()
                .find(|item| item.id == wanted && !unauthorized)
            {
                Some(item) => {
                    fields.insert("status".to_owned(), json!("resolved"));
                    fields.insert("item".to_owned(), item_view(item, disclose, &redactor));
                }
                None => {
                    // Unknown, omitted, or out of scope: never looked up outside the
                    // compiled, authorized pack.
                    fields.insert("status".to_owned(), json!("unresolved"));
                    fields.insert("item".to_owned(), Value::Null);
                }
            }
        }
        Tool::Check => {
            fields.insert(
                "citation_contract".to_owned(),
                json!("molly.citation_check.v1"),
            );
            fields.insert(
                "pointer_resolution_is_not_entailment".to_owned(),
                json!(true),
            );
            let abstention = evaluate_abstention(pack).map_err(|error| {
                ToolFailure::new(
                    "CHECK_FAILED",
                    format!("Abstention evaluation failed: {error}"),
                )
            })?;
            let strict = CitationCheckOptions {
                verify_item_content_sha256: true,
            };
            let (outcome, status, report) = match &loaded.candidate {
                None => {
                    if abstention.required || pack.items.is_empty() {
                        ("no_answer_found", "abstained", None)
                    } else {
                        ("grounded_allowed", "ok", None)
                    }
                }
                Some(candidate) => {
                    let report = verify_citations_with_options(pack, candidate, &strict).map_err(
                        |error| {
                            ToolFailure::new(
                                "CHECK_FAILED",
                                format!("Citation check failed: {error}"),
                            )
                        },
                    )?;
                    let outcome = match report.verdict {
                        CheckVerdict::Pass if !abstention.required => ("citation_pass", "ok"),
                        CheckVerdict::Pass | CheckVerdict::NoAnswerFound => {
                            ("no_answer_found", "abstained")
                        }
                        CheckVerdict::Fail => ("citation_fail", "rejected"),
                    };
                    (outcome.0, outcome.1, Some(report))
                }
            };
            let (unsupported, uncited, fabricated, gaps, unresolved) = match &report {
                Some(report) => {
                    let fabricated: Vec<Value> = report
                        .violations
                        .iter()
                        .filter(|violation| violation.code == ViolationCode::CitationUnknownItem)
                        .map(to_value)
                        .collect();
                    (
                        claim_ids_with(report, ClaimStatus::Failed),
                        claim_ids_with(report, ClaimStatus::Uncited),
                        fabricated,
                        to_value(&report.gaps),
                        unresolved_citations(report),
                    )
                }
                None => (
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    to_value(&abstention.blockers),
                    Vec::new(),
                ),
            };
            fields.insert("abstention".to_owned(), to_value(&abstention));
            fields.insert("outcome".to_owned(), json!(outcome));
            fields.insert("status".to_owned(), json!(status));
            fields.insert(
                "candidate_supplied".to_owned(),
                json!(loaded.candidate.is_some()),
            );
            fields.insert(
                "citation_check".to_owned(),
                report.as_ref().map_or(Value::Null, to_value),
            );
            fields.insert("unsupported_claims".to_owned(), json!(unsupported));
            fields.insert("uncited_claims".to_owned(), json!(uncited));
            fields.insert("fabricated_pointers".to_owned(), json!(fabricated));
            fields.insert("unresolved_citations".to_owned(), json!(unresolved));
            fields.insert("gaps".to_owned(), gaps);
            fields.insert("items".to_owned(), json!(items));
        }
    }
    Ok(Value::Object(fields))
}

/// A request for a workspace or account this server is not bound to. The store is not
/// opened and nothing is ranked.
fn scope_denied(tool: Tool, config: &ServerConfig, loaded: &Loaded) -> Value {
    let blocker = json!({
        "code": "SCOPE_UNAUTHORIZED",
        "namespace": "work",
        "status": "unauthorized",
        "message": "This read-only server is bound to another workspace or account; the request was refused before retrieval.",
        "referent": null,
    });
    let (schema, name) = schema_and_name(tool);
    let status = match tool {
        Tool::Retrieve => "blocked",
        Tool::Check => "abstained",
        Tool::ReadSource => "unresolved",
    };
    let mut fields = json!({
        "schema": schema,
        "tool": name,
        "skill_version": SKILL_VERSION,
        "status": status,
        "scope_authorized": false,
        "retrieval_item_ids": [],
        "retrieval_source_ids": [],
        "items": [],
        "blockers": [blocker],
        "omissions": [],
        "unresolved_edges": [],
        "pack_sha256": null,
        "pack_digest_valid": false,
        "source_disclosure": config.disclose_source && loaded.disclose_source.unwrap_or(true),
        "read_only": true,
        "model_calls": 0,
        "mutations": 0,
    });
    if let Some(map) = fields.as_object_mut() {
        if tool == Tool::Check {
            map.insert("outcome".to_owned(), json!("no_answer_found"));
            map.insert(
                "citation_contract".to_owned(),
                json!("molly.citation_check.v1"),
            );
            map.insert(
                "candidate_supplied".to_owned(),
                json!(loaded.candidate.is_some()),
            );
            map.insert("citation_check".to_owned(), Value::Null);
            map.insert("unsupported_claims".to_owned(), json!([]));
            map.insert("uncited_claims".to_owned(), json!([]));
            map.insert("fabricated_pointers".to_owned(), json!([]));
            map.insert("unresolved_citations".to_owned(), json!([]));
            map.insert("gaps".to_owned(), json!([blocker]));
        }
        if tool == Tool::ReadSource {
            map.insert("item_id".to_owned(), json!(loaded.item_id));
            map.insert("item".to_owned(), Value::Null);
        }
        if loaded.seams.is_some() {
            map.insert(
                "seam_guidance".to_owned(),
                blocked_guidance(
                    "SEAM_SCOPE_UNAUTHORIZED",
                    "This read-only server is bound to another workspace or account, so no seam guidance is given.",
                    None,
                ),
            );
        }
    }
    fields
}

fn compile_schema() -> Value {
    json!({
        "type": "object",
        "description": "Three-graph compile request, the same document molly-core knowledge pack and ask read. mode defaults to ask.",
        "properties": {
            "mode": { "type": "string", "enum": ["ask", "plan", "execute"] },
            "workspace_id": { "type": "string", "minLength": 1 },
            "account_id": { "type": "string", "minLength": 1 },
            "base_revision": { "type": "string" },
            "grant": {
                "type": "object",
                "description": "Scope grant for this workspace and account. A grant that does not authorize the workspace is refused with SCOPE_UNAUTHORIZED before ranking."
            },
            "task_id": { "type": "string" },
            "composer_lock": { "type": "object", "description": "Detailed composer.lock summary pinning the framework version." },
            "framework_packages": { "type": "array", "items": { "type": "string" } },
            "concept": { "type": "string" },
            "explicit_targets": { "type": "array", "items": { "type": "string" } },
            "explicit_references": { "type": "array", "items": { "type": "string" } },
            "required_tests": { "type": "array", "items": { "type": "string" } }
        },
        "required": ["workspace_id", "account_id", "base_revision", "grant"],
        "additionalProperties": false
    })
}

fn seams_schema() -> Value {
    json!({
        "type": "object",
        "description": "Optional seam question. Adds draft-only seam_guidance: applicable packs with digest, precedence, compatibility and executable status, the native Laravel idiom with framework citations, advisory Tarpit A-G and Clever C2 evidence from cited spans, and an optional draft handoff. The project directory is fixed by the server (--project).",
        "properties": {
            "seam_ids": { "type": "array", "items": { "type": "string" }, "maxItems": 16 },
            "source_guide_ids": { "type": "array", "items": { "type": "string" }, "maxItems": 16 },
            "subjects": { "type": "array", "items": { "type": "string" }, "maxItems": 64 },
            "handoff": {
                "type": "object",
                "properties": {
                    "seam_id": { "type": "string" },
                    "kind": { "type": "string", "enum": ["test", "change"] },
                    "contract": { "type": "object" }
                },
                "required": ["seam_id", "kind"],
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    })
}

/// The `tools/list` entries: exactly the allowlisted read-only tools.
pub fn tool_list() -> Value {
    let policy = json!({ "type": "object", "description": "Optional compiler policy overrides." });
    let disclose = json!({
        "type": "boolean",
        "description": "Ask for source text. Honored only when the server was started with source disclosure opted in; otherwise content stays withheld. Pass false to keep content withheld."
    });
    let candidate = json!({
        "type": "object",
        "description": "Structured candidate answer: {kind: \"answer\"|\"no_answer_found\", claims: [{id, text, citations: [{item_id, span?, source_id?, revision?, content_sha256?}]}], gaps?, abstention_reason?}.",
        "properties": {
            "kind": { "type": "string", "enum": ["answer", "no_answer_found"] },
            "claims": { "type": "array" },
            "gaps": { "type": "array" },
            "abstention_reason": { "type": "string" }
        },
        "required": ["kind"]
    });
    let annotations = json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false
    });
    json!([
        {
            "name": TOOL_RETRIEVE,
            "description": "Read-only: compile Molly's three-graph evidence pack (framework docs, application index, work graph) for one explicit workspace. Returns item ids, citation pointers, blockers and the pack digest. Source text is included only when source disclosure is opted in. Never writes, starts, approves, or calls a model.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "compile": compile_schema(),
                    "policy": policy,
                    "disclose_source": disclose,
                    "seams": seams_schema()
                },
                "required": ["compile"],
                "additionalProperties": false
            },
            "annotations": annotations
        },
        {
            "name": TOOL_CHECK,
            "description": "Read-only: compile the Ask pack and run Molly's citation checker (molly.citation_check.v1, strict content digests) on a structured candidate answer. Without a candidate it reports whether grounded answering is allowed or no_answer_found. Reports unsupported, uncited, fabricated and unresolved citations; never upgrades an unsupported claim.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "compile": compile_schema(),
                    "policy": policy,
                    "candidate": candidate,
                    "disclose_source": disclose,
                    "seams": seams_schema()
                },
                "required": ["compile"],
                "additionalProperties": false
            },
            "annotations": annotations
        },
        {
            "name": TOOL_READ_SOURCE,
            "description": "Read-only: resolve one evidence item id inside the pack compiled for this request and return its citation pointer. The span text is returned only when source disclosure is opted in and secret redaction leaves it unchanged. An id outside the authorized pack is unresolved.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "compile": compile_schema(),
                    "policy": policy,
                    "item_id": { "type": "string", "minLength": 1 },
                    "disclose_source": disclose
                },
                "required": ["compile", "item_id"],
                "additionalProperties": false
            },
            "annotations": annotations
        }
    ])
}
