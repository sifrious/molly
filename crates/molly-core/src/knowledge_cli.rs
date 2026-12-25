//! Read-only `molly-core knowledge pack` and `molly-core ask` commands (MME-9853, Slice E).
//!
//! Both commands load a JSON request, open the knowledge store through a private temporary
//! copy (so the store file, its WAL/SHM sidecars and the workspace are never written; the copy is one
//! consistent SQLite snapshot, never separately copied main and WAL files), and
//! call the one shared compiler, `molly_knowledge::compiler::compile_evidence`. `ask` then
//! runs the shared citation checker (`molly.citation_check.v1`) with strict item content
//! digest verification, or evaluates abstention when no candidate answer is supplied.
//!
//! Neither command takes an execution lease, writes a journal, checks out a workspace,
//! runs tests, or calls a model.
//!
//! When an `ask` request carries a `seams` object, `ask` adds `seam_guidance`
//! (`molly.seam_guidance.v1`, MME-9852) from `molly_seams::ask::guidance`: the applicable seam
//! packs read from the project named by `--workspace` (default: the working directory) and the
//! Molly package named by `--package-root`, native Laravel idioms cited from the compiled pack,
//! advisory Tarpit and Clever evidence, and an optional draft handoff. Directories come only from
//! those flags, never from the request.
//!
//! Exit codes: 0 when the pack compiled without blockers (and, for `ask`, the outcome is
//! `grounded_allowed` or `citation_pass`); 3 when the pack has blockers, `ask` abstains
//! (`no_answer_found`), a candidate answer fails the citation check, or requested seam guidance
//! is blocked; 1 when the request file, request JSON or store cannot be used; 2 for usage errors.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use molly_knowledge::citation_check::{
    CheckVerdict, CitationCheckOptions, CitationCheckReport, ClaimStatus, StructuredResponse,
    ViolationCode, evaluate_abstention, verify_citations_with_options,
};
use molly_knowledge::compiler::{CompilePolicy, CompileRequest, CompileResult, compile_evidence};
use molly_knowledge::store::KnowledgeStore;
use molly_seams::ask::{SeamContext, SeamQuestion, guidance};
use serde_json::{Map, Value, json};

/// Largest request file accepted, in bytes.
const MAX_REQUEST_BYTES: u64 = 8 * 1024 * 1024;

/// Default store path when neither `--store` nor the request names one.
const DEFAULT_STORE: &str = ".molly/knowledge.sqlite";

pub const PACK_CLI_SCHEMA: &str = "molly.knowledge_pack_cli.v1";
pub const ASK_CLI_SCHEMA: &str = "molly.ask_cli.v1";

/// Corpus describing the two read-only commands, listed by `capabilities --json`.
pub const CLI_CORPUS: &[u8] = include_bytes!("../contracts/knowledge-cli.json");

/// A command failure: `Usage` exits 2, `Input` exits 1.
#[derive(Debug)]
pub enum CliError {
    Usage(String),
    Input(String),
}

/// A read-only knowledge command.
pub type CliCommand = fn(&[&str]) -> Result<(String, u8), CliError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    KnowledgePack,
    Ask,
}

/// Parsed flags shared by both commands. `workspace` and `package_root` are `ask` only.
struct Flags {
    request: PathBuf,
    store: Option<PathBuf>,
    workspace: Option<PathBuf>,
    package_root: Option<PathBuf>,
}

fn name_of(arg: &str) -> &str {
    arg.split('=').next().unwrap_or(arg)
}

fn parse_flags(command: &str, args: &[&str]) -> Result<Flags, CliError> {
    let mut request = None;
    let mut store = None;
    let mut workspace = None;
    let mut package_root = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index];
        if arg == "--json" {
            index += 1;
            continue;
        }
        let slot = match arg {
            "--request" => &mut request,
            "--store" => &mut store,
            "--workspace" if command == "ask" => &mut workspace,
            "--package-root" if command == "ask" => &mut package_root,
            _ => {
                return Err(CliError::Usage(format!(
                    "Unexpected argument {} for {command}.",
                    quote(name_of(arg))
                )));
            }
        };
        if slot.is_some() {
            return Err(CliError::Usage(format!("{arg} was given more than once.")));
        }
        let Some(value) = args.get(index + 1).filter(|value| !value.starts_with("--")) else {
            return Err(CliError::Usage(format!("{arg} needs a value.")));
        };
        if value.is_empty() {
            return Err(CliError::Usage(format!("{arg} needs a non-empty path.")));
        }
        *slot = Some(PathBuf::from(value));
        index += 2;
    }
    let Some(request) = request else {
        return Err(CliError::Usage(format!(
            "{command} needs --request <file.json>."
        )));
    };
    Ok(Flags {
        request,
        store,
        workspace,
        package_root,
    })
}

/// Quotes caller text for a message, escaping control characters.
fn quote(text: &str) -> String {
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
    out.push('"');
    out
}

fn read_request(path: &Path) -> Result<Value, CliError> {
    let shown = quote(&path.display().to_string());
    let meta = std::fs::metadata(path)
        .map_err(|error| CliError::Input(format!("Cannot read request file {shown}: {error}")))?;
    if !meta.is_file() {
        return Err(CliError::Input(format!(
            "Request {shown} is not a regular file."
        )));
    }
    if meta.len() > MAX_REQUEST_BYTES {
        return Err(CliError::Input(format!(
            "Request {shown} is larger than {MAX_REQUEST_BYTES} bytes."
        )));
    }
    let bytes = std::fs::read(path)
        .map_err(|error| CliError::Input(format!("Cannot read request file {shown}: {error}")))?;
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(CliError::Input(format!("Request {shown} is empty.")));
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|error| CliError::Input(format!("Request {shown} is not valid JSON: {error}.")))?;
    if !value.is_object() {
        return Err(CliError::Input(format!(
            "Request {shown} must be a JSON object."
        )));
    }
    Ok(value)
}

const ENVELOPE_KEYS: &[&str] = &[
    "compile",
    "request",
    "policy",
    "store",
    "candidate",
    "answer",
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

fn reject_unknown(
    object: &Map<String, Value>,
    allowed: &[&str],
    what: &str,
) -> Result<(), CliError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(CliError::Input(format!(
                "Unknown {what} field {}.",
                quote(key)
            )));
        }
    }
    Ok(())
}

/// The compile request, policy, candidate answer, store and seam question named by a request
/// document.
struct Loaded {
    compile: CompileRequest,
    policy: CompilePolicy,
    candidate: Option<StructuredResponse>,
    store: Option<PathBuf>,
    seams: Option<SeamQuestion>,
}

fn load(command: Command, document: Value) -> Result<Loaded, CliError> {
    let object = document.as_object().cloned().unwrap_or_default();
    let enveloped = object.contains_key("compile") || object.contains_key("request");

    let seams_value = object
        .get("seams")
        .cloned()
        .filter(|value| !value.is_null());
    let (mut compile_value, policy_value, candidate_value, store_value) = if enveloped {
        reject_unknown(&object, ENVELOPE_KEYS, "request")?;
        if object.contains_key("compile") && object.contains_key("request") {
            return Err(CliError::Input(
                "Request names both \"compile\" and \"request\"; use one.".to_owned(),
            ));
        }
        let compile = object
            .get("compile")
            .or_else(|| object.get("request"))
            .cloned()
            .unwrap_or(Value::Null);
        if object.contains_key("candidate") && object.contains_key("answer") {
            return Err(CliError::Input(
                "Request names both \"candidate\" and \"answer\"; use one.".to_owned(),
            ));
        }
        let candidate = object
            .get("candidate")
            .or_else(|| object.get("answer"))
            .cloned();
        (
            compile,
            object.get("policy").cloned(),
            candidate,
            object.get("store").cloned(),
        )
    } else {
        let mut bare = object.clone();
        let store = bare.remove("store");
        let policy = bare.remove("policy");
        let candidate = bare.remove("candidate").or_else(|| bare.remove("answer"));
        bare.remove("seams");
        (Value::Object(bare), policy, candidate, store)
    };

    let Some(compile_object) = compile_value.as_object_mut() else {
        return Err(CliError::Input(
            "The compile request must be a JSON object.".to_owned(),
        ));
    };
    reject_unknown(compile_object, COMPILE_KEYS, "compile request")?;
    if command == Command::Ask && !compile_object.contains_key("mode") {
        compile_object.insert("mode".to_owned(), json!("ask"));
    }
    if command == Command::KnowledgePack && candidate_value.is_some() {
        return Err(CliError::Input(
            "knowledge pack does not check answers; use molly-core ask for a candidate.".to_owned(),
        ));
    }
    if command == Command::KnowledgePack && seams_value.is_some() {
        return Err(CliError::Input(
            "knowledge pack does not build seam guidance; use molly-core ask with seams."
                .to_owned(),
        ));
    }
    let seams = seams_value
        .as_ref()
        .map(SeamQuestion::from_value)
        .transpose()
        .map_err(CliError::Input)?;
    for field in ["workspace_id", "account_id"] {
        if compile_object
            .get(field)
            .and_then(Value::as_str)
            .is_none_or(|text| text.trim().is_empty())
        {
            return Err(CliError::Input(format!(
                "The compile request needs a non-empty {field}."
            )));
        }
    }
    let compile: CompileRequest = serde_json::from_value(compile_value)
        .map_err(|error| CliError::Input(format!("Invalid compile request: {error}.")))?;

    let mut policy_json = serde_json::to_value(CompilePolicy::for_mode(compile.mode))
        .map_err(|error| CliError::Input(error.to_string()))?;
    if let Some(policy_value) = policy_value.filter(|value| !value.is_null()) {
        let Some(overrides) = policy_value.as_object() else {
            return Err(CliError::Input("policy must be a JSON object.".to_owned()));
        };
        reject_unknown(overrides, POLICY_KEYS, "policy")?;
        if let Some(target) = policy_json.as_object_mut() {
            for (key, value) in overrides {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    let policy: CompilePolicy = serde_json::from_value(policy_json)
        .map_err(|error| CliError::Input(format!("Invalid policy: {error}.")))?;

    let candidate = match candidate_value.filter(|value| !value.is_null()) {
        None => None,
        Some(value) => {
            let Some(candidate_object) = value.as_object() else {
                return Err(CliError::Input(
                    "candidate must be a JSON object.".to_owned(),
                ));
            };
            reject_unknown(
                candidate_object,
                &["kind", "claims", "gaps", "abstention_reason"],
                "candidate",
            )?;
            if !candidate_object.contains_key("kind") {
                return Err(CliError::Input(
                    "candidate needs a kind of \"answer\" or \"no_answer_found\".".to_owned(),
                ));
            }
            let parsed: StructuredResponse = serde_json::from_value(value)
                .map_err(|error| CliError::Input(format!("Invalid candidate: {error}.")))?;
            Some(parsed)
        }
    };

    let store = match store_value.filter(|value| !value.is_null()) {
        None => None,
        Some(Value::String(path)) if !path.trim().is_empty() => Some(PathBuf::from(path)),
        Some(_) => {
            return Err(CliError::Input(
                "store must be a non-empty path string.".to_owned(),
            ));
        }
    };

    Ok(Loaded {
        compile,
        policy,
        candidate,
        store,
        seams,
    })
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A private temporary copy of the store, removed when dropped.
struct StoreCopy {
    dir: PathBuf,
    db: PathBuf,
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

/// Writes a transactionally consistent snapshot of the store into a fresh temporary directory.
/// The original files are only read.
fn copy_store_read_only(store: &Path) -> Result<StoreCopy, CliError> {
    let shown = quote(&store.display().to_string());
    for candidate in [
        store.to_path_buf(),
        sidecar(store, "-wal"),
        sidecar(store, "-shm"),
    ] {
        if let Ok(meta) = std::fs::symlink_metadata(&candidate)
            && meta.file_type().is_symlink()
        {
            return Err(CliError::Input(format!(
                "Refusing symlinked knowledge store path {}.",
                quote(&candidate.display().to_string())
            )));
        }
    }
    if let Some(parent) = store.parent()
        && !parent.as_os_str().is_empty()
        && std::fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Err(CliError::Input(format!(
            "Refusing knowledge store in a symlinked directory {shown}."
        )));
    }
    let meta = std::fs::metadata(store).map_err(|error| {
        CliError::Input(format!("Cannot open knowledge store {shown}: {error}"))
    })?;
    if !meta.is_file() {
        return Err(CliError::Input(format!(
            "Knowledge store {shown} is not a regular file."
        )));
    }
    if meta.len() == 0 {
        return Err(CliError::Input(format!(
            "Knowledge store {shown} is empty."
        )));
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "molly-core-knowledge-ro-{}-{nanos}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).map_err(|error| {
        CliError::Input(format!("Cannot create a temporary directory: {error}"))
    })?;
    let copy = StoreCopy {
        db: dir.join("knowledge.sqlite"),
        dir,
    };
    // One consistent SQLite snapshot (including committed WAL content). The source is opened
    // read-only, so the store file and its sidecars are never written.
    KnowledgeStore::snapshot_file_consistent(store, &copy.db).map_err(|error| {
        CliError::Input(format!(
            "Cannot read knowledge store {shown}: {}",
            error.message
        ))
    })?;
    Ok(copy)
}

fn open_copy(copy: &StoreCopy) -> Result<KnowledgeStore, CliError> {
    let store = KnowledgeStore::open_existing_raw(&copy.db).map_err(|error| {
        CliError::Input(format!(
            "Knowledge store cannot be opened: {}",
            error.message
        ))
    })?;
    store.assert_compatible().map_err(|error| {
        CliError::Input(format!("Knowledge store is not usable: {}", error.message))
    })?;
    Ok(store)
}

fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                out.insert(key.clone(), canonicalize(&map[key]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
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

fn common_fields(result: &CompileResult) -> Map<String, Value> {
    let pack = &result.pack;
    let item_ids: Vec<&str> = pack.items.iter().map(|item| item.id.as_str()).collect();
    let mut source_ids: Vec<&str> = pack
        .items
        .iter()
        .map(|item| item.source.id.as_str())
        .collect();
    source_ids.sort_unstable();
    source_ids.dedup();
    let mut fields = Map::new();
    fields.insert("pack".to_owned(), to_value(pack));
    fields.insert("pack_sha256".to_owned(), json!(pack.pack_sha256));
    fields.insert(
        "pack_digest_valid".to_owned(),
        json!(pack.verify_digest().unwrap_or(false)),
    );
    fields.insert("mode".to_owned(), to_value(&pack.mode));
    fields.insert("retrieval_item_ids".to_owned(), json!(item_ids));
    fields.insert("retrieval_source_ids".to_owned(), json!(source_ids));
    fields.insert("cross_namespace_edges".to_owned(), to_value(&result.edges));
    fields.insert(
        "unresolved_edges".to_owned(),
        to_value(&result.unresolved_edges),
    );
    fields.insert("source_statuses".to_owned(), source_statuses(result));
    fields.insert("blockers".to_owned(), to_value(&pack.blockers));
    fields.insert("omissions".to_owned(), to_value(&pack.omissions));
    fields.insert("trace".to_owned(), json!(result.trace));
    fields.insert("read_only".to_owned(), json!(true));
    fields.insert("model_calls".to_owned(), json!(0));
    fields.insert("mutations".to_owned(), json!(0));
    fields
}

struct Prepared {
    flags: Flags,
    loaded: Loaded,
    result: CompileResult,
    _copy: StoreCopy,
    _store: KnowledgeStore,
}

fn prepare(command: Command, name: &str, args: &[&str]) -> Result<Prepared, CliError> {
    let flags = parse_flags(name, args)?;
    let document = read_request(&flags.request)?;
    let loaded = load(command, document)?;
    if loaded.seams.is_none() && (flags.workspace.is_some() || flags.package_root.is_some()) {
        return Err(CliError::Input(
            "--workspace and --package-root apply only to a request with a seams object."
                .to_owned(),
        ));
    }
    let store_path = flags
        .store
        .clone()
        .or_else(|| loaded.store.clone())
        .unwrap_or_else(|| PathBuf::from(DEFAULT_STORE));
    let copy = copy_store_read_only(&store_path)?;
    let store = open_copy(&copy)?;
    let result = compile_evidence(&store, &loaded.compile, &loaded.policy).map_err(|error| {
        CliError::Input(format!("Knowledge store read failed: {}", error.message))
    })?;
    Ok(Prepared {
        flags,
        loaded,
        result,
        _copy: copy,
        _store: store,
    })
}

fn finish(fields: Map<String, Value>, code: u8) -> (String, u8) {
    let mut fields = fields;
    fields.insert("exit_code".to_owned(), json!(code));
    let text = serde_json::to_string(&canonicalize(&Value::Object(fields))).unwrap_or_default();
    (text, code)
}

/// `molly-core knowledge pack --request <file> [--store <path>] [--json]`.
pub fn knowledge_pack(args: &[&str]) -> Result<(String, u8), CliError> {
    let prepared = prepare(Command::KnowledgePack, "knowledge pack", args)?;
    let blocked = !prepared.result.pack.blockers.is_empty();
    let mut fields = common_fields(&prepared.result);
    fields.insert("schema".to_owned(), json!(PACK_CLI_SCHEMA));
    fields.insert("command".to_owned(), json!("knowledge pack"));
    fields.insert(
        "status".to_owned(),
        json!(if blocked { "blocked" } else { "ok" }),
    );
    Ok(finish(fields, if blocked { 3 } else { 0 }))
}

fn claim_ids_with(report: &CitationCheckReport, wanted: ClaimStatus) -> Vec<String> {
    report
        .claims
        .iter()
        .filter(|claim| claim.status == wanted)
        .map(|claim| claim.claim_id.clone())
        .collect()
}

/// `molly-core ask --request <file> [--store <path>] [--json]`.
pub fn ask(args: &[&str]) -> Result<(String, u8), CliError> {
    let prepared = prepare(Command::Ask, "ask", args)?;
    let pack = &prepared.result.pack;
    let abstention = evaluate_abstention(pack)
        .map_err(|error| CliError::Input(format!("Abstention evaluation failed: {error}")))?;
    let strict = CitationCheckOptions {
        verify_item_content_sha256: true,
    };

    let mut fields = common_fields(&prepared.result);
    fields.insert("schema".to_owned(), json!(ASK_CLI_SCHEMA));
    fields.insert("command".to_owned(), json!("ask"));
    fields.insert(
        "citation_contract".to_owned(),
        json!("molly.citation_check.v1"),
    );
    fields.insert(
        "pointer_resolution_is_not_entailment".to_owned(),
        json!(true),
    );
    fields.insert("abstention".to_owned(), to_value(&abstention));

    let (outcome, status, code, report) = match &prepared.loaded.candidate {
        None => {
            if abstention.required || pack.items.is_empty() {
                ("no_answer_found", "abstained", 3, None)
            } else {
                ("grounded_allowed", "ok", 0, None)
            }
        }
        Some(candidate) => {
            let report = verify_citations_with_options(pack, candidate, &strict)
                .map_err(|error| CliError::Input(format!("Citation check failed: {error}")))?;
            let outcome = match report.verdict {
                CheckVerdict::Pass if !abstention.required => ("citation_pass", "ok", 0),
                CheckVerdict::Pass | CheckVerdict::NoAnswerFound => {
                    ("no_answer_found", "abstained", 3)
                }
                CheckVerdict::Fail => ("citation_fail", "rejected", 3),
            };
            (outcome.0, outcome.1, outcome.2, Some(report))
        }
    };

    let (unsupported, uncited, fabricated, gaps) = match &report {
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
            )
        }
        None => (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            json!(abstention.blockers),
        ),
    };

    fields.insert("outcome".to_owned(), json!(outcome));
    fields.insert("status".to_owned(), json!(status));
    fields.insert(
        "candidate_supplied".to_owned(),
        json!(prepared.loaded.candidate.is_some()),
    );
    fields.insert(
        "citation_check".to_owned(),
        report.as_ref().map_or(Value::Null, to_value),
    );
    fields.insert("unsupported_claims".to_owned(), json!(unsupported));
    fields.insert("uncited_claims".to_owned(), json!(uncited));
    fields.insert("fabricated_pointers".to_owned(), json!(fabricated));
    fields.insert("gaps".to_owned(), gaps);

    let mut code = code;
    if let Some(question) = &prepared.loaded.seams {
        let project = match &prepared.flags.workspace {
            Some(dir) => Some(dir.clone()),
            None => std::env::current_dir().ok(),
        };
        let package_root = prepared
            .flags
            .package_root
            .clone()
            .unwrap_or_else(crate::seams_cli::default_package_root);
        let context = SeamContext {
            package_root: &package_root,
            project: project.as_deref(),
            request: &prepared.loaded.compile,
            pack,
            // The local command already prints every pack item's content.
            disclose_source: true,
        };
        let document = guidance(&context, question);
        if document["status"] == "blocked" {
            code = 3;
        }
        fields.insert("seam_guidance".to_owned(), document);
    }
    Ok(finish(fields, code))
}
