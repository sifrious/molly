//! Versioned evidence pack v2 contract (`molly.evidence_pack.v2`) shared by Ask, Plan,
//! and Execute (MME-9513 / MME-9525).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::context_pack::ContextPack;
use crate::namespaces::{GraphNamespace, SourceStatus, VersionCompatibility};

/// Canonical schema identifier for v2 evidence packs.
pub const SCHEMA_V2: &str = "molly.evidence_pack.v2";

/// Retrieval consumer mode sharing the single Rust evidence compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceMode {
    Ask,
    Plan,
    Execute,
}

/// Trusted scope pinning workspace, frozen base revision, optional task UUID, and policy version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceScope {
    pub workspace_id: String,
    pub base_revision: String,
    pub task_id: Option<String>,
    pub policy_version: String,
}

/// Framework namespace availability and version compatibility state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameworkSourceState {
    pub status: SourceStatus,
    pub manifest_sha256: Option<String>,
    pub package_version: Option<String>,
    pub docs_revision: Option<String>,
    pub compatibility: VersionCompatibility,
}

/// Application namespace availability and frozen revision state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationSourceState {
    pub status: SourceStatus,
    pub manifest_sha256: Option<String>,
    pub revision: Option<String>,
}

/// Work/TODO namespace availability and observation watermark state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkSourceState {
    pub status: SourceStatus,
    pub manifest_sha256: Option<String>,
    pub observed_at: Option<String>,
    pub watermark: Option<String>,
}

/// One graph beyond framework, application and work that the workspace registered in the store,
/// as the compiler found it: its name, the snapshot version it read, its status, and the digest
/// of that snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredSourceState {
    pub name: String,
    pub version: String,
    pub status: SourceStatus,
    pub snapshot_sha256: Option<String>,
}

/// Per-namespace source states carried on every v2 evidence pack.
///
/// `registered` lists the further graphs that the compiler read, in name order. It is left out of
/// the JSON when it is empty, so a pack without registered graphs keeps the exact bytes and
/// `pack_sha256` it always had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceSources {
    pub framework: FrameworkSourceState,
    pub application: ApplicationSourceState,
    pub work: WorkSourceState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registered: Vec<RegisteredSourceState>,
}

/// One graph of a pack by name, with its status and the digest that pins it: the manifest digest
/// of a canonical graph, the snapshot digest of a registered one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphSource {
    pub name: String,
    pub namespace: GraphNamespace,
    pub status: SourceStatus,
    pub digest: Option<String>,
}

impl EvidenceSources {
    /// Every graph of the pack: framework, application and work, then each registered graph.
    /// Code that reports per graph iterates this list, so a registered graph needs no new field.
    #[must_use]
    pub fn graphs(&self) -> Vec<GraphSource> {
        let mut graphs = vec![
            GraphSource {
                name: GraphNamespace::Framework.as_str().to_owned(),
                namespace: GraphNamespace::Framework,
                status: self.framework.status,
                digest: self.framework.manifest_sha256.clone(),
            },
            GraphSource {
                name: GraphNamespace::Application.as_str().to_owned(),
                namespace: GraphNamespace::Application,
                status: self.application.status,
                digest: self.application.manifest_sha256.clone(),
            },
            GraphSource {
                name: GraphNamespace::Work.as_str().to_owned(),
                namespace: GraphNamespace::Work,
                status: self.work.status,
                digest: self.work.manifest_sha256.clone(),
            },
        ];
        graphs.extend(self.registered.iter().map(|graph| GraphSource {
            name: graph.name.clone(),
            namespace: GraphNamespace::Registered,
            status: graph.status,
            digest: graph.snapshot_sha256.clone(),
        }));
        graphs
    }

    /// The status of the graph named `name`, when the pack has that graph.
    #[must_use]
    pub fn status_of(&self, name: &str) -> Option<SourceStatus> {
        self.graphs()
            .into_iter()
            .find(|graph| graph.name == name)
            .map(|graph| graph.status)
    }
}

/// Versioned context budget accounting. `provider_tokens` is recorded separately from estimates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceBudget {
    pub max_context_tokens: usize,
    pub estimated_tokens: usize,
    pub estimator: String,
    pub provider_tokens: Option<usize>,
}

/// Immutable provenance pointer for an evidence item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceSourceRef {
    pub id: String,
    pub revision: String,
    pub span: String,
    pub sha256: String,
}

/// One cited evidence item admitted into the pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub id: String,
    pub namespace: GraphNamespace,
    pub kind: String,
    pub mandatory: bool,
    pub source: EvidenceSourceRef,
    pub selection_reason: String,
    pub content: String,
}

impl EvidenceItem {
    /// The graph the item came from: its namespace, or for an item of a registered graph the
    /// graph's name, which is the part of its id before the first `:`.
    #[must_use]
    pub fn graph(&self) -> &str {
        match self.namespace {
            GraphNamespace::Registered => self.id.split(':').next().unwrap_or_default(),
            namespace => namespace.as_str(),
        }
    }
}

/// Explicit record of an optional item omitted for budget or policy reasons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceOmission {
    pub id: String,
    pub namespace: GraphNamespace,
    pub reason: String,
    pub estimated_tokens: usize,
    pub referent: String,
}

/// Explicit fail-closed blocker when mandatory evidence is missing, stale, unauthorized, or over budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceBlocker {
    pub code: String,
    pub namespace: GraphNamespace,
    pub status: SourceStatus,
    pub message: String,
    pub referent: Option<String>,
}

/// Immutable, canonical, revision-aware v2 evidence pack shared by Ask, Plan, and Execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidencePack {
    pub schema: String,
    pub mode: EvidenceMode,
    pub scope: EvidenceScope,
    pub sources: EvidenceSources,
    pub budget: EvidenceBudget,
    pub items: Vec<EvidenceItem>,
    pub omissions: Vec<EvidenceOmission>,
    pub blockers: Vec<EvidenceBlocker>,
    pub pack_sha256: String,
}

fn canonicalize_json(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut sorted: BTreeMap<&String, Value> = BTreeMap::new();
            for (k, val) in map {
                sorted.insert(k, canonicalize_json(val));
            }
            let mut out = Map::new();
            for (k, val) in sorted {
                out.insert(k.clone(), val);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

impl EvidencePack {
    /// Serializes the canonical payload excluding `pack_sha256` with deterministic key order.
    pub fn canonical_payload_without_digest(&self) -> Result<String, String> {
        let mut val = serde_json::to_value(self)
            .map_err(|e| format!("EVIDENCE_PACK_SERIALIZE_ERROR: {e}"))?;
        if let Some(obj) = val.as_object_mut() {
            obj.remove("pack_sha256");
        }
        let canonical = canonicalize_json(&val);
        serde_json::to_string(&canonical).map_err(|e| format!("EVIDENCE_PACK_SERIALIZE_ERROR: {e}"))
    }

    /// Computes SHA-256 hex digest over the canonical payload excluding `pack_sha256`.
    pub fn compute_pack_sha256(&self) -> Result<String, String> {
        let payload = self.canonical_payload_without_digest()?;
        let mut hasher = Sha256::new();
        hasher.update(SCHEMA_V2.as_bytes());
        hasher.update(b"\0");
        hasher.update(payload.as_bytes());
        Ok(format!("{:x}", hasher.finalize()))
    }

    /// Sets `schema` to `SCHEMA_V2` and computes `pack_sha256`.
    pub fn freeze(mut self) -> Result<Self, String> {
        self.schema = SCHEMA_V2.to_string();
        self.pack_sha256 = self.compute_pack_sha256()?;
        Ok(self)
    }

    /// Verifies that `schema == SCHEMA_V2` and `pack_sha256` matches the canonical payload.
    pub fn verify_digest(&self) -> Result<bool, String> {
        if self.schema != SCHEMA_V2 {
            return Ok(false);
        }
        Ok(self.pack_sha256 == self.compute_pack_sha256()?)
    }

    /// Serializes the frozen pack to canonical JSON with deterministic key order.
    pub fn to_canonical_json(&self) -> Result<String, String> {
        let val = serde_json::to_value(self)
            .map_err(|e| format!("EVIDENCE_PACK_SERIALIZE_ERROR: {e}"))?;
        serde_json::to_string(&canonicalize_json(&val))
            .map_err(|e| format!("EVIDENCE_PACK_SERIALIZE_ERROR: {e}"))
    }

    /// Projects a v2 evidence pack into the legacy `ContextPack` v1 compatibility DTO without
    /// altering the v1 wire schema.
    pub fn to_context_pack_v1(&self) -> Result<ContextPack, String> {
        let status = if !self.blockers.is_empty() {
            "unavailable"
        } else if self.items.is_empty() {
            "empty"
        } else {
            "advisory"
        };
        let reason = if let Some(b) = self.blockers.first() {
            b.message.clone()
        } else if self.items.is_empty() {
            "no evidence items selected".to_string()
        } else {
            format!(
                "projected {} evidence items from {} ({})",
                self.items.len(),
                SCHEMA_V2,
                self.pack_sha256
            )
        };
        let query = json!({
            "workspace_id": self.scope.workspace_id,
            "base_revision": self.scope.base_revision,
            "task_id": self.scope.task_id,
            "policy_version": self.scope.policy_version,
            "pack_sha256": self.pack_sha256,
        });
        let items = self
            .items
            .iter()
            .map(|item| {
                json!({
                    "concept": item.id,
                    "matched": true,
                    "truncated": false,
                    "selection_reason": item.selection_reason,
                    "nodes": [{
                        "id": item.id,
                        "namespace": item.namespace.as_str(),
                        "kind": item.kind,
                        "content": item.content,
                    }],
                    "edges": [],
                    "sources": [{
                        "id": item.source.id,
                        "revision": item.source.revision,
                        "span": item.source.span,
                        "sha256": item.source.sha256,
                    }],
                })
            })
            .collect();
        ContextPack::new(
            status,
            self.sources.framework.package_version.as_deref(),
            query,
            items,
            &reason,
        )
    }
}
