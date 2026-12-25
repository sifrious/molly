//! Three-graph evidence compilation, atomic freeze, and fail-closed resume for `molly-run`
//! (MME-9525 / Slice D).
//!
//! Compiles a canonical `EvidencePack` (`molly.evidence_pack.v2`) from `molly-knowledge`
//! before warmup or any model request, persists the exact canonical JSON bytes atomically
//! under the run directory, verifies the live lease, and commits an `evidence_pack_frozen`
//! journal event referencing the digests.
//!
//! On resume, a committed `evidence_pack_frozen` event is loaded from disk and verified
//! fail-closed (never recomputed from live graph state). Missing or tampered committed
//! packs block recovery with zero model calls.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use molly_knowledge::compiler::{
    CompilePolicy, CompileRequest, ESTIMATOR_VERSION, ScopeGrant, compile_evidence_with_projected,
};
use molly_knowledge::composer_lock::summarize_detailed;
use molly_knowledge::evidence::{
    ApplicationSourceState, EvidenceBlocker, EvidenceBudget, EvidenceMode, EvidencePack,
    EvidenceScope, EvidenceSources, FrameworkSourceState, SCHEMA_V2, WorkSourceState,
};
use molly_knowledge::namespaces::{GraphNamespace, SourceStatus, VersionCompatibility};
use molly_knowledge::store::KnowledgeStore;
use molly_verify::{has_to_run, sha256_hex};
use serde_json::{Value, json};

use crate::durable::{self, Lease};
use crate::journal::Journal;
use crate::plan::Inputs;
use crate::workspace::Workspace;
use crate::{RunError, io, view};

/// Optional three-graph retrieval configuration supplied alongside [`crate::Options`].
///
/// Keeping this separate from [`crate::Task`] preserves the strict task contract
/// (`deny_unknown_fields`) while allowing callers to opt into native three-graph
/// compilation without breaking existing lexical runs.
#[derive(Debug, Clone)]
pub struct ThreeGraphConfig {
    pub store_path: PathBuf,
    pub workspace_id: String,
    pub account_id: String,
    pub grant: ScopeGrant,
    pub policy: CompilePolicy,
    pub work_scope_version: Option<String>,
    pub expected_work_revision: Option<String>,
    pub expected_work_watermark: Option<String>,
    pub framework_packages: Vec<String>,
    pub concept: Option<String>,
    pub include_application: Option<bool>,
    pub include_work: Option<bool>,
}

impl ThreeGraphConfig {
    /// Constructs an Execute-mode three-graph configuration with an active all-namespace
    /// grant and default compiler policy.
    #[must_use]
    pub fn new(
        store_path: impl Into<PathBuf>,
        workspace_id: impl Into<String>,
        account_id: impl Into<String>,
    ) -> Self {
        let workspace_id = workspace_id.into();
        let account_id = account_id.into();
        let grant = ScopeGrant::active_all(workspace_id.clone(), account_id.clone());
        Self {
            store_path: store_path.into(),
            workspace_id,
            account_id,
            grant,
            policy: CompilePolicy::for_mode(EvidenceMode::Execute),
            work_scope_version: None,
            expected_work_revision: None,
            expected_work_watermark: None,
            framework_packages: Vec::new(),
            concept: None,
            include_application: None,
            include_work: None,
        }
    }
}

/// Immutable frozen three-graph evidence pack carried on [`crate::plan::Plan`].
#[derive(Debug, Clone)]
pub struct FrozenEvidencePack {
    /// Canonical v2 evidence pack (`molly.evidence_pack.v2`).
    pub pack: EvidencePack,
    /// Exact canonical JSON bytes persisted under the run directory.
    pub canonical_json: Vec<u8>,
    /// Lowercase hex SHA-256 of `canonical_json`.
    pub canonical_bytes_sha256: String,
    /// Lowercase hex SHA-256 of the canonical compiler policy JSON.
    pub policy_sha256: String,
    /// Per-namespace source manifest digests recorded at freeze time.
    pub manifest_digests: BTreeMap<String, Option<String>>,
    /// Relative filename under the run directory holding `canonical_json`.
    pub file: String,
    /// True when loaded from a prior committed `evidence_pack_frozen` entry on resume.
    pub reused_from_freeze: bool,
}

/// Compile and atomically freeze a three-graph evidence pack for a new run, or load and
/// verify the committed frozen pack on resume.
///
/// Returns `Ok(None)` for legacy lexical runs when no committed pack exists and no
/// [`ThreeGraphConfig`] is provided.
///
/// # Errors
///
/// Returns [`RunError::Task`] if a `three_graph` workflow is run without knowledge
/// configuration, [`RunError::Lease`] if the lease is lost before committing to the
/// journal, or [`RunError::Io`] if atomic persistence fails or a committed frozen pack
/// is missing, tampered, or mismatched on resume.
#[allow(clippy::too_many_arguments)]
pub(crate) fn freeze_or_load_evidence_pack(
    dir: &Path,
    workspace: &Workspace,
    base: &[String],
    inputs: &Inputs,
    knowledge: Option<&ThreeGraphConfig>,
    epoch: u64,
    lease: Option<&Lease>,
    journal: &mut Journal,
) -> Result<Option<FrozenEvidencePack>, RunError> {
    let effective_base = inputs.task.revision.as_deref().unwrap_or(&workspace.base);
    if let Some(entry) = view::evidence_pack(journal.entries()) {
        let frozen = load_frozen_evidence_pack(
            dir,
            entry,
            &workspace.base,
            effective_base,
            &inputs.task.id,
        )?;
        return Ok(Some(frozen));
    }

    let Some(config) = knowledge else {
        if inputs.workflow.retrieval.strategy == "three_graph" {
            return Err(RunError::Task(
                "three_graph retrieval requested without knowledge store configuration".to_owned(),
            ));
        }
        return Ok(None);
    };

    let (pack, policy_sha256) = compile_for_run(config, workspace, effective_base, base, inputs)?;
    let canonical_str = pack
        .to_canonical_json()
        .map_err(|err| RunError::Io(format!("evidence pack serialize: {err}")))?;
    let canonical_json = canonical_str.into_bytes();
    let canonical_bytes_sha256 = sha256_hex(&canonical_json);
    let manifest_digests = collect_manifest_digests(&pack);

    let file = view::evidence_pack_file(epoch);
    let path = dir.join(&file);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io("mkdir work"))?;
    }
    check_pack_target(&path)?;
    durable::write_atomic(&path, &canonical_json).map_err(io("write frozen evidence pack"))?;

    if let Some(lease) = lease {
        lease.check()?;
    }

    journal.append(json!({
        "phase": "evidence_pack_frozen",
        "file": file,
        "schema": pack.schema,
        "pack_sha256": pack.pack_sha256,
        "canonical_bytes_sha256": canonical_bytes_sha256,
        "policy_sha256": policy_sha256,
        "base": workspace.base,
        "source_revision": effective_base,
        "workspace_id": pack.scope.workspace_id,
        "task_id": pack.scope.task_id,
        "manifest_digests": manifest_digests,
        "items": pack.items.len(),
        "omissions": pack.omissions.len(),
        "blockers": pack.blockers.len(),
    }))?;

    Ok(Some(FrozenEvidencePack {
        pack,
        canonical_json,
        canonical_bytes_sha256,
        policy_sha256,
        manifest_digests,
        file,
        reused_from_freeze: false,
    }))
}

fn compile_for_run(
    config: &ThreeGraphConfig,
    workspace: &Workspace,
    effective_base: &str,
    base: &[String],
    inputs: &Inputs,
) -> Result<(EvidencePack, String), RunError> {
    let mut policy = config.policy.clone();
    policy.max_context_tokens = policy
        .max_context_tokens
        .min(inputs.workflow.retrieval.max_context_tokens);

    let (projected_pack, projected_dropped) = crate::pack::project_base_files(
        &workspace.candidate(),
        &workspace.trusted,
        base,
        &inputs.task,
        inputs.workflow.retrieval.max_context_tokens,
    );
    let prompt_framing_tokens =
        crate::prompt::base_prompt_framing_bytes(&inputs.task, &projected_pack, &projected_dropped)
            .div_ceil(4);
    policy.reserved_overhead_tokens = policy.reserved_overhead_tokens.max(prompt_framing_tokens);
    let projected_sources = crate::prompt::projected_source_files(&projected_pack, effective_base);

    let policy_bytes = serde_json::to_vec(&policy)
        .map_err(|err| RunError::Io(format!("serialize compile policy: {err}")))?;
    let policy_sha256 = sha256_hex(&policy_bytes);

    let lock_path = workspace.candidate().join("composer.lock");
    let composer_lock = match std::fs::read_to_string(&lock_path) {
        Ok(contents) => match summarize_detailed(&contents) {
            Ok(summary) => Some(summary),
            Err(err) => {
                let pack = blocked_pack(
                    config,
                    effective_base,
                    &inputs.task.id,
                    &policy,
                    EvidenceBlocker {
                        code: "composer_lock_invalid".to_owned(),
                        namespace: GraphNamespace::Framework,
                        status: SourceStatus::Invalid,
                        message: err,
                        referent: Some("composer.lock".to_owned()),
                    },
                )?;
                return Ok((pack, policy_sha256));
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            let pack = blocked_pack(
                config,
                effective_base,
                &inputs.task.id,
                &policy,
                EvidenceBlocker {
                    code: "composer_lock_unreadable".to_owned(),
                    namespace: GraphNamespace::Framework,
                    status: SourceStatus::Invalid,
                    message: format!("failed to read composer.lock: {err}"),
                    referent: Some("composer.lock".to_owned()),
                },
            )?;
            return Ok((pack, policy_sha256));
        }
    };

    let required_tests: Vec<String> = base
        .iter()
        .filter(|path| {
            has_to_run(
                &inputs.task.protected,
                inputs.task.required_tests.as_deref(),
                path,
            )
        })
        .cloned()
        .collect();

    let concept = config.concept.clone().unwrap_or_else(|| {
        if inputs.task.symbols.is_empty() {
            inputs.task.title.clone()
        } else {
            format!("{} {}", inputs.task.title, inputs.task.symbols.join(" "))
        }
    });

    let request = CompileRequest {
        mode: EvidenceMode::Execute,
        workspace_id: config.workspace_id.clone(),
        account_id: config.account_id.clone(),
        base_revision: effective_base.to_owned(),
        grant: config.grant.clone(),
        task_id: Some(inputs.task.id.clone()),
        work_scope_version: config.work_scope_version.clone(),
        expected_work_revision: config.expected_work_revision.clone(),
        expected_work_watermark: config.expected_work_watermark.clone(),
        composer_lock,
        framework_packages: config.framework_packages.clone(),
        concept,
        explicit_targets: inputs.task.authorized_files.clone(),
        explicit_references: inputs
            .task
            .references
            .iter()
            .map(|r| r.path.clone())
            .collect(),
        required_tests,
        include_application: config.include_application,
        include_work: config.include_work,
    };

    let store = match KnowledgeStore::open(&config.store_path) {
        Ok(store) => store,
        Err(err) => {
            let pack = blocked_pack(
                config,
                effective_base,
                &inputs.task.id,
                &policy,
                EvidenceBlocker {
                    code: "knowledge_store_unavailable".to_owned(),
                    namespace: GraphNamespace::Application,
                    status: SourceStatus::Missing,
                    message: format!("failed to open knowledge store: {err}"),
                    referent: None,
                },
            )?;
            return Ok((pack, policy_sha256));
        }
    };

    match compile_evidence_with_projected(&store, &request, &policy, &projected_sources) {
        Ok(result) => Ok((result.pack, policy_sha256)),
        Err(err) => {
            let pack = blocked_pack(
                config,
                effective_base,
                &inputs.task.id,
                &policy,
                EvidenceBlocker {
                    code: "knowledge_store_error".to_owned(),
                    namespace: GraphNamespace::Application,
                    status: SourceStatus::Invalid,
                    message: format!("failed to compile three-graph evidence: {err}"),
                    referent: None,
                },
            )?;
            Ok((pack, policy_sha256))
        }
    }
}

fn blocked_pack(
    config: &ThreeGraphConfig,
    base_revision: &str,
    task_id: &str,
    policy: &CompilePolicy,
    blocker: EvidenceBlocker,
) -> Result<EvidencePack, RunError> {
    let pack = EvidencePack {
        schema: SCHEMA_V2.to_owned(),
        mode: EvidenceMode::Execute,
        scope: EvidenceScope {
            workspace_id: config.workspace_id.clone(),
            base_revision: base_revision.to_owned(),
            task_id: Some(task_id.to_owned()),
            policy_version: policy.policy_version.clone(),
        },
        sources: EvidenceSources {
            framework: FrameworkSourceState {
                status: SourceStatus::Missing,
                manifest_sha256: None,
                package_version: None,
                docs_revision: None,
                compatibility: VersionCompatibility::Unknown,
            },
            application: ApplicationSourceState {
                status: SourceStatus::Missing,
                manifest_sha256: None,
                revision: None,
            },
            work: WorkSourceState {
                status: SourceStatus::Missing,
                manifest_sha256: None,
                observed_at: None,
                watermark: None,
            },
        },
        budget: EvidenceBudget {
            max_context_tokens: policy.max_context_tokens,
            estimated_tokens: policy.reserved_overhead_tokens,
            estimator: ESTIMATOR_VERSION.to_owned(),
            provider_tokens: None,
        },
        items: Vec::new(),
        omissions: Vec::new(),
        blockers: vec![blocker],
        pack_sha256: String::new(),
    };
    pack.freeze()
        .map_err(|err| RunError::Io(format!("freeze blocked evidence pack: {err}")))
}

/// Load and strictly verify a committed frozen evidence pack from disk on resume.
fn load_frozen_evidence_pack(
    dir: &Path,
    entry: &Value,
    expected_base: &str,
    expected_source_revision: &str,
    expected_task_id: &str,
) -> Result<FrozenEvidencePack, RunError> {
    let file = entry["file"]
        .as_str()
        .filter(|name| is_safe_pack_rel_path(name))
        .ok_or_else(|| {
            RunError::Io("frozen_pack_corrupt: journal entry has invalid file name".to_owned())
        })?;
    let expected_pack_sha256 = entry["pack_sha256"].as_str().ok_or_else(|| {
        RunError::Io("frozen_pack_corrupt: journal entry missing pack_sha256".to_owned())
    })?;
    let expected_bytes_sha256 = entry["canonical_bytes_sha256"].as_str().ok_or_else(|| {
        RunError::Io("frozen_pack_corrupt: journal entry missing canonical_bytes_sha256".to_owned())
    })?;
    let policy_sha256 = entry["policy_sha256"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let journal_base = entry["base"].as_str().ok_or_else(|| {
        RunError::Io("frozen_pack_corrupt: journal entry missing base".to_owned())
    })?;
    let journal_workspace_id = entry["workspace_id"].as_str().ok_or_else(|| {
        RunError::Io("frozen_pack_corrupt: journal entry missing workspace_id".to_owned())
    })?;
    let journal_task_id = entry["task_id"].as_str();

    let path = dir.join(file);
    let meta = std::fs::symlink_metadata(&path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            RunError::Io(format!(
                "frozen_pack_missing: committed evidence pack {file} is missing"
            ))
        } else {
            RunError::Io(format!("frozen_pack_corrupt: {file}: {err}"))
        }
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(RunError::Io(format!(
            "frozen_pack_corrupt: committed evidence pack {file} is not a regular file"
        )));
    }

    let canonical_json = std::fs::read(&path)
        .map_err(|err| RunError::Io(format!("frozen_pack_corrupt: read {file}: {err}")))?;
    let actual_bytes_sha256 = sha256_hex(&canonical_json);
    if actual_bytes_sha256 != expected_bytes_sha256 {
        return Err(RunError::Io(format!(
            "frozen_pack_corrupt: canonical bytes sha256 mismatch for {file} (expected {expected_bytes_sha256}, got {actual_bytes_sha256})"
        )));
    }

    let pack: EvidencePack = serde_json::from_slice(&canonical_json).map_err(|err| {
        RunError::Io(format!(
            "frozen_pack_corrupt: invalid evidence pack JSON in {file}: {err}"
        ))
    })?;

    if pack.schema != SCHEMA_V2 {
        return Err(RunError::Io(format!(
            "frozen_pack_corrupt: unexpected evidence pack schema {}",
            pack.schema
        )));
    }
    let valid = pack.verify_digest().map_err(|err| {
        RunError::Io(format!(
            "frozen_pack_corrupt: digest verification failed: {err}"
        ))
    })?;
    if !valid || pack.pack_sha256 != expected_pack_sha256 {
        return Err(RunError::Io(format!(
            "frozen_pack_corrupt: pack_sha256 mismatch for {file}"
        )));
    }

    if journal_base != expected_base || pack.scope.base_revision != expected_source_revision {
        return Err(RunError::Io(format!(
            "frozen_pack_identity_mismatch: base revision mismatch (expected workspace {expected_base} / source {expected_source_revision}, pack has {})",
            pack.scope.base_revision
        )));
    }
    if pack.scope.workspace_id != journal_workspace_id {
        return Err(RunError::Io(format!(
            "frozen_pack_identity_mismatch: workspace_id mismatch (expected {journal_workspace_id}, pack has {})",
            pack.scope.workspace_id
        )));
    }
    if journal_task_id != Some(expected_task_id)
        || pack.scope.task_id.as_deref() != Some(expected_task_id)
    {
        return Err(RunError::Io(format!(
            "frozen_pack_identity_mismatch: task_id mismatch (expected {expected_task_id})"
        )));
    }

    let manifest_digests = collect_manifest_digests(&pack);
    Ok(FrozenEvidencePack {
        pack,
        canonical_json,
        canonical_bytes_sha256: actual_bytes_sha256,
        policy_sha256,
        manifest_digests,
        file: file.to_owned(),
        reused_from_freeze: true,
    })
}

fn is_safe_pack_rel_path(name: &str) -> bool {
    if name.is_empty() || name.contains('\\') {
        return false;
    }
    let parts: Vec<Component<'_>> = Path::new(name).components().collect();
    match parts.as_slice() {
        [Component::Normal(dir), Component::Normal(_)] => *dir == "work",
        _ => false,
    }
}

fn check_pack_target(path: &Path) -> Result<(), RunError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(RunError::Io(
            "frozen evidence pack target is a symlink; refusing to follow it".to_owned(),
        )),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io("check frozen evidence pack target")(err)),
    }
}

pub(crate) fn collect_manifest_digests(pack: &EvidencePack) -> BTreeMap<String, Option<String>> {
    let mut map = BTreeMap::new();
    map.insert(
        "application".to_owned(),
        pack.sources.application.manifest_sha256.clone(),
    );
    map.insert(
        "framework".to_owned(),
        pack.sources.framework.manifest_sha256.clone(),
    );
    map.insert("work".to_owned(), pack.sources.work.manifest_sha256.clone());
    map
}

/// Per-namespace evidence counts for bundle provenance projection.
#[must_use]
pub(crate) fn per_source_stats(pack: &EvidencePack) -> BTreeMap<&'static str, Value> {
    let mut stats = BTreeMap::new();
    for (ns, name) in [
        (GraphNamespace::Application, "application"),
        (GraphNamespace::Framework, "framework"),
        (GraphNamespace::Work, "work"),
    ] {
        let mut items = 0usize;
        let mut mandatory_items = 0usize;
        let mut bytes = 0usize;
        for item in &pack.items {
            if item.namespace == ns {
                items = items.saturating_add(1);
                if item.mandatory {
                    mandatory_items = mandatory_items.saturating_add(1);
                }
                bytes = bytes.saturating_add(item.content.len());
            }
        }
        let omissions = pack.omissions.iter().filter(|o| o.namespace == ns).count();
        let blockers = pack.blockers.iter().filter(|b| b.namespace == ns).count();
        stats.insert(
            name,
            json!({
                "items": items,
                "mandatory_items": mandatory_items,
                "omissions": omissions,
                "blockers": blockers,
                "bytes": bytes,
            }),
        );
    }
    stats
}
