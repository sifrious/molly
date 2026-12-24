//! Standalone Rust work/TODO graph & verification receipt indexing and retrieval
//! under `GraphNamespace::Work` (`work:<workspace_id>`) (MME-9513 Slice B / MME-9525).
//!
//! Models local work items / TODOs / tasks, decisions, parent-child and blocker/dependency
//! edges, and independent verification receipts with zero hosted Burdgen/Logres/Linear
//! runtime dependency. External tracker keys (e.g. Linear `MME-9513`) are stored as
//! optional metadata references while canonical identity stays scoped per workspace.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::evidence::{EvidenceItem, EvidenceSourceRef, WorkSourceState};
use crate::graph_snapshot::GraphSnapshot;
use crate::namespaces::{
    GraphNamespace, SourceManifest, SourceStatus, VersionCompatibility, scoped_namespace,
};
use crate::record_ids::{node_id, source_id};
use crate::store::{KnowledgeStore, StoreError};

/// Observed status of a work item at snapshot capture time (observation, not proof).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkItemStatus {
    Blocked,
    InProgress,
    InReview,
    Todo,
    Backlog,
    Done,
    Canceled,
}

impl WorkItemStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::InProgress => "in_progress",
            Self::InReview => "in_review",
            Self::Todo => "todo",
            Self::Backlog => "backlog",
            Self::Done => "done",
            Self::Canceled => "canceled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "blocked" => Some(Self::Blocked),
            "in_progress" => Some(Self::InProgress),
            "in_review" => Some(Self::InReview),
            "todo" => Some(Self::Todo),
            "backlog" => Some(Self::Backlog),
            "done" => Some(Self::Done),
            "canceled" => Some(Self::Canceled),
            _ => None,
        }
    }

    const fn urgency_rank(self) -> u8 {
        match self {
            Self::Blocked => 0,
            Self::InProgress => 1,
            Self::InReview => 2,
            Self::Todo => 3,
            Self::Backlog => 4,
            Self::Done => 5,
            Self::Canceled => 6,
        }
    }
}

/// Independent verification verdict recorded on a verification receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationVerdict {
    Pass,
    Fail,
    ReviewRequired,
    NotRun,
    Error,
}

impl VerificationVerdict {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::ReviewRequired => "review_required",
            Self::NotRun => "not_run",
            Self::Error => "error",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pass" => Some(Self::Pass),
            "fail" => Some(Self::Fail),
            "review_required" => Some(Self::ReviewRequired),
            "not_run" => Some(Self::NotRun),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// One local work item / TODO / task captured in a work graph snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkItem {
    /// Stable canonical identifier (e.g. local task ID or provider UUID).
    pub id: String,
    /// Origin provider label (e.g. `"local"`, `"linear"`, `"burdgen"`).
    pub provider: String,
    /// Optional human-readable external reference (e.g. `"MME-9513"`).
    pub external_ref: Option<String>,
    pub title: String,
    pub summary: String,
    pub status: WorkItemStatus,
    /// Lower numbers rank higher (e.g. 1 = urgent, 4 = low).
    pub priority: Option<u8>,
    /// Optional parent work item ID (`child_of` edge).
    pub parent_id: Option<String>,
    /// Work item IDs blocking this item (`blocked_by` edges).
    pub blocked_by: Vec<String>,
    /// Work item IDs this item depends on (`depends_on` edges).
    pub depends_on: Vec<String>,
    /// Explicit acceptance criteria captured with the task.
    pub acceptance_criteria: Vec<String>,
    /// Documented application/framework symbols linked to this task.
    pub affected_symbols: Vec<String>,
    /// Protected test paths or identifiers linked to this task.
    pub protected_tests: Vec<String>,
    pub updated_at: String,
    /// Local path or projection URI where this record was captured.
    pub source_location: String,
}

/// A recorded engineering/product decision associated with a workspace or specific work items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkDecision {
    pub id: String,
    pub title: String,
    pub rationale: String,
    pub work_item_ids: Vec<String>,
    pub decided_at: String,
    pub source_location: String,
}

/// One individual check outcome inside a verification receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckOutcome {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

/// An independent verification receipt from a local Molly run/attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationReceipt {
    pub receipt_id: String,
    pub work_item_id: String,
    pub run_id: String,
    pub attempt: u32,
    pub verdict: VerificationVerdict,
    pub commit_sha: String,
    pub recorded_at: String,
    pub artifact_digest: String,
    pub checks: Vec<CheckOutcome>,
    pub source_location: String,
}

/// Complete standalone input for publishing one atomic work/TODO graph snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkSnapshotInput {
    /// Scope version key inside `work:<workspace_id>` (e.g. `"current"` or a snapshot cut ID).
    pub scope_version: String,
    /// Source revision / journal cut / local export revision string.
    pub revision: String,
    /// Timestamp when this snapshot was observed.
    pub observed_at: String,
    /// Optional provider observation watermark.
    pub watermark: Option<String>,
    pub work_items: Vec<WorkItem>,
    pub decisions: Vec<WorkDecision>,
    pub receipts: Vec<VerificationReceipt>,
}

/// Query parameters for deterministic, bounded retrieval from `work:<workspace_id>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkQuery {
    pub scope_version: String,
    /// When set, retrieval fails closed with `SourceStatus::Stale` if `manifest.revision` differs.
    pub expected_revision: Option<String>,
    /// When set, retrieval fails closed with `SourceStatus::Stale` if `manifest.watermark` differs.
    pub expected_watermark: Option<String>,
    /// Optional work item ID or `external_ref` (e.g. `"MME-9513"`) to anchor retrieval.
    pub work_item_id: Option<String>,
    /// Optional status filter applied to work items (empty means all statuses).
    pub statuses: Vec<WorkItemStatus>,
    /// Include transitive `blocked_by` and `depends_on` prerequisites for matched work items.
    pub include_blocker_chain: bool,
    /// Include decisions linked to matched items (or all decisions when no item filter is set).
    pub include_decisions: bool,
    /// Include verification receipts linked to matched items (or all receipts when no item filter is set).
    pub include_receipts: bool,
    /// Optional case-insensitive keyword filter.
    pub keyword: Option<String>,
    /// Maximum number of evidence items returned (must be >= 1).
    pub limit: usize,
}

impl WorkQuery {
    /// Creates a default bounded query for `scope_version` with limit 20, including
    /// blocker chains, decisions, and verification receipts.
    pub fn for_scope(scope_version: impl Into<String>) -> Self {
        Self {
            scope_version: scope_version.into(),
            expected_revision: None,
            expected_watermark: None,
            work_item_id: None,
            statuses: Vec::new(),
            include_blocker_chain: true,
            include_decisions: true,
            include_receipts: true,
            keyword: None,
            limit: 20,
        }
    }
}

/// One cited work-graph evidence item (work item, decision, or verification receipt).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkEvidence {
    pub node_id: String,
    pub workspace_id: String,
    /// `"work_item"`, `"work_decision"`, or `"verification_receipt"`.
    pub kind: String,
    pub item_key: String,
    pub external_ref: Option<String>,
    pub title: String,
    pub status_or_verdict: String,
    pub revision: String,
    pub source_location: String,
    pub content: String,
    pub content_sha256: String,
    pub source_id: String,
    pub selection_reason: String,
}

impl WorkEvidence {
    /// Converts into a canonical v2 `EvidenceItem` compatible with `molly.evidence_pack.v2`.
    pub fn to_evidence_item(
        &self,
        selection_reason: Option<&str>,
        mandatory: bool,
    ) -> EvidenceItem {
        EvidenceItem {
            id: format!("work:{}:{}:{}", self.workspace_id, self.kind, self.item_key),
            namespace: GraphNamespace::Work,
            kind: self.kind.clone(),
            mandatory,
            source: EvidenceSourceRef {
                id: self.source_id.clone(),
                revision: self.revision.clone(),
                span: self.source_location.clone(),
                sha256: self.content_sha256.clone(),
            },
            selection_reason: selection_reason
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| self.selection_reason.clone()),
            content: self.content.clone(),
        }
    }
}

/// Result of retrieving work/TODO and verification-receipt evidence from `KnowledgeStore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkRetrievalResult {
    pub status: SourceStatus,
    pub workspace_id: String,
    pub scope_version: String,
    pub revision: Option<String>,
    pub observed_at: Option<String>,
    pub watermark: Option<String>,
    pub manifest_sha256: Option<String>,
    pub items: Vec<WorkEvidence>,
    /// Transitive prerequisite/blocker IDs discovered for the queried work item(s), in BFS order.
    pub blocker_chain: Vec<String>,
    /// Any dependency cycles detected in `blocked_by`/`depends_on` edges.
    pub dependency_cycles: Vec<Vec<String>>,
    /// Referenced prerequisite IDs that do not exist as work items in this snapshot.
    pub unknown_prerequisites: Vec<String>,
    pub truncated: bool,
    pub reason: String,
}

impl WorkRetrievalResult {
    /// Projects this retrieval result into the `WorkSourceState` carried on `EvidencePack`.
    pub fn to_source_state(&self) -> WorkSourceState {
        WorkSourceState {
            status: self.status,
            manifest_sha256: self.manifest_sha256.clone(),
            observed_at: self.observed_at.clone(),
            watermark: self.watermark.clone(),
        }
    }

    /// Converts all retrieved `WorkEvidence` items into v2 `EvidenceItem`s.
    pub fn to_evidence_items(&self, mandatory: bool) -> Vec<EvidenceItem> {
        self.items
            .iter()
            .map(|item| item.to_evidence_item(None, mandatory))
            .collect()
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn format_work_item_content(item: &WorkItem) -> String {
    let mut lines = Vec::new();
    lines.push(format!("work_item: {}", item.id));
    lines.push(format!("provider: {}", item.provider));
    if let Some(ext) = &item.external_ref {
        lines.push(format!("external_ref: {ext}"));
    }
    lines.push(format!("title: {}", item.title));
    lines.push(format!("status: {}", item.status.as_str()));
    if let Some(p) = item.priority {
        lines.push(format!("priority: {p}"));
    }
    if let Some(parent) = &item.parent_id {
        lines.push(format!("parent_id: {parent}"));
    }
    if !item.blocked_by.is_empty() {
        let mut sorted = item.blocked_by.clone();
        sorted.sort();
        sorted.dedup();
        lines.push(format!("blocked_by: {}", sorted.join(", ")));
    }
    if !item.depends_on.is_empty() {
        let mut sorted = item.depends_on.clone();
        sorted.sort();
        sorted.dedup();
        lines.push(format!("depends_on: {}", sorted.join(", ")));
    }
    if !item.acceptance_criteria.is_empty() {
        lines.push("acceptance_criteria:".to_string());
        for c in &item.acceptance_criteria {
            lines.push(format!("  - {c}"));
        }
    }
    if !item.affected_symbols.is_empty() {
        let mut sorted = item.affected_symbols.clone();
        sorted.sort();
        sorted.dedup();
        lines.push(format!("affected_symbols: {}", sorted.join(", ")));
    }
    if !item.protected_tests.is_empty() {
        let mut sorted = item.protected_tests.clone();
        sorted.sort();
        sorted.dedup();
        lines.push(format!("protected_tests: {}", sorted.join(", ")));
    }
    lines.push(format!("updated_at: {}", item.updated_at));
    if !item.summary.is_empty() {
        lines.push(format!("summary: {}", item.summary));
    }
    lines.join("\n")
}

fn format_decision_content(decision: &WorkDecision) -> String {
    let mut lines = Vec::new();
    lines.push(format!("work_decision: {}", decision.id));
    lines.push(format!("title: {}", decision.title));
    lines.push(format!("decided_at: {}", decision.decided_at));
    if !decision.work_item_ids.is_empty() {
        let mut sorted = decision.work_item_ids.clone();
        sorted.sort();
        sorted.dedup();
        lines.push(format!("work_item_ids: {}", sorted.join(", ")));
    }
    lines.push(format!("rationale: {}", decision.rationale));
    lines.join("\n")
}

fn format_receipt_content(receipt: &VerificationReceipt) -> String {
    let mut lines = Vec::new();
    lines.push(format!("verification_receipt: {}", receipt.receipt_id));
    lines.push(format!("work_item_id: {}", receipt.work_item_id));
    lines.push(format!("run_id: {}", receipt.run_id));
    lines.push(format!("attempt: {}", receipt.attempt));
    lines.push(format!("verdict: {}", receipt.verdict.as_str()));
    lines.push(format!("commit_sha: {}", receipt.commit_sha));
    lines.push(format!("recorded_at: {}", receipt.recorded_at));
    lines.push(format!("artifact_digest: {}", receipt.artifact_digest));
    if !receipt.checks.is_empty() {
        lines.push("checks:".to_string());
        for check in &receipt.checks {
            let outcome = if check.passed { "PASS" } else { "FAIL" };
            if check.detail.is_empty() {
                lines.push(format!("  - {} [{}]", check.name, outcome));
            } else {
                lines.push(format!(
                    "  - {} [{}]: {}",
                    check.name, outcome, check.detail
                ));
            }
        }
    }
    lines.join("\n")
}

/// Detects canonical dependency cycles in `adj` (directed edges `item -> prerequisite`).
fn detect_cycles(adj: &BTreeMap<String, BTreeSet<String>>) -> Vec<Vec<String>> {
    let mut cycles: BTreeSet<Vec<String>> = BTreeSet::new();
    let mut global_visited: BTreeSet<String> = BTreeSet::new();

    for start in adj.keys() {
        if global_visited.contains(start) {
            continue;
        }
        let mut stack: Vec<String> = Vec::new();
        let mut on_stack: BTreeMap<String, usize> = BTreeMap::new();
        dfs_cycles(
            start,
            adj,
            &mut global_visited,
            &mut stack,
            &mut on_stack,
            &mut cycles,
        );
    }

    cycles.into_iter().collect()
}

fn dfs_cycles(
    node: &str,
    adj: &BTreeMap<String, BTreeSet<String>>,
    global_visited: &mut BTreeSet<String>,
    stack: &mut Vec<String>,
    on_stack: &mut BTreeMap<String, usize>,
    cycles: &mut BTreeSet<Vec<String>>,
) {
    let idx = stack.len();
    stack.push(node.to_string());
    on_stack.insert(node.to_string(), idx);

    if let Some(neighbors) = adj.get(node) {
        for next in neighbors {
            if let Some(&cycle_start) = on_stack.get(next) {
                let mut cycle: Vec<String> = stack[cycle_start..].to_vec();
                // Rotate so lexicographically smallest node starts the canonical cycle.
                if let Some((min_pos, _)) =
                    cycle.iter().enumerate().min_by(|(_, a), (_, b)| a.cmp(b))
                {
                    cycle.rotate_left(min_pos);
                }
                cycles.insert(cycle);
            } else if !global_visited.contains(next) && adj.contains_key(next) {
                dfs_cycles(next, adj, global_visited, stack, on_stack, cycles);
            }
        }
    }

    stack.pop();
    on_stack.remove(node);
    global_visited.insert(node.to_string());
}

/// Indexes a standalone local work/TODO graph and verification receipts atomically into
/// `KnowledgeStore` under `work:<workspace_id>`.
pub fn index_work_graph(
    store: &mut KnowledgeStore,
    workspace_id: &str,
    input: &WorkSnapshotInput,
) -> Result<SourceManifest, StoreError> {
    if workspace_id.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_SCOPE_INVALID: Work graph indexing requires a workspace id.".to_string(),
        ));
    }
    if input.scope_version.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_SCOPE_INVALID: Work graph indexing requires a scope_version.".to_string(),
        ));
    }
    if input.revision.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_SCOPE_INVALID: Work graph indexing requires a revision.".to_string(),
        ));
    }
    if input.observed_at.trim().is_empty() {
        return Err(StoreError::from(
            "KNOWLEDGE_SCOPE_INVALID: Work graph indexing requires an observed_at timestamp."
                .to_string(),
        ));
    }

    let ns_owned = scoped_namespace(workspace_id, GraphNamespace::Work);
    let ns = ns_owned.as_str();
    let scope_version = input.scope_version.as_str();

    // Sort inputs deterministically and reject duplicate IDs cleanly.
    let mut sorted_items: Vec<&WorkItem> = input.work_items.iter().collect();
    sorted_items.sort_by(|a, b| a.id.cmp(&b.id));
    let mut seen_item_ids: BTreeSet<String> = BTreeSet::new();
    for item in &sorted_items {
        if item.id.trim().is_empty() {
            return Err(StoreError::from(
                "WORK_ITEM_INVALID: Work item id cannot be empty.".to_string(),
            ));
        }
        if !seen_item_ids.insert(item.id.clone()) {
            return Err(StoreError::from(format!(
                "WORK_ITEM_DUPLICATE: Duplicate work item id '{}'.",
                item.id
            )));
        }
    }

    let mut sorted_decisions: Vec<&WorkDecision> = input.decisions.iter().collect();
    sorted_decisions.sort_by(|a, b| a.id.cmp(&b.id));
    let mut seen_decision_ids: BTreeSet<String> = BTreeSet::new();
    for d in &sorted_decisions {
        if d.id.trim().is_empty() {
            return Err(StoreError::from(
                "WORK_DECISION_INVALID: Work decision id cannot be empty.".to_string(),
            ));
        }
        if !seen_decision_ids.insert(d.id.clone()) {
            return Err(StoreError::from(format!(
                "WORK_DECISION_DUPLICATE: Duplicate work decision id '{}'.",
                d.id
            )));
        }
    }

    let mut sorted_receipts: Vec<&VerificationReceipt> = input.receipts.iter().collect();
    sorted_receipts.sort_by(|a, b| a.receipt_id.cmp(&b.receipt_id));
    let mut seen_receipt_ids: BTreeSet<String> = BTreeSet::new();
    for r in &sorted_receipts {
        if r.receipt_id.trim().is_empty() {
            return Err(StoreError::from(
                "WORK_RECEIPT_INVALID: Verification receipt id cannot be empty.".to_string(),
            ));
        }
        if !seen_receipt_ids.insert(r.receipt_id.clone()) {
            return Err(StoreError::from(format!(
                "WORK_RECEIPT_DUPLICATE: Duplicate verification receipt id '{}'.",
                r.receipt_id
            )));
        }
    }

    let mut sources: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut edges: Vec<Value> = Vec::new();
    let mut edge_keys: BTreeSet<(String, String, String)> = BTreeSet::new();

    // Root work snapshot source & node so even an empty work cut is distinguishable from Missing.
    let root_src_key = format!("work_snapshot:{scope_version}");
    let root_src_id = source_id(ns, scope_version, "work_snapshot", &root_src_key);
    let root_digest = sha256_hex(
        format!(
            "{workspace_id}\0{scope_version}\0{}\0{}\0{}",
            input.revision,
            input.observed_at,
            input.watermark.as_deref().unwrap_or("")
        )
        .as_bytes(),
    );
    sources.push(json!({
        "namespace": ns,
        "version": scope_version,
        "type": "work_snapshot",
        "key": root_src_key,
        "title": format!("Work Snapshot {scope_version}"),
        "location": format!("work://{workspace_id}/{scope_version}"),
        "revision": input.revision,
        "digest": root_digest,
        "metadata": {
            "workspace_id": workspace_id,
            "observed_at": input.observed_at,
            "watermark": input.watermark,
        },
    }));

    let root_node_id = node_id(ns, scope_version, "work_snapshot", scope_version);
    nodes.push(json!({
        "namespace": ns,
        "version": scope_version,
        "type": "work_snapshot",
        "key": scope_version,
        "label": format!("Work Snapshot {scope_version}"),
        "source_ids": [root_src_id],
        "metadata": {
            "workspace_id": workspace_id,
            "revision": input.revision,
            "observed_at": input.observed_at,
            "watermark": input.watermark,
        },
    }));

    // Track work item node IDs and adjacency for cycle / unknown prerequisite analysis.
    let mut item_node_ids: BTreeMap<String, String> = BTreeMap::new();
    let mut item_src_ids: BTreeMap<String, String> = BTreeMap::new();
    let mut dep_adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unknown_prereqs: BTreeSet<String> = BTreeSet::new();

    for item in &sorted_items {
        let content = format_work_item_content(item);
        let content_sha256 = sha256_hex(content.as_bytes());
        let src_id = source_id(ns, scope_version, "work_item", &item.id);
        sources.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "work_item",
            "key": item.id,
            "title": item.title,
            "location": item.source_location,
            "revision": input.revision,
            "digest": content_sha256,
            "metadata": {
                "provider": item.provider,
                "external_ref": item.external_ref,
                "updated_at": item.updated_at,
            },
        }));

        let n_id = node_id(ns, scope_version, "work_item", &item.id);
        let mut sorted_blocked_by = item.blocked_by.clone();
        sorted_blocked_by.sort();
        sorted_blocked_by.dedup();
        let mut sorted_depends_on = item.depends_on.clone();
        sorted_depends_on.sort();
        sorted_depends_on.dedup();

        nodes.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "work_item",
            "key": item.id,
            "label": item.title,
            "source_ids": [src_id],
            "metadata": {
                "workspace_id": workspace_id,
                "provider": item.provider,
                "external_ref": item.external_ref,
                "status": item.status.as_str(),
                "priority": item.priority,
                "parent_id": item.parent_id,
                "blocked_by": sorted_blocked_by,
                "depends_on": sorted_depends_on,
                "acceptance_criteria": item.acceptance_criteria,
                "affected_symbols": item.affected_symbols,
                "protected_tests": item.protected_tests,
                "updated_at": item.updated_at,
                "source_location": item.source_location,
                "revision": input.revision,
                "content": content,
                "content_sha256": content_sha256,
                "source_id": src_id,
            },
        }));

        item_node_ids.insert(item.id.clone(), n_id);
        item_src_ids.insert(item.id.clone(), src_id);
        dep_adj.entry(item.id.clone()).or_default();
    }

    // Create explicit unknown_prerequisite nodes for any referenced blocker/dependency/parent not in snapshot.
    for item in &sorted_items {
        if let Some(parent) = &item.parent_id
            && !item_node_ids.contains_key(parent)
        {
            unknown_prereqs.insert(parent.clone());
        }
        for dep in item.blocked_by.iter().chain(item.depends_on.iter()) {
            if !item_node_ids.contains_key(dep) {
                unknown_prereqs.insert(dep.clone());
            }
        }
    }

    let mut unknown_node_ids: BTreeMap<String, String> = BTreeMap::new();
    for unknown_id in &unknown_prereqs {
        let u_node_id = node_id(ns, scope_version, "unknown_prerequisite", unknown_id);
        nodes.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "unknown_prerequisite",
            "key": unknown_id,
            "label": format!("Unknown prerequisite {unknown_id}"),
            "source_ids": [root_src_id],
            "metadata": {
                "workspace_id": workspace_id,
                "status": "unknown",
            },
        }));
        unknown_node_ids.insert(unknown_id.clone(), u_node_id);
    }

    let mut push_edge = |relation: &str, from: &str, to: &str, src_ids: Vec<String>| {
        if edge_keys.insert((relation.to_string(), from.to_string(), to.to_string())) {
            edges.push(json!({
                "namespace": ns,
                "version": scope_version,
                "relation": relation,
                "from": from,
                "to": to,
                "source_ids": src_ids,
                "metadata": {},
            }));
        }
    };

    // Emit work item structural & dependency edges.
    for item in &sorted_items {
        let from_id = &item_node_ids[&item.id];
        let src_id = &item_src_ids[&item.id];
        push_edge(
            "contains_work_item",
            &root_node_id,
            from_id,
            vec![root_src_id.clone(), src_id.clone()],
        );

        if let Some(parent) = &item.parent_id {
            if let Some(parent_node) = item_node_ids.get(parent) {
                push_edge("child_of", from_id, parent_node, vec![src_id.clone()]);
            } else if let Some(u_node) = unknown_node_ids.get(parent) {
                push_edge("child_of", from_id, u_node, vec![src_id.clone()]);
            }
        }

        let mut blocked = item.blocked_by.clone();
        blocked.sort();
        blocked.dedup();
        for blocker in blocked {
            dep_adj
                .entry(item.id.clone())
                .or_default()
                .insert(blocker.clone());
            if let Some(target_node) = item_node_ids.get(&blocker) {
                push_edge("blocked_by", from_id, target_node, vec![src_id.clone()]);
            } else if let Some(u_node) = unknown_node_ids.get(&blocker) {
                push_edge("blocked_by", from_id, u_node, vec![src_id.clone()]);
            }
        }

        let mut deps = item.depends_on.clone();
        deps.sort();
        deps.dedup();
        for dep in deps {
            dep_adj
                .entry(item.id.clone())
                .or_default()
                .insert(dep.clone());
            if let Some(target_node) = item_node_ids.get(&dep) {
                push_edge("depends_on", from_id, target_node, vec![src_id.clone()]);
            } else if let Some(u_node) = unknown_node_ids.get(&dep) {
                push_edge("depends_on", from_id, u_node, vec![src_id.clone()]);
            }
        }
    }

    // Ingest decisions and link to work items.
    for decision in &sorted_decisions {
        let content = format_decision_content(decision);
        let content_sha256 = sha256_hex(content.as_bytes());
        let src_id = source_id(ns, scope_version, "work_decision", &decision.id);
        sources.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "work_decision",
            "key": decision.id,
            "title": decision.title,
            "location": decision.source_location,
            "revision": input.revision,
            "digest": content_sha256,
            "metadata": {
                "decided_at": decision.decided_at,
            },
        }));

        let d_node_id = node_id(ns, scope_version, "work_decision", &decision.id);
        let mut linked_items = decision.work_item_ids.clone();
        linked_items.sort();
        linked_items.dedup();
        nodes.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "work_decision",
            "key": decision.id,
            "label": decision.title,
            "source_ids": [src_id],
            "metadata": {
                "workspace_id": workspace_id,
                "work_item_ids": linked_items,
                "decided_at": decision.decided_at,
                "source_location": decision.source_location,
                "revision": input.revision,
                "content": content,
                "content_sha256": content_sha256,
                "source_id": src_id,
            },
        }));

        push_edge(
            "contains_decision",
            &root_node_id,
            &d_node_id,
            vec![root_src_id.clone(), src_id.clone()],
        );
        for item_id in &linked_items {
            if let Some(item_node) = item_node_ids.get(item_id) {
                push_edge("decides", &d_node_id, item_node, vec![src_id.clone()]);
            }
        }
    }

    // Ingest verification receipts and link to work items via `verified_by`.
    for receipt in &sorted_receipts {
        let content = format_receipt_content(receipt);
        let content_sha256 = sha256_hex(content.as_bytes());
        let src_id = source_id(
            ns,
            scope_version,
            "verification_receipt",
            &receipt.receipt_id,
        );
        sources.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "verification_receipt",
            "key": receipt.receipt_id,
            "title": format!(
                "Receipt {} ({} attempt #{})",
                receipt.receipt_id,
                receipt.verdict.as_str(),
                receipt.attempt
            ),
            "location": receipt.source_location,
            "revision": receipt.commit_sha,
            "digest": content_sha256,
            "metadata": {
                "work_item_id": receipt.work_item_id,
                "run_id": receipt.run_id,
                "attempt": receipt.attempt,
                "verdict": receipt.verdict.as_str(),
                "commit_sha": receipt.commit_sha,
                "recorded_at": receipt.recorded_at,
                "artifact_digest": receipt.artifact_digest,
            },
        }));

        let r_node_id = node_id(
            ns,
            scope_version,
            "verification_receipt",
            &receipt.receipt_id,
        );
        let checks_json: Vec<Value> = receipt
            .checks
            .iter()
            .map(|c| {
                json!({
                    "name": c.name,
                    "passed": c.passed,
                    "detail": c.detail,
                })
            })
            .collect();
        nodes.push(json!({
            "namespace": ns,
            "version": scope_version,
            "type": "verification_receipt",
            "key": receipt.receipt_id,
            "label": format!(
                "Receipt {} ({})",
                receipt.receipt_id,
                receipt.verdict.as_str()
            ),
            "source_ids": [src_id],
            "metadata": {
                "workspace_id": workspace_id,
                "work_item_id": receipt.work_item_id,
                "run_id": receipt.run_id,
                "attempt": receipt.attempt,
                "verdict": receipt.verdict.as_str(),
                "commit_sha": receipt.commit_sha,
                "recorded_at": receipt.recorded_at,
                "artifact_digest": receipt.artifact_digest,
                "checks": checks_json,
                "source_location": receipt.source_location,
                "revision": receipt.commit_sha,
                "content": content,
                "content_sha256": content_sha256,
                "source_id": src_id,
            },
        }));

        push_edge(
            "contains_receipt",
            &root_node_id,
            &r_node_id,
            vec![root_src_id.clone(), src_id.clone()],
        );
        if let Some(item_node) = item_node_ids.get(&receipt.work_item_id) {
            push_edge("verified_by", item_node, &r_node_id, vec![src_id.clone()]);
        }
    }

    let cycles = detect_cycles(&dep_adj);
    let unknown_list: Vec<String> = unknown_prereqs.into_iter().collect();

    let snapshot = GraphSnapshot::new(ns, scope_version, sources, nodes, edges)?;
    let snapshot_sha256 = snapshot.snapshot_digest();

    let manifest = SourceManifest {
        workspace_id: workspace_id.to_string(),
        namespace: GraphNamespace::Work,
        scope_version: scope_version.to_string(),
        revision: input.revision.clone(),
        lock_hash: None,
        package_name: None,
        package_version: None,
        docs_revision: None,
        compatibility: VersionCompatibility::Supported,
        observed_at: input.observed_at.clone(),
        watermark: input.watermark.clone(),
        status: SourceStatus::Available,
        snapshot_sha256,
        manifest_sha256: String::new(),
        metadata: json!({
            "work_item_count": sorted_items.len(),
            "decision_count": sorted_decisions.len(),
            "receipt_count": sorted_receipts.len(),
            "dependency_cycles": cycles,
            "unknown_prerequisites": unknown_list,
        }),
    }
    .with_computed_digest();

    store.publish_snapshot_with_manifest(&snapshot, &manifest)?;
    Ok(manifest)
}

fn empty_result(
    status: SourceStatus,
    workspace_id: &str,
    scope_version: &str,
    manifest: Option<&SourceManifest>,
    reason: String,
) -> WorkRetrievalResult {
    WorkRetrievalResult {
        status,
        workspace_id: workspace_id.to_string(),
        scope_version: scope_version.to_string(),
        revision: manifest.map(|m| m.revision.clone()),
        observed_at: manifest.map(|m| m.observed_at.clone()),
        watermark: manifest.and_then(|m| m.watermark.clone()),
        manifest_sha256: manifest.map(|m| m.manifest_sha256.clone()),
        items: Vec::new(),
        blocker_chain: Vec::new(),
        dependency_cycles: Vec::new(),
        unknown_prerequisites: Vec::new(),
        truncated: false,
        reason,
    }
}

/// Validates every evidence-bearing node (`work_item`, `work_decision`, `verification_receipt`)
/// in `snapshot` by recomputing `content_sha256` from stored `content`. Fails closed on any
/// missing metadata or digest mismatch.
fn verify_node_contents(snapshot: &GraphSnapshot) -> Result<(), String> {
    for node in &snapshot.nodes {
        let kind = node.get("type").and_then(Value::as_str).unwrap_or_default();
        if !matches!(kind, "work_item" | "work_decision" | "verification_receipt") {
            continue;
        }
        let key = node.get("key").and_then(Value::as_str).unwrap_or_default();
        let Some(meta) = node.get("metadata").and_then(Value::as_object) else {
            return Err(format!("{kind} '{key}' has no metadata object"));
        };
        let Some(content) = meta.get("content").and_then(Value::as_str) else {
            return Err(format!("{kind} '{key}' has no stored content"));
        };
        let stored_sha = meta
            .get("content_sha256")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let actual_sha = sha256_hex(content.as_bytes());
        if stored_sha != actual_sha {
            return Err(format!(
                "{kind} '{key}' content_sha256 '{stored_sha}' does not match recomputed content digest '{actual_sha}'"
            ));
        }
    }
    Ok(())
}

fn node_to_work_evidence(
    node: &Value,
    workspace_id: &str,
    default_revision: &str,
    selection_reason: String,
) -> WorkEvidence {
    let kind = node["type"].as_str().unwrap_or_default().to_string();
    let item_key = node["key"].as_str().unwrap_or_default().to_string();
    let title = node["label"].as_str().unwrap_or_default().to_string();
    let meta = &node["metadata"];
    let status_or_verdict = match kind.as_str() {
        "work_item" => meta["status"].as_str().unwrap_or("unknown").to_string(),
        "verification_receipt" => meta["verdict"].as_str().unwrap_or("unknown").to_string(),
        "work_decision" => "recorded".to_string(),
        _ => "unknown".to_string(),
    };
    WorkEvidence {
        node_id: node["id"].as_str().unwrap_or_default().to_string(),
        workspace_id: workspace_id.to_string(),
        kind,
        item_key,
        external_ref: meta["external_ref"].as_str().map(ToOwned::to_owned),
        title,
        status_or_verdict,
        revision: meta["revision"]
            .as_str()
            .unwrap_or(default_revision)
            .to_string(),
        source_location: meta["source_location"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        content: meta["content"].as_str().unwrap_or_default().to_string(),
        content_sha256: meta["content_sha256"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        source_id: meta["source_id"].as_str().unwrap_or_default().to_string(),
        selection_reason,
    }
}

fn extract_string_array(meta: &Value, field: &str) -> Vec<String> {
    meta.get(field)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn matches_keyword(node: &Value, needle_lower: &str) -> bool {
    let key = node["key"].as_str().unwrap_or_default();
    let label = node["label"].as_str().unwrap_or_default();
    let content = node["metadata"]["content"].as_str().unwrap_or_default();
    let ext = node["metadata"]["external_ref"]
        .as_str()
        .unwrap_or_default();
    key.to_lowercase().contains(needle_lower)
        || label.to_lowercase().contains(needle_lower)
        || content.to_lowercase().contains(needle_lower)
        || ext.to_lowercase().contains(needle_lower)
}

/// Retrieves work/TODO and verification-receipt evidence from `KnowledgeStore` for
/// `work:<workspace_id>`.
///
/// Enforces strict workspace isolation, manifest digest verification, staleness checks
/// against `expected_revision`/`expected_watermark`, live snapshot digest verification,
/// and per-node `content_sha256` recomputation — failing closed to `SourceStatus::Invalid`
/// on any tamper/mismatch and `SourceStatus::Missing` when absent or after `delete_scope`.
///
/// The manifest, snapshot and graph reads run inside `store.with_consistent_read`, so a
/// concurrent publication cannot mix generations within one retrieval.
pub fn retrieve_work_evidence(
    store: &KnowledgeStore,
    workspace_id: &str,
    query: &WorkQuery,
) -> Result<WorkRetrievalResult, StoreError> {
    store.with_consistent_read(|pinned| retrieve_work_evidence_pinned(pinned, workspace_id, query))
}

fn retrieve_work_evidence_pinned(
    store: &KnowledgeStore,
    workspace_id: &str,
    query: &WorkQuery,
) -> Result<WorkRetrievalResult, StoreError> {
    if workspace_id.trim().is_empty() {
        return Ok(empty_result(
            SourceStatus::Unauthorized,
            workspace_id,
            &query.scope_version,
            None,
            "Work graph retrieval requires a workspace id.".to_string(),
        ));
    }
    if query.scope_version.trim().is_empty() {
        return Ok(empty_result(
            SourceStatus::Invalid,
            workspace_id,
            &query.scope_version,
            None,
            "Work graph retrieval requires a non-empty scope_version.".to_string(),
        ));
    }
    if query.limit == 0 {
        return Ok(empty_result(
            SourceStatus::Invalid,
            workspace_id,
            &query.scope_version,
            None,
            "Work graph retrieval requires limit >= 1.".to_string(),
        ));
    }

    let graph_namespace = scoped_namespace(workspace_id, GraphNamespace::Work);
    let Some(manifest) =
        store.get_manifest(workspace_id, GraphNamespace::Work, &query.scope_version)?
    else {
        return Ok(empty_result(
            SourceStatus::Missing,
            workspace_id,
            &query.scope_version,
            None,
            format!(
                "No work graph manifest indexed for scope '{}' in workspace '{workspace_id}'.",
                query.scope_version
            ),
        ));
    };

    if !manifest.verify_digest() {
        return Ok(empty_result(
            SourceStatus::Invalid,
            workspace_id,
            &query.scope_version,
            Some(&manifest),
            "Work graph manifest digest verification failed.".to_string(),
        ));
    }

    if manifest.status != SourceStatus::Available {
        return Ok(empty_result(
            manifest.status,
            workspace_id,
            &query.scope_version,
            Some(&manifest),
            format!(
                "Work graph manifest for scope '{}' in workspace '{workspace_id}' has status {:?}.",
                query.scope_version, manifest.status
            ),
        ));
    }

    if let Some(expected_rev) = &query.expected_revision
        && manifest.revision != *expected_rev
    {
        return Ok(empty_result(
            SourceStatus::Stale,
            workspace_id,
            &query.scope_version,
            Some(&manifest),
            format!(
                "Work graph manifest revision '{}' does not match expected revision '{expected_rev}'.",
                manifest.revision
            ),
        ));
    }

    if let Some(expected_wm) = &query.expected_watermark
        && manifest.watermark.as_deref() != Some(expected_wm.as_str())
    {
        return Ok(empty_result(
            SourceStatus::Stale,
            workspace_id,
            &query.scope_version,
            Some(&manifest),
            format!(
                "Work graph manifest watermark '{}' does not match expected watermark '{expected_wm}'.",
                manifest.watermark.as_deref().unwrap_or("<none>")
            ),
        ));
    }

    let live_snapshot = match store.load_snapshot(&graph_namespace, &query.scope_version) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            return Ok(empty_result(
                SourceStatus::Invalid,
                workspace_id,
                &query.scope_version,
                Some(&manifest),
                format!(
                    "Stored work snapshot for scope '{}' in workspace '{workspace_id}' could not be validated: {}",
                    query.scope_version, err.message
                ),
            ));
        }
    };
    let Some(live_snapshot) = live_snapshot else {
        return Ok(empty_result(
            SourceStatus::Missing,
            workspace_id,
            &query.scope_version,
            Some(&manifest),
            format!(
                "Work graph manifest for scope '{}' in workspace '{workspace_id}' has no stored snapshot; source is missing.",
                query.scope_version
            ),
        ));
    };

    let live_digest = live_snapshot.snapshot_digest();
    if live_digest != manifest.snapshot_sha256 {
        return Ok(empty_result(
            SourceStatus::Invalid,
            workspace_id,
            &query.scope_version,
            Some(&manifest),
            format!(
                "Stored work snapshot digest '{live_digest}' does not match manifest snapshot_sha256 '{}' for scope '{}' in workspace '{workspace_id}'.",
                manifest.snapshot_sha256, query.scope_version
            ),
        ));
    }

    if let Err(detail) = verify_node_contents(&live_snapshot) {
        return Ok(empty_result(
            SourceStatus::Invalid,
            workspace_id,
            &query.scope_version,
            Some(&manifest),
            format!(
                "Stored work evidence for scope '{}' in workspace '{workspace_id}' failed content verification: {detail}.",
                query.scope_version
            ),
        ));
    }

    // Index nodes by kind & key for deterministic filtering and traversal.
    let mut work_items_by_key: BTreeMap<String, &Value> = BTreeMap::new();
    let mut decisions: Vec<&Value> = Vec::new();
    let mut receipts: Vec<&Value> = Vec::new();
    let mut unknown_prereqs: BTreeSet<String> = BTreeSet::new();

    for node in &live_snapshot.nodes {
        match node["type"].as_str().unwrap_or_default() {
            "work_item" => {
                if let Some(k) = node["key"].as_str() {
                    work_items_by_key.insert(k.to_string(), node);
                }
            }
            "work_decision" => decisions.push(node),
            "verification_receipt" => receipts.push(node),
            "unknown_prerequisite" => {
                if let Some(k) = node["key"].as_str() {
                    unknown_prereqs.insert(k.to_string());
                }
            }
            _ => {}
        }
    }

    // Reconstruct prerequisite adjacency for cycle detection and blocker-chain BFS.
    let mut dep_adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (key, node) in &work_items_by_key {
        let entry = dep_adj.entry(key.clone()).or_default();
        for b in extract_string_array(&node["metadata"], "blocked_by") {
            entry.insert(b);
        }
        for d in extract_string_array(&node["metadata"], "depends_on") {
            entry.insert(d);
        }
    }
    let dependency_cycles = detect_cycles(&dep_adj);

    let keyword_lower = query
        .keyword
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    // 1. Identify primary matched work items.
    let mut primary_item_keys: Vec<String> = Vec::new();
    let mut anchor_key: Option<String> = None;

    if let Some(target) = &query.work_item_id {
        for (key, node) in &work_items_by_key {
            let ext = node["metadata"]["external_ref"].as_str();
            if key == target || ext == Some(target.as_str()) {
                anchor_key = Some(key.clone());
                primary_item_keys.push(key.clone());
                break;
            }
        }
    } else {
        for (key, node) in &work_items_by_key {
            if !query.statuses.is_empty() {
                let status_str = node["metadata"]["status"].as_str().unwrap_or_default();
                let parsed = WorkItemStatus::parse(status_str);
                if parsed.is_none_or(|s| !query.statuses.contains(&s)) {
                    continue;
                }
            }
            if let Some(ref kw) = keyword_lower
                && !matches_keyword(node, kw)
            {
                continue;
            }
            primary_item_keys.push(key.clone());
        }
    }

    // 2. Traverse transitive blocker/dependency chain (BFS, deterministic lexicographical neighbors).
    let mut blocker_chain: Vec<String> = Vec::new();
    let mut blocker_hop_distance: BTreeMap<String, usize> = BTreeMap::new();
    if query.include_blocker_chain && !primary_item_keys.is_empty() {
        let mut visited: BTreeSet<String> = primary_item_keys.iter().cloned().collect();
        let mut queue: VecDeque<(String, usize)> =
            primary_item_keys.iter().map(|k| (k.clone(), 0)).collect();

        while let Some((curr, dist)) = queue.pop_front() {
            if let Some(neighbors) = dep_adj.get(&curr) {
                for next in neighbors {
                    if visited.insert(next.clone()) {
                        blocker_chain.push(next.clone());
                        blocker_hop_distance.insert(next.clone(), dist + 1);
                        if dep_adj.contains_key(next) {
                            queue.push_back((next.clone(), dist + 1));
                        }
                    }
                }
            }
        }
    }

    let relevant_item_set: BTreeSet<String> = primary_item_keys
        .iter()
        .chain(blocker_chain.iter())
        .cloned()
        .collect();

    // 3. Build ranked evidence candidates.
    // Rank tuples: (category_rank, sub_rank_1, sub_rank_2, tiebreak_key)
    let mut selected: Vec<WorkEvidence> = Vec::new();

    // 3a. Anchor work item first.
    if let Some(ref anchor) = anchor_key
        && let Some(node) = work_items_by_key.get(anchor)
    {
        selected.push(node_to_work_evidence(
            node,
            workspace_id,
            &manifest.revision,
            format!("matched requested work item '{anchor}'"),
        ));
    }

    // 3b. Blocker-chain work items ordered by (hop_distance, id).
    let mut chain_items: Vec<(usize, String)> = blocker_hop_distance
        .iter()
        .filter(|(k, _)| work_items_by_key.contains_key(*k))
        .map(|(k, &d)| (d, k.clone()))
        .collect();
    chain_items.sort();
    for (hop, key) in chain_items {
        if let Some(node) = work_items_by_key.get(&key) {
            selected.push(node_to_work_evidence(
                node,
                workspace_id,
                &manifest.revision,
                format!("prerequisite/blocker at hop {hop}"),
            ));
        }
    }

    // 3c. Remaining primary work items ordered by (status urgency, priority, id).
    let mut other_primary: Vec<(u8, u8, String)> = primary_item_keys
        .iter()
        .filter(|k| anchor_key.as_deref() != Some(k.as_str()))
        .filter_map(|k| {
            let node = work_items_by_key.get(k)?;
            let status_rank = node["metadata"]["status"]
                .as_str()
                .and_then(WorkItemStatus::parse)
                .map_or(99, WorkItemStatus::urgency_rank);
            let prio_rank = node["metadata"]["priority"]
                .as_u64()
                .and_then(|p| u8::try_from(p).ok())
                .unwrap_or(u8::MAX);
            Some((status_rank, prio_rank, k.clone()))
        })
        .collect();
    other_primary.sort();
    for (_, _, key) in other_primary {
        if let Some(node) = work_items_by_key.get(&key) {
            selected.push(node_to_work_evidence(
                node,
                workspace_id,
                &manifest.revision,
                "matched work item filter".to_string(),
            ));
        }
    }

    // 3d. Verification receipts ordered newest-first (`recorded_at` desc, `attempt` desc, `receipt_id` asc).
    if query.include_receipts {
        let mut matched_receipts: Vec<&Value> = receipts
            .into_iter()
            .filter(|node| {
                let target_item = node["metadata"]["work_item_id"]
                    .as_str()
                    .unwrap_or_default();
                if query.work_item_id.is_some() || !query.statuses.is_empty() {
                    relevant_item_set.contains(target_item)
                } else if let Some(ref kw) = keyword_lower {
                    relevant_item_set.contains(target_item) || matches_keyword(node, kw)
                } else {
                    true
                }
            })
            .collect();
        matched_receipts.sort_by(|a, b| {
            let a_ts = a["metadata"]["recorded_at"].as_str().unwrap_or_default();
            let b_ts = b["metadata"]["recorded_at"].as_str().unwrap_or_default();
            let a_att = a["metadata"]["attempt"].as_u64().unwrap_or(0);
            let b_att = b["metadata"]["attempt"].as_u64().unwrap_or(0);
            let a_id = a["key"].as_str().unwrap_or_default();
            let b_id = b["key"].as_str().unwrap_or_default();
            b_ts.cmp(a_ts)
                .then_with(|| b_att.cmp(&a_att))
                .then_with(|| a_id.cmp(b_id))
        });
        for node in matched_receipts {
            let target_item = node["metadata"]["work_item_id"]
                .as_str()
                .unwrap_or_default();
            selected.push(node_to_work_evidence(
                node,
                workspace_id,
                &manifest.revision,
                format!("verification receipt for work item '{target_item}'"),
            ));
        }
    }

    // 3e. Decisions ordered newest-first (`decided_at` desc, `id` asc).
    if query.include_decisions {
        let mut matched_decisions: Vec<&Value> = decisions
            .into_iter()
            .filter(|node| {
                let linked = extract_string_array(&node["metadata"], "work_item_ids");
                if query.work_item_id.is_some() || !query.statuses.is_empty() {
                    linked.iter().any(|id| relevant_item_set.contains(id))
                } else if let Some(ref kw) = keyword_lower {
                    linked.iter().any(|id| relevant_item_set.contains(id))
                        || matches_keyword(node, kw)
                } else {
                    true
                }
            })
            .collect();
        matched_decisions.sort_by(|a, b| {
            let a_ts = a["metadata"]["decided_at"].as_str().unwrap_or_default();
            let b_ts = b["metadata"]["decided_at"].as_str().unwrap_or_default();
            let a_id = a["key"].as_str().unwrap_or_default();
            let b_id = b["key"].as_str().unwrap_or_default();
            b_ts.cmp(a_ts).then_with(|| a_id.cmp(b_id))
        });
        for node in matched_decisions {
            selected.push(node_to_work_evidence(
                node,
                workspace_id,
                &manifest.revision,
                "linked work decision".to_string(),
            ));
        }
    }

    let truncated = selected.len() > query.limit;
    if truncated {
        selected.truncate(query.limit);
    }

    Ok(WorkRetrievalResult {
        status: SourceStatus::Available,
        workspace_id: workspace_id.to_string(),
        scope_version: query.scope_version.clone(),
        revision: Some(manifest.revision.clone()),
        observed_at: Some(manifest.observed_at.clone()),
        watermark: manifest.watermark.clone(),
        manifest_sha256: Some(manifest.manifest_sha256.clone()),
        items: selected,
        blocker_chain,
        dependency_cycles,
        unknown_prerequisites: unknown_prereqs.into_iter().collect(),
        truncated,
        reason: format!(
            "Retrieved work graph evidence for scope '{}' in workspace '{workspace_id}'.",
            query.scope_version
        ),
    })
}
