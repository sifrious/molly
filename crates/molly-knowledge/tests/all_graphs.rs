//! Evidence from every graph of a workspace (MME-9525): a further graph registered through
//! `registered_graph`, compiled with framework, application and work by
//! `compile_evidence_all_graphs`, and the reusable structures the prompt lists from all of them.

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::compiler::{
    CompilePolicy, CompileRequest, ESTIMATOR_VERSION, ESTIMATOR_VERSION_V3, LOCAL_ACCOUNT_ID,
    ScopeGrant, compile_evidence, compile_evidence_all_graphs, render_evidence_pack_for_prompt,
};
use molly_knowledge::composer_lock::summarize_detailed;
use molly_knowledge::evidence::{EvidenceMode, EvidencePack};
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::namespaces::{GraphNamespace, SourceStatus};
use molly_knowledge::record_ids::{node_id, source_id};
use molly_knowledge::registered_graph::{
    RegisteredGraph, check_name, register_graph, registered_graphs, registered_namespace,
};
use molly_knowledge::reuse::{REUSABLE_SECTION_HEADER, reusable_structures};
use molly_knowledge::store::KnowledgeStore;
use molly_knowledge::work_graph::{
    WorkDecision, WorkItem, WorkItemStatus, WorkSnapshotInput, index_work_graph,
};
use serde_json::{Value, json};

const WORKSPACE: &str = "ws-totals";
const REVISION: &str = "rev-totals-1";
const TASK: &str = "mme-9525-totals";

const LOCK_JSON: &str = r#"{"packages": [{"name": "laravel/framework", "version": "v12.4.1", "source": {"reference": "ref-12.4.1"}}], "packages-dev": []}"#;

const LIB_RS: &str =
    "pub mod money;\n\npub fn invoice_total(lines: &[i64]) -> i64 {\n    lines.iter().sum()\n}\n";
const MONEY_RS: &str = "/// Rounds an amount to whole cents.\npub trait RoundsMoney {\n    fn round_cents(&self, amount: f64) -> i64 {\n        amount.round() as i64\n    }\n}\n";
const TESTS_RS: &str =
    "#[test]\nfn totals() {\n    assert_eq!(totals::invoice_total(&[1, 2]), 3);\n}\n";

fn store_with_three_graphs() -> KnowledgeStore {
    let mut store = KnowledgeStore::open_in_memory().expect("store");
    let lock = summarize_detailed(LOCK_JSON).expect("lock");
    index_framework_docs(
        &mut store,
        WORKSPACE,
        &lock,
        "laravel/framework",
        "12.x",
        "docs-rev-12.4.1",
        &[FrameworkDocEntry {
            doc_key: "helpers-number-currency".to_owned(),
            title: "Number::currency".to_owned(),
            url_or_path: "https://laravel.com/docs/12.x/helpers#method-number-currency".to_owned(),
            span: "L1-L6".to_owned(),
            content: "FRAMEWORK-NUMBER-CURRENCY: Illuminate\\Support\\Number::currency formats an amount as money.".to_owned(),
            license: "MIT".to_owned(),
            acquired_at: "2026-12-25T09:00:00Z".to_owned(),
            compatible_versions: vec!["12.".to_owned()],
            symbols: vec!["Illuminate\\Support\\Number".to_owned(), "Number".to_owned()],
        }],
        "2026-12-25T09:00:00Z",
    )
    .expect("framework docs");
    index_application(
        &mut store,
        WORKSPACE,
        REVISION,
        &[
            AppSourceFile {
                path: "src/lib.rs".to_owned(),
                content: LIB_RS.to_owned(),
            },
            AppSourceFile {
                path: "src/money.rs".to_owned(),
                content: MONEY_RS.to_owned(),
            },
            AppSourceFile {
                path: "tests/totals.rs".to_owned(),
                content: TESTS_RS.to_owned(),
            },
        ],
        "2026-12-25T09:01:00Z",
    )
    .expect("application");
    index_work_graph(
        &mut store,
        WORKSPACE,
        &WorkSnapshotInput {
            scope_version: "workspace".to_owned(),
            revision: "work-rev-1".to_owned(),
            observed_at: "2026-12-25T09:02:00Z".to_owned(),
            watermark: Some("wm-1".to_owned()),
            work_items: vec![WorkItem {
                id: TASK.to_owned(),
                provider: "linear".to_owned(),
                external_ref: Some("MME-9525".to_owned()),
                title: "Round invoice totals to cents".to_owned(),
                summary: "WORK-SUMMARY: format totals with Illuminate\\Support\\Number::currency."
                    .to_owned(),
                status: WorkItemStatus::InProgress,
                priority: Some(1),
                parent_id: None,
                blocked_by: vec![],
                depends_on: vec![],
                acceptance_criteria: vec!["totals are whole cents".to_owned()],
                affected_symbols: vec!["invoice_total".to_owned()],
                protected_tests: vec!["tests/totals.rs".to_owned()],
                updated_at: "2026-12-25T09:02:00Z".to_owned(),
                source_location: "work://ws-totals/mme-9525-totals".to_owned(),
            }],
            decisions: vec![WorkDecision {
                id: "dec-rounding".to_owned(),
                title: "Round invoice money with RoundsMoney".to_owned(),
                rationale: "One rounding rule for every invoice total.".to_owned(),
                work_item_ids: vec![TASK.to_owned()],
                decided_at: "2026-12-25T09:02:00Z".to_owned(),
                source_location: "work://ws-totals/dec-rounding".to_owned(),
            }],
            receipts: vec![],
        },
    )
    .expect("work graph");
    store
}

/// Register the `packages` graph: one package and one helper it provides, each with a source.
fn register_packages(store: &mut KnowledgeStore, workspace: &str) {
    let ns = registered_namespace("packages", workspace).expect("namespace");
    let version = "workspace";
    let source = source_id(&ns, version, "composer_package", "brick/money");
    let package = node_id(&ns, version, "package", "brick/money");
    let helper = node_id(&ns, version, "helper", "Money::of");
    register_graph(
        store,
        workspace,
        "packages",
        version,
        vec![json!({
            "namespace": ns, "version": version, "type": "composer_package", "key": "brick/money",
            "title": "brick/money", "location": "composer.lock:L40-L52", "revision": "lock-rev-1",
            "digest": null, "metadata": {},
        })],
        vec![
            json!({
                "namespace": ns, "version": version, "type": "package", "key": "brick/money",
                "label": "Money and invoice rounding", "source_ids": [source],
                "metadata": {"content": "PACKAGE-BRICK-MONEY: brick/money rounds invoice amounts with a RoundingMode."},
            }),
            json!({
                "namespace": ns, "version": version, "type": "helper", "key": "Money::of",
                "label": "Money::of", "source_ids": [source],
                "metadata": {"content": "Money::of(amount, currency) builds a money value."},
            }),
        ],
        vec![json!({
            "namespace": ns, "version": version, "relation": "provides",
            "from": package, "to": helper, "source_ids": [source], "metadata": {},
        })],
    )
    .expect("register packages");
}

fn request(task_id: &str) -> CompileRequest {
    CompileRequest {
        mode: EvidenceMode::Execute,
        workspace_id: WORKSPACE.to_owned(),
        account_id: LOCAL_ACCOUNT_ID.to_owned(),
        base_revision: REVISION.to_owned(),
        grant: ScopeGrant::active_all(WORKSPACE, LOCAL_ACCOUNT_ID),
        task_id: Some(task_id.to_owned()),
        work_scope_version: None,
        expected_work_revision: None,
        expected_work_watermark: None,
        composer_lock: Some(summarize_detailed(LOCK_JSON).expect("lock")),
        framework_packages: vec!["laravel/framework".to_owned()],
        concept: "Round invoice totals with RoundsMoney invoice_total".to_owned(),
        explicit_targets: vec!["src/lib.rs".to_owned()],
        explicit_references: vec![],
        required_tests: vec!["tests/totals.rs".to_owned()],
        include_application: None,
        include_work: None,
    }
}

fn graphs_of(pack: &EvidencePack) -> Vec<&str> {
    let mut graphs: Vec<&str> = pack.items.iter().map(|item| item.graph()).collect();
    graphs.sort_unstable();
    graphs.dedup();
    graphs
}

#[test]
fn a_registered_graph_is_listed_for_its_workspace_only() {
    let mut store = store_with_three_graphs();
    register_packages(&mut store, WORKSPACE);
    register_packages(&mut store, "ws-other");

    assert_eq!(
        registered_graphs(&store, WORKSPACE).expect("graphs"),
        vec![RegisteredGraph {
            name: "packages".to_owned(),
            version: "workspace".to_owned(),
        }],
        "the canonical graphs are not registered graphs, and another workspace's graph is not listed"
    );
    for name in [
        "framework",
        "application",
        "work",
        "registered",
        "Bad Name",
        "",
        "9lives",
    ] {
        assert!(check_name(name).is_err(), "{name:?} must be refused");
    }
    let refused = register_graph(
        &mut store,
        WORKSPACE,
        "work",
        "workspace",
        vec![],
        vec![],
        vec![],
    )
    .expect_err("a canonical name is refused");
    assert!(
        refused.message.contains("KNOWLEDGE_GRAPH_NAME_INVALID"),
        "{refused}"
    );
}

#[test]
fn all_graph_compilation_reads_every_graph_and_names_reusable_structures() {
    let mut store = store_with_three_graphs();
    register_packages(&mut store, WORKSPACE);
    let policy = CompilePolicy::for_mode(EvidenceMode::Execute);

    let result =
        compile_evidence_all_graphs(&store, &request(TASK), &policy, &[]).expect("compile");
    let pack = &result.pack;

    assert!(pack.blockers.is_empty(), "{:?}", pack.blockers);
    assert_eq!(pack.budget.estimator, ESTIMATOR_VERSION_V3);
    assert_eq!(
        graphs_of(pack),
        ["application", "framework", "packages", "work"],
        "{:#?}",
        pack.items.iter().map(|item| &item.id).collect::<Vec<_>>()
    );
    let registered = &pack.sources.registered;
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0].name, "packages");
    assert_eq!(registered[0].status, SourceStatus::Available);
    assert_eq!(
        registered[0].snapshot_sha256.as_deref().map(str::len),
        Some(64)
    );
    let package = pack
        .items
        .iter()
        .find(|item| item.id == "packages:package:brick/money")
        .expect("the package node of the registered graph");
    assert_eq!(package.namespace, GraphNamespace::Registered);
    assert_eq!(package.source.span, "composer.lock:L40-L52");
    assert_eq!(package.source.revision, "lock-rev-1");

    let reusable = reusable_structures(pack);
    let by_graph = |graph: &str, kind: &str| {
        reusable
            .iter()
            .any(|structure| structure.graph == graph && structure.kind == kind)
    };
    assert!(by_graph("application", "trait"), "{reusable:#?}");
    assert!(by_graph("application", "function"), "{reusable:#?}");
    assert!(by_graph("framework", "framework_doc"), "{reusable:#?}");
    assert!(by_graph("work", "work_decision"), "{reusable:#?}");
    assert!(by_graph("packages", "package"), "{reusable:#?}");
    assert!(
        reusable
            .iter()
            .all(|structure| structure.kind != "file" && structure.kind != "test"),
        "files and tests are not reusable structures"
    );
    let trait_reason = pack
        .items
        .iter()
        .find(|item| item.kind == "trait")
        .map(|item| item.selection_reason.clone())
        .unwrap_or_default();
    assert!(
        trait_reason.contains("reusable trait matched concept term 'RoundsMoney'"),
        "{trait_reason}"
    );

    let prompt = render_evidence_pack_for_prompt(pack, &[]);
    let section = prompt
        .split_once(REUSABLE_SECTION_HEADER)
        .map(|(_, section)| section)
        .expect("the prompt lists the reusable candidates");
    assert!(
        section.contains("graph=\"packages\" kind=\"package\""),
        "{section}"
    );
    assert!(section.contains("kind=\"trait\""), "{section}");
    assert!(section.contains("graph=\"framework\""), "{section}");
    assert!(
        prompt.len().div_ceil(4) <= pack.budget.estimated_tokens,
        "the estimate covers the rendered evidence and its reusable candidates: {} > {}",
        prompt.len().div_ceil(4),
        pack.budget.estimated_tokens
    );
}

#[test]
fn classic_compilation_keeps_its_three_graphs_and_bytes() {
    let mut store = store_with_three_graphs();
    let policy = CompilePolicy::for_mode(EvidenceMode::Execute);
    let before = compile_evidence(&store, &request(TASK), &policy).expect("compile");
    register_packages(&mut store, WORKSPACE);
    let after = compile_evidence(&store, &request(TASK), &policy).expect("compile");

    assert_eq!(
        before.pack.pack_sha256, after.pack.pack_sha256,
        "a registered graph does not change the classic pack"
    );
    assert_eq!(after.pack.budget.estimator, ESTIMATOR_VERSION);
    assert!(after.pack.sources.registered.is_empty());
    let json: Value =
        serde_json::from_str(&after.pack.to_canonical_json().expect("json")).expect("parse");
    assert!(
        json["sources"].get("registered").is_none(),
        "a pack without registered graphs has no registered key"
    );
    assert!(
        !render_evidence_pack_for_prompt(&after.pack, &[]).contains(REUSABLE_SECTION_HEADER),
        "a v2 pack renders as it always did"
    );
    let reread: EvidencePack =
        serde_json::from_value(json).expect("a pack without the key reads back");
    assert!(reread.verify_digest().expect("digest"));
}

#[test]
fn all_graph_compilation_is_deterministic() {
    let mut store = store_with_three_graphs();
    register_packages(&mut store, WORKSPACE);
    let policy = CompilePolicy::for_mode(EvidenceMode::Execute);
    let first = compile_evidence_all_graphs(&store, &request(TASK), &policy, &[]).expect("first");
    let second = compile_evidence_all_graphs(&store, &request(TASK), &policy, &[]).expect("second");
    assert_eq!(first.pack.pack_sha256, second.pack.pack_sha256);
    assert_eq!(
        first.pack.to_canonical_json().expect("first json"),
        second.pack.to_canonical_json().expect("second json")
    );
    assert!(first.pack.verify_digest().expect("digest"));
}

#[test]
fn a_policy_without_the_work_graph_gives_a_new_task_work_context() {
    let store = store_with_three_graphs();
    let strict = CompilePolicy::for_mode(EvidenceMode::Execute);
    let new_task = request("a-task-the-work-graph-does-not-hold");

    let blocked = compile_evidence_all_graphs(&store, &new_task, &strict, &[]).expect("strict");
    assert!(
        blocked
            .pack
            .blockers
            .iter()
            .any(|blocker| blocker.code == "WORK_TASK_NOT_FOUND"),
        "{:?}",
        blocked.pack.blockers
    );

    let relaxed = CompilePolicy {
        require_framework_docs: false,
        require_application_index: false,
        require_work_ready: false,
        require_work_graph: false,
        ..strict.clone()
    };
    let context = compile_evidence_all_graphs(&store, &new_task, &relaxed, &[]).expect("relaxed");
    assert!(
        context.pack.blockers.is_empty(),
        "{:?}",
        context.pack.blockers
    );
    assert!(
        context
            .pack
            .items
            .iter()
            .any(|item| item.namespace == GraphNamespace::Work
                && item.content.contains("WORK-SUMMARY")),
        "the work item that names the task's words is in the pack"
    );

    let strict_json = serde_json::to_string(&strict).expect("strict policy");
    assert!(
        !strict_json.contains("require_work_graph"),
        "the default policy serializes as before: {strict_json}"
    );
    assert!(
        serde_json::to_string(&relaxed)
            .expect("relaxed policy")
            .contains("\"require_work_graph\":false")
    );
}
