//! Three independently versioned, authorized graph namespaces (`framework`, `application`, `work`),
//! the `registered` namespace that holds every further graph a workspace registers, and
//! content-addressed source manifests for `.molly/knowledge.sqlite` (MME-9513 / MME-9525).

use std::path::Path;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The evidence graph namespaces: the three canonical graphs, and `registered` for every
/// further graph that a workspace registers in the store (see `crate::registered_graph`).
/// An item of a registered graph names its graph in the first part of its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphNamespace {
    Framework,
    Application,
    Work,
    Registered,
}

impl GraphNamespace {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Framework => "framework",
            Self::Application => "application",
            Self::Work => "work",
            Self::Registered => "registered",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "framework" => Ok(Self::Framework),
            "application" => Ok(Self::Application),
            "work" => Ok(Self::Work),
            "registered" => Ok(Self::Registered),
            other => Err(format!(
                "KNOWLEDGE_NAMESPACE_INVALID: Unknown graph namespace '{other}'."
            )),
        }
    }
}

/// Machine-readable availability/health status for a source or retrieval outcome.
/// Distinct from verifier verdicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceStatus {
    Available,
    Missing,
    Stale,
    Invalid,
    Unauthorized,
    Unsupported,
    NotApplicable,
    OverBudget,
}

impl SourceStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Missing => "missing",
            Self::Stale => "stale",
            Self::Invalid => "invalid",
            Self::Unauthorized => "unauthorized",
            Self::Unsupported => "unsupported",
            Self::NotApplicable => "not_applicable",
            Self::OverBudget => "over_budget",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "available" => Ok(Self::Available),
            "missing" => Ok(Self::Missing),
            "stale" => Ok(Self::Stale),
            "invalid" => Ok(Self::Invalid),
            "unauthorized" => Ok(Self::Unauthorized),
            "unsupported" => Ok(Self::Unsupported),
            "not_applicable" => Ok(Self::NotApplicable),
            "over_budget" => Ok(Self::OverBudget),
            other => Err(format!(
                "KNOWLEDGE_STATUS_INVALID: Unknown source status '{other}'."
            )),
        }
    }
}

/// Explicit compatibility verdict between installed package version and documented docs release.
/// Never silently substitutes newer or stale docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionCompatibility {
    Supported,
    Incompatible,
    Unknown,
    MissingDocs,
}

impl VersionCompatibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Incompatible => "incompatible",
            Self::Unknown => "unknown",
            Self::MissingDocs => "missing_docs",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "supported" => Ok(Self::Supported),
            "incompatible" => Ok(Self::Incompatible),
            "unknown" => Ok(Self::Unknown),
            "missing_docs" => Ok(Self::MissingDocs),
            other => Err(format!(
                "KNOWLEDGE_COMPATIBILITY_INVALID: Unknown compatibility '{other}'."
            )),
        }
    }
}

/// Workspace-scoped SQLite `namespace` string for graph rows in all three namespaces
/// (`framework`, `application`, `work`), ensuring same-named symbols, docs, and issues in two
/// separate projects/workspaces never collide or overwrite each other in a shared store.
///
/// A registered graph keeps its rows under its own name, `<name>:<workspace_id>`
/// (`crate::registered_graph::registered_namespace`). For `Registered` this returns
/// `registered:<workspace_id>`, which names no rows.
pub fn scoped_namespace(workspace_id: &str, namespace: GraphNamespace) -> String {
    match namespace {
        GraphNamespace::Framework => format!("framework:{workspace_id}"),
        GraphNamespace::Application => format!("application:{workspace_id}"),
        GraphNamespace::Work => format!("work:{workspace_id}"),
        GraphNamespace::Registered => format!("registered:{workspace_id}"),
    }
}

/// The workspace id of a workspace directory: `given` when it is not blank, else the name of the
/// directory, else `workspace`. `molly-core knowledge`, the dashboard and `molly-core run` all
/// derive it this way, so a run finds the graphs that the knowledge commands indexed.
#[must_use]
pub fn workspace_id_of(workspace_dir: &Path, given: &str) -> String {
    let given = given.trim();
    if !given.is_empty() {
        return given.to_owned();
    }
    workspace_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("workspace")
        .to_owned()
}

/// Content-addressed, independently versioned manifest for one namespace snapshot.
///
/// Each manifest value is pinned by its canonical `manifest_sha256`. The store keeps one row per
/// `(workspace_id, namespace, scope_version)`, so publishing again for the same key replaces the
/// latest pointer for that scope instead of keeping a manifest history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceManifest {
    pub workspace_id: String,
    pub namespace: GraphNamespace,
    /// The `version` key used inside `sources`/`nodes`/`edges` (e.g. `laravel/framework@12.4.1`,
    /// frozen commit SHA, or work snapshot id).
    pub scope_version: String,
    /// Source revision (git commit SHA, docs commit/tag, or provider watermark).
    pub revision: String,
    pub lock_hash: Option<String>,
    pub package_name: Option<String>,
    pub package_version: Option<String>,
    pub docs_revision: Option<String>,
    pub compatibility: VersionCompatibility,
    pub observed_at: String,
    pub watermark: Option<String>,
    pub status: SourceStatus,
    pub snapshot_sha256: String,
    pub manifest_sha256: String,
    pub metadata: Value,
}

fn canonicalize(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut sorted: BTreeMap<&String, Value> = BTreeMap::new();
            for (k, val) in map {
                sorted.insert(k, canonicalize(val));
            }
            let mut out = Map::new();
            for (k, val) in sorted {
                out.insert(k.clone(), val);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
}

impl SourceManifest {
    /// Computes the deterministic SHA-256 hex digest of this manifest excluding `manifest_sha256`.
    pub fn compute_digest(&self) -> String {
        let mut map = Map::new();
        map.insert(
            "compatibility".to_string(),
            Value::String(self.compatibility.as_str().to_string()),
        );
        map.insert(
            "docs_revision".to_string(),
            self.docs_revision
                .as_ref()
                .map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "lock_hash".to_string(),
            self.lock_hash
                .as_ref()
                .map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("metadata".to_string(), canonicalize(&self.metadata));
        map.insert(
            "namespace".to_string(),
            Value::String(self.namespace.as_str().to_string()),
        );
        map.insert(
            "observed_at".to_string(),
            Value::String(self.observed_at.clone()),
        );
        map.insert(
            "package_name".to_string(),
            self.package_name
                .as_ref()
                .map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "package_version".to_string(),
            self.package_version
                .as_ref()
                .map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert("revision".to_string(), Value::String(self.revision.clone()));
        map.insert(
            "scope_version".to_string(),
            Value::String(self.scope_version.clone()),
        );
        map.insert(
            "snapshot_sha256".to_string(),
            Value::String(self.snapshot_sha256.clone()),
        );
        map.insert(
            "status".to_string(),
            Value::String(self.status.as_str().to_string()),
        );
        map.insert(
            "watermark".to_string(),
            self.watermark
                .as_ref()
                .map_or(Value::Null, |s| Value::String(s.clone())),
        );
        map.insert(
            "workspace_id".to_string(),
            Value::String(self.workspace_id.clone()),
        );

        let bytes = serde_json::to_vec(&Value::Object(map))
            .expect("canonical manifest serialization cannot fail");
        let mut hasher = Sha256::new();
        hasher.update(b"molly.source_manifest.v1\0");
        hasher.update(&bytes);
        format!("{:x}", hasher.finalize())
    }

    /// Finalizes `manifest_sha256` from the manifest's canonical fields.
    pub fn with_computed_digest(mut self) -> Self {
        self.manifest_sha256 = self.compute_digest();
        self
    }

    /// Verifies that `manifest_sha256` matches the canonical content.
    pub fn verify_digest(&self) -> bool {
        self.manifest_sha256 == self.compute_digest()
    }
}
