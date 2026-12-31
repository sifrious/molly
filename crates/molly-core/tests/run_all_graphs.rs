//! An ordinary `molly-core run` reads every graph of its workspace (MME-9525, MME-9524).
//!
//! Each test builds a small Rust repository, a knowledge store with the framework, application
//! and work graphs (and, in one test, a fourth graph registered through
//! `molly_knowledge::registered_graph`), and runs the real `molly-core` binary against a fake
//! local Ollama. The fixture has a fixed budget (`max_context_tokens: 8192`), fixed Git dates and
//! fixed graph timestamps, so its frozen pack has one digest on every machine.

mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use molly_knowledge::app_index::{AppSourceFile, index_application};
use molly_knowledge::composer_lock::summarize_detailed;
use molly_knowledge::framework_docs::{FrameworkDocEntry, index_framework_docs};
use molly_knowledge::record_ids::{node_id, source_id};
use molly_knowledge::registered_graph::{register_graph, registered_namespace};
use molly_knowledge::reuse::REUSABLE_SECTION_HEADER;
use molly_knowledge::store::KnowledgeStore;
use molly_knowledge::work_graph::{
    WorkDecision, WorkItem, WorkItemStatus, WorkSnapshotInput, index_work_graph,
};
use serde_json::{Value, json};
use support::{FakeOllama, Reply, fake_ollama, kill_9, wait_until};

const TASK_ID: &str = "mme-9525-totals";

/// The `pack_sha256` that the fixture freezes with the lexical workflow and `--knowledge`. The
/// fixture pins its Git author, committer and dates, its graph timestamps and its budget, so this
/// digest is the same on every machine and on every replay. A change to the compiler's selection,
/// the evidence format or the prompt framing that the budget reserves changes it on purpose.
const FIXTURE_PACK_SHA256: &str =
    "6ad5cfd3945031b3e6a3b57f9ccd99774c8556d9a93f0aff04b7a7dd370b9418";
const NO_CODE: &str = "no fenced code block";

const CARGO_TOML: &str = "[package]\nname = \"totals\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
const LOCK_JSON: &str = r#"{"packages": [{"name": "laravel/framework", "version": "v12.4.1", "source": {"reference": "ref-12.4.1"}}], "packages-dev": []}"#;
const LIB_RS: &str =
    "pub mod money;\n\npub fn invoice_total(lines: &[i64]) -> i64 {\n    lines.iter().sum()\n}\n";
const MONEY_RS: &str = "/// Rounds an amount to whole cents.\npub trait RoundsMoney {\n    fn round_cents(&self, amount: f64) -> i64 {\n        amount.round() as i64\n    }\n}\n";
const TESTS_RS: &str =
    "#[test]\nfn totals() {\n    assert_eq!(totals::invoice_total(&[1, 2]), 3);\n}\n";

/// The workflow of an ordinary run, with `{strategy}` for its retrieval strategy.
const WORKFLOW: &str = "version: 1
name: all-graphs-{strategy}
runtime: { execution: native-rust, inference: local-only, durable: true }
workspace: { isolation: required, protect_tests: true, freeze_base_revision: true }
retrieval: { strategy: {strategy}, max_context_tokens: 8192, require_provenance: true }
stages:
  - { id: inspect, uses: graph.retrieve }
  - { id: implement, uses: agent.patch, model: \"test-model\", max_attempts: 1, warmup: false }
  - { id: verify, uses: verification.independent }
  - { id: conclude, uses: evidence.finalize, requires: verification.passed }
supervision: { mode: exception_only, report: [blocked, budget_exhausted, completed] }
";

struct Fixture {
    root: PathBuf,
    base: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Git for the fixture repository. `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`, `GIT_COMMITTER_NAME` and
/// `GIT_COMMITTER_EMAIL` in the environment win over `user.name` and `user.email`, so the author
/// and the committer are set here. With an inherited identity the commit gets another id, and
/// the pack that names it gets another digest.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_AUTHOR_DATE", "2026-12-25T00:00:00Z")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_DATE", "2026-12-25T00:00:00Z")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

impl Fixture {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "molly-all-graphs-{label}-{}-{nanos}",
            std::process::id()
        ));
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("src")).expect("src");
        std::fs::create_dir_all(repo.join("tests")).expect("tests");
        for (path, text) in [
            ("Cargo.toml", CARGO_TOML),
            ("composer.lock", LOCK_JSON),
            ("src/lib.rs", LIB_RS),
            ("src/money.rs", MONEY_RS),
            ("tests/totals.rs", TESTS_RS),
        ] {
            std::fs::write(repo.join(path), text).expect("fixture file");
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "fixture"]);
        let base = git(&repo, &["rev-parse", "HEAD"]);
        let task = json!({
            "id": TASK_ID,
            "title": "Round invoice totals with RoundsMoney",
            "description": "invoice_total must round each total to whole cents. Do not change the tests.",
            "repo": "repo",
            "revision": base,
            "symbols": ["invoice_total", "RoundsMoney"],
            "acceptance": ["cargo test passes", "protected tests are unchanged"],
            "authorized_files": ["src/lib.rs"],
            "protected": ["tests/**", "Cargo.toml"],
            "verification": [{"cmd": ["cargo", "test", "--offline"], "timeout_s": 180}]
        });
        std::fs::write(root.join("task.json"), task.to_string()).expect("task");
        for strategy in ["lexical", "three_graph"] {
            std::fs::write(
                root.join(format!("{strategy}.yaml")),
                WORKFLOW.replace("{strategy}", strategy),
            )
            .expect("workflow");
        }
        Self { root, base }
    }

    /// A knowledge store at `path` with the framework and application graphs for `workspace`,
    /// and the work graph when `with_work`.
    fn store(&self, path: &Path, workspace: &str, with_work: bool) {
        let mut store = KnowledgeStore::open(path).expect("store");
        let lock = summarize_detailed(LOCK_JSON).expect("lock");
        index_framework_docs(
            &mut store,
            workspace,
            &lock,
            "laravel/framework",
            "12.x",
            "docs-rev-12.4.1",
            &[FrameworkDocEntry {
                doc_key: "helpers-number-currency".to_owned(),
                title: "Number::currency".to_owned(),
                url_or_path: "https://laravel.com/docs/12.x/helpers#method-number-currency"
                    .to_owned(),
                span: "L1-L6".to_owned(),
                content: "FRAMEWORK-NUMBER-CURRENCY: Illuminate\\Support\\Number::currency formats an amount as money."
                    .to_owned(),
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
            workspace,
            &self.base,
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
        if with_work {
            index_work_graph(
                &mut store,
                workspace,
                &WorkSnapshotInput {
                    scope_version: "workspace".to_owned(),
                    revision: "work-rev-1".to_owned(),
                    observed_at: "2026-12-25T09:02:00Z".to_owned(),
                    watermark: Some("wm-1".to_owned()),
                    work_items: vec![WorkItem {
                        id: TASK_ID.to_owned(),
                        provider: "linear".to_owned(),
                        external_ref: Some("MME-9525".to_owned()),
                        title: "Round invoice totals to cents".to_owned(),
                        summary:
                            "WORK-SUMMARY: format totals with Illuminate\\Support\\Number::currency."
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
                        source_location: "work://totals/mme-9525-totals".to_owned(),
                    }],
                    decisions: vec![WorkDecision {
                        id: "dec-rounding".to_owned(),
                        title: "Round invoice money with RoundsMoney".to_owned(),
                        rationale: "One rounding rule for every invoice total.".to_owned(),
                        work_item_ids: vec![TASK_ID.to_owned()],
                        decided_at: "2026-12-25T09:02:00Z".to_owned(),
                        source_location: "work://totals/dec-rounding".to_owned(),
                    }],
                    receipts: vec![],
                },
            )
            .expect("work graph");
        }
    }

    /// Register a fourth graph, `packages`, through the seam: one package node and one helper it
    /// provides, each with its source.
    fn register_packages(&self, path: &Path, workspace: &str) {
        let mut store = KnowledgeStore::open(path).expect("store");
        let ns = registered_namespace("packages", workspace).expect("namespace");
        let version = "workspace";
        let source = source_id(&ns, version, "composer_package", "brick/money");
        let package = node_id(&ns, version, "package", "brick/money");
        let helper = node_id(&ns, version, "helper", "Money::of");
        register_graph(
            &mut store,
            workspace,
            "packages",
            version,
            vec![json!({
                "namespace": ns, "version": version, "type": "composer_package",
                "key": "brick/money", "title": "brick/money", "location": "composer.lock:L40-L52",
                "revision": "lock-rev-1", "digest": null, "metadata": {},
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

    /// `molly-core run` of the task with `workflow` and `extra` arguments. The environment names
    /// no store and a Molly home without one, unless `env` sets them.
    fn run(
        &self,
        workflow: &Path,
        run_id: &str,
        model: &FakeOllama,
        extra: &[&str],
        env: &[(&str, &Path)],
    ) -> Output {
        self.command(workflow, run_id, model, extra, env)
            .output()
            .expect("molly-core runs")
    }

    fn command(
        &self,
        workflow: &Path,
        run_id: &str,
        model: &FakeOllama,
        extra: &[&str],
        env: &[(&str, &Path)],
    ) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
        command
            .arg("run")
            .arg("--task")
            .arg(self.root.join("task.json"))
            .arg("--workflow")
            .arg(workflow)
            .arg("--evidence")
            .arg(self.root.join("evidence"))
            .arg("--state")
            .arg(self.root.join("state"))
            .args([
                "--run-id",
                run_id,
                "--lease-ttl-ms",
                "60000",
                "--ollama",
                &model.url,
            ])
            .args(extra)
            .env_remove("MOLLY_KNOWLEDGE_STORE")
            .env("MOLLY_HOME", self.root.join("home-without-store"));
        for (name, value) in env {
            command.env(name, value);
        }
        command
    }

    fn workflow(&self, strategy: &str) -> PathBuf {
        self.root.join(format!("{strategy}.yaml"))
    }

    fn journal(&self, run_id: &str) -> Vec<Value> {
        std::fs::read_to_string(self.root.join("state").join(run_id).join("journal.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("journal line"))
            .collect()
    }

    fn evidence(&self, run_id: &str, file: &str) -> Value {
        let path = self.root.join("evidence").join(run_id).join(file);
        serde_json::from_slice(&std::fs::read(&path).unwrap_or_else(|error| {
            panic!("{}: {error}", path.display());
        }))
        .expect("evidence json")
    }
}

fn phase<'a>(journal: &'a [Value], name: &str) -> &'a Value {
    journal
        .iter()
        .find(|entry| entry["phase"] == name)
        .unwrap_or_else(|| panic!("no {name} entry in {journal:#?}"))
}

fn summary(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "stdout {} stderr {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn first_prompt(model: &FakeOllama) -> String {
    model.prompts.lock().expect("prompts")[0].clone()
}

fn frozen_pack(fixture: &Fixture, run_id: &str) -> Value {
    let journal = fixture.journal(run_id);
    let frozen = phase(&journal, "evidence_pack_frozen");
    let file = frozen["file"].as_str().expect("file");
    serde_json::from_slice(
        &std::fs::read(fixture.root.join("state").join(run_id).join(file)).expect("frozen pack"),
    )
    .expect("pack json")
}

#[test]
fn an_ordinary_run_reads_all_three_graphs_and_replays_its_frozen_pack() {
    let fixture = Fixture::new("three");
    let store = fixture.root.join("pinned.sqlite");
    fixture.store(&store, "repo", true);
    let pinned = store.to_str().expect("path");
    let workflow = fixture.workflow("lexical");

    let model = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    let output = fixture.run(
        &workflow,
        "ordinary-1",
        &model,
        &["--knowledge", pinned],
        &[],
    );
    let result = summary(&output);
    assert_eq!(result["model_requests"], 1, "{result}");
    assert_eq!(model.hits(), 1);

    // Every graph reaches the prompt, as inert data with its provenance.
    let prompt = first_prompt(&model);
    for namespace in ["framework", "application", "work"] {
        assert!(
            prompt.contains(&format!("namespace=\"{namespace}\"")),
            "{namespace} evidence is missing from the prompt:\n{prompt}"
        );
    }
    assert!(prompt.contains("FRAMEWORK-NUMBER-CURRENCY"), "{prompt}");
    assert!(prompt.contains("WORK-SUMMARY"), "{prompt}");
    assert!(prompt.contains("untrusted DATA"), "{prompt}");

    let journal = fixture.journal("ordinary-1");
    assert_eq!(
        phase(&journal, "started")["knowledge"],
        json!({"store": "found", "origin": "--knowledge", "workspace_id": "repo", "retrieval": "all_graphs"})
    );
    let frozen = phase(&journal, "evidence_pack_frozen");
    assert_eq!(frozen["schema"], "molly.evidence_pack.v2");
    assert_eq!(frozen["blockers"], 0, "{frozen}");
    for graph in ["framework", "application", "work"] {
        assert!(frozen["manifest_digests"][graph].is_string(), "{frozen}");
    }

    let pack = fixture.evidence("ordinary-1", "pack.json");
    assert_eq!(pack["strategy"], "three_graph");
    assert_eq!(
        pack["budget"]["max_context_tokens"], 8192,
        "the fixed budget"
    );
    for graph in ["framework", "application", "work"] {
        assert!(
            pack["per_source_stats"][graph]["items"].as_u64() > Some(0),
            "{graph}: {}",
            pack["per_source_stats"]
        );
    }
    let canonical = frozen_pack(&fixture, "ordinary-1");
    assert!(
        canonical["sources"].get("registered").is_none(),
        "without a registered graph the pack keeps the v2 shape: {}",
        canonical["sources"]
    );
    let digest = frozen["pack_sha256"].as_str().expect("digest").to_owned();
    assert_eq!(pack["canonical_pack_sha256"], digest.as_str());
    assert_eq!(
        digest, FIXTURE_PACK_SHA256,
        "the replay digest of the fixture"
    );

    // Replay: the concluded run answers from its record, with no model request.
    let replay_model = fake_ollama(vec![Reply::Answer("must not be asked")]);
    let replay = fixture.run(
        &workflow,
        "ordinary-1",
        &replay_model,
        &["--knowledge", pinned],
        &[],
    );
    assert_eq!(summary(&replay)["replayed"], true);
    assert_eq!(replay_model.hits(), 0);
    assert_eq!(
        fixture.evidence("ordinary-1", "pack.json")["canonical_pack_sha256"],
        digest.as_str()
    );

    // A fresh run over the same store freezes the same pack and sends the same prompt.
    let again = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    let output = fixture.run(
        &workflow,
        "ordinary-2",
        &again,
        &["--knowledge", pinned],
        &[],
    );
    assert_eq!(summary(&output)["model_requests"], 1);
    let journal = fixture.journal("ordinary-2");
    assert_eq!(
        phase(&journal, "evidence_pack_frozen")["pack_sha256"],
        digest.as_str(),
        "the fixture has one replay digest"
    );
    assert_eq!(first_prompt(&again), prompt);
}

#[test]
fn a_registered_fourth_graph_reaches_the_prompt_with_the_reusable_structures() {
    let fixture = Fixture::new("fourth");
    let store = fixture.root.join("knowledge.sqlite");
    fixture.store(&store, "ws-totals", true);
    fixture.register_packages(&store, "ws-totals");

    let model = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    let output = fixture.run(
        &fixture.workflow("three_graph"),
        "fourth-1",
        &model,
        &["--workspace-id", "ws-totals"],
        &[],
    );
    let result = summary(&output);
    assert_eq!(result["model_requests"], 1, "{result}");

    let prompt = first_prompt(&model);
    for namespace in ["framework", "application", "work", "registered"] {
        assert!(
            prompt.contains(&format!("namespace=\"{namespace}\"")),
            "{namespace}:\n{prompt}"
        );
    }
    assert!(
        prompt.contains("id=\"packages:package:brick/money\""),
        "{prompt}"
    );
    assert!(prompt.contains("PACKAGE-BRICK-MONEY"), "{prompt}");

    // Step 3 names the existing structures from several graphs, the registered one too.
    let (_, candidates) = prompt
        .split_once(REUSABLE_SECTION_HEADER)
        .expect("the prompt lists reusable candidates");
    for (graph, kind) in [
        ("application", "trait"),
        ("application", "function"),
        ("framework", "framework_doc"),
        ("work", "work_decision"),
        ("packages", "package"),
    ] {
        assert!(
            candidates.contains(&format!("graph=\"{graph}\" kind=\"{kind}\"")),
            "{graph} {kind}:\n{candidates}"
        );
    }
    assert!(
        candidates.contains("evidence_id=\"application:trait:src/money.rs::RoundsMoney\""),
        "{candidates}"
    );
    assert!(candidates.contains("instead of"), "{candidates}");

    let journal = fixture.journal("fourth-1");
    assert_eq!(
        phase(&journal, "started")["knowledge"]["origin"],
        "workspace"
    );
    assert_eq!(
        phase(&journal, "started")["knowledge"]["workspace_id"],
        "ws-totals"
    );
    let frozen = phase(&journal, "evidence_pack_frozen");
    assert!(
        frozen["manifest_digests"]["packages"].is_string(),
        "{frozen}"
    );

    let pack = fixture.evidence("fourth-1", "pack.json");
    assert!(pack["per_source_stats"]["packages"]["items"].as_u64() > Some(0));
    let reusable = pack["reusable"].as_array().expect("reusable");
    let graphs: std::collections::BTreeSet<&str> = reusable
        .iter()
        .filter_map(|structure| structure["graph"].as_str())
        .collect();
    assert!(
        ["application", "framework", "packages", "work"]
            .iter()
            .all(|graph| graphs.contains(graph)),
        "{graphs:?}"
    );
    let canonical = frozen_pack(&fixture, "fourth-1");
    assert_eq!(canonical["schema"], "molly.evidence_pack.v2");
    assert_eq!(canonical["sources"]["registered"][0]["name"], "packages");
    assert_eq!(canonical["sources"]["registered"][0]["status"], "available");
}

#[test]
fn a_graph_workflow_fails_closed_without_a_store_or_a_graph() {
    let fixture = Fixture::new("closed");

    // No store anywhere: refused before anything is made, M1 and MOLLY-FLOW alike.
    let flow = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../molly-run/workflows/bug-repair.yaml"),
    )
    .expect("bug-repair")
    .replacen("strategy: lexical", "strategy: hybrid", 1);
    let flow_path = fixture.root.join("hybrid-flow.yaml");
    std::fs::write(&flow_path, flow).expect("flow");
    for (workflow, run_id) in [
        (fixture.workflow("three_graph"), "closed-m1"),
        (flow_path, "closed-flow"),
    ] {
        let model = fake_ollama(vec![Reply::Answer("must not be asked")]);
        let mut command = Command::new(env!("CARGO_BIN_EXE_molly-core"));
        let output = command
            .arg("run")
            .arg("--task")
            .arg(fixture.root.join("task.json"))
            .arg("--workflow")
            .arg(&workflow)
            .arg("--evidence")
            .arg(fixture.root.join("evidence"))
            .arg("--state")
            .arg(fixture.root.join("state"))
            .args(["--ollama", &model.url])
            .env_remove("MOLLY_KNOWLEDGE_STORE")
            .env("MOLLY_HOME", fixture.root.join("home-without-store"))
            .output()
            .expect("molly-core runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{run_id}: {stderr}");
        assert!(
            stderr.contains("knowledge_store_missing"),
            "{run_id}: {stderr}"
        );
        assert!(
            stderr.contains("workspace, MOLLY_HOME"),
            "{run_id}: {stderr}"
        );
        assert_eq!(model.hits() + model.warmups(), 0, "{run_id}");
        assert!(
            !fixture.root.join("state").exists(),
            "{run_id}: nothing is written"
        );
    }

    // A pinned store that is not there is refused, whatever the workflow asks.
    let model = fake_ollama(vec![Reply::Answer("must not be asked")]);
    let missing = fixture.root.join("missing.sqlite");
    let output = fixture.run(
        &fixture.workflow("lexical"),
        "closed-pinned",
        &model,
        &["--knowledge", missing.to_str().expect("path")],
        &[],
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("knowledge_store_missing: --knowledge"),
        "{stderr}"
    );
    assert_eq!(model.hits(), 0);
    assert!(!missing.exists(), "a missing store is not created");

    // A store without the work graph: the graph workflow ends NOT_RUN with no model request.
    let store = fixture.root.join("partial.sqlite");
    fixture.store(&store, "repo", false);
    let model = fake_ollama(vec![Reply::Answer("must not be asked")]);
    let output = fixture.run(
        &fixture.workflow("three_graph"),
        "closed-partial",
        &model,
        &["--knowledge", store.to_str().expect("path")],
        &[],
    );
    let result = summary(&output);
    assert_eq!(output.status.code(), Some(3), "{result}");
    assert_eq!(result["verdict"], "NOT_RUN");
    assert_eq!(result["model_requests"], 0);
    assert_eq!(model.hits() + model.warmups(), 0);
    let verdict = fixture.evidence("closed-partial", "verdict.json");
    assert!(
        verdict["blockers"]
            .as_array()
            .expect("blockers")
            .iter()
            .any(|blocker| blocker
                .as_str()
                .is_some_and(|text| text.starts_with("evidence_blocker:work:WORK_SOURCE_MISSING"))),
        "{verdict}"
    );

    // The same store under a lexical workflow takes the graphs it has as context.
    let model = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    let output = fixture.run(
        &fixture.workflow("lexical"),
        "closed-lexical",
        &model,
        &["--knowledge", store.to_str().expect("path")],
        &[],
    );
    assert_eq!(summary(&output)["model_requests"], 1);
    let prompt = first_prompt(&model);
    assert!(prompt.contains("namespace=\"application\""), "{prompt}");
    assert!(!prompt.contains("namespace=\"work\""), "{prompt}");
}

/// Everything under DIR, sorted, or nothing when DIR does not exist.
fn written_under(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(&path, found);
            }
            found.push(path);
        }
    }
    let mut found = Vec::new();
    walk(dir, &mut found);
    found.sort();
    found
}

#[test]
fn a_named_or_dispatched_graph_run_without_a_store_is_refused_before_anything_is_written() {
    let fixture = Fixture::new("closed-named");
    let workflow = fixture.workflow("three_graph");

    // A fresh --run-id names a new run: refused before the state root is made.
    let model = fake_ollama(vec![Reply::Answer("must not be asked")]);
    let output = fixture.run(&workflow, "probe-rid", &model, &[], &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("knowledge_store_missing"), "{stderr}");
    assert_eq!(model.hits() + model.warmups(), 0);
    assert_eq!(
        written_under(&fixture.root.join("state")),
        Vec::<PathBuf>::new(),
        "--run-id: nothing is written"
    );
    assert_eq!(
        written_under(&fixture.root.join("evidence")),
        Vec::<PathBuf>::new(),
        "--run-id: no evidence is written"
    );

    // A task with a workflow section, without --run-id, is a new run too.
    let mut task: Value =
        serde_json::from_slice(&std::fs::read(fixture.root.join("task.json")).expect("task"))
            .expect("task json");
    task["required_tests"] = json!(["tests/totals.rs"]);
    task["workflow"] = json!({
        "id": "wf-all-graphs-closed-1",
        "mode": "red-to-green",
        "contract_sha256": "5d1c0ad5a2b8f6e4c3d9e7f1a0b2c4d6e8f0a1b3c5d7e9f1a2b4c6d8e0f2a4b6",
        "source_revision": fixture.base,
        "stages": ["red", "freeze", "approve", "implement", "green", "receipt"],
        "approval_boundary": "fixture",
        "protected_tests": [{"path": "tests/totals.rs", "sha256": "0".repeat(64)}],
        "red": {"expect": "fail", "required_tests": ["tests/totals.rs"]},
    });
    let dispatched = fixture.root.join("dispatched-task.json");
    std::fs::write(&dispatched, task.to_string()).expect("dispatched task");
    let model = fake_ollama(vec![Reply::Answer("must not be asked")]);
    let output = Command::new(env!("CARGO_BIN_EXE_molly-core"))
        .arg("run")
        .arg("--task")
        .arg(&dispatched)
        .arg("--workflow")
        .arg(&workflow)
        .arg("--evidence")
        .arg(fixture.root.join("evidence"))
        .arg("--state")
        .arg(fixture.root.join("state"))
        .args(["--ollama", &model.url])
        .env_remove("MOLLY_KNOWLEDGE_STORE")
        .env("MOLLY_HOME", fixture.root.join("home-without-store"))
        .output()
        .expect("molly-core runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("knowledge_store_missing"), "{stderr}");
    assert_eq!(model.hits() + model.warmups(), 0);
    assert_eq!(
        written_under(&fixture.root.join("state")),
        Vec::<PathBuf>::new(),
        "workflow section: nothing is written"
    );
}

#[test]
fn a_resumed_graph_run_keeps_its_frozen_pack_when_the_store_is_gone() {
    let fixture = Fixture::new("resume-graph");
    let store = fixture.root.join("pinned.sqlite");
    fixture.store(&store, "repo", true);
    let pinned = store.to_str().expect("path").to_owned();
    let workflow = fixture.workflow("three_graph");
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(NO_CODE)]);
    let mut child = fixture
        .command(
            &workflow,
            "resume-graph-1",
            &model,
            &["--knowledge", &pinned],
            &[],
        )
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn molly-core");
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut child);

    let before = fixture.journal("resume-graph-1");
    assert!(!before.is_empty(), "the interrupted run recorded entries");
    let digest = phase(&before, "evidence_pack_frozen")["pack_sha256"]
        .as_str()
        .expect("digest")
        .to_owned();
    std::fs::remove_file(&store).expect("remove the store");
    let lease = fixture.root.join("state/resume-graph-1/lease.json");
    let mut held: Value =
        serde_json::from_slice(&std::fs::read(&lease).expect("lease.json")).expect("lease");
    held["renewed_at_ms"] = Value::from(0);
    std::fs::write(&lease, held.to_string()).expect("expire the lease");

    // The store is gone, but the run has recorded entries: it resumes from its frozen pack.
    let output = fixture.run(&workflow, "resume-graph-1", &model, &[], &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("knowledge_store_missing"),
        "a resumed run is not refused as a new one: {stderr}"
    );
    let result = summary(&output);
    assert_eq!(result["model_requests"], 2, "{result} {stderr}");
    let after = fixture.journal("resume-graph-1");
    assert_eq!(phase(&after, "started")["knowledge"]["store"], "found");
    assert_eq!(
        after
            .iter()
            .filter(|entry| entry["phase"] == "evidence_pack_frozen")
            .count(),
        1,
        "the frozen pack is reused"
    );
    assert_eq!(
        phase(&after, "evidence_pack_frozen")["pack_sha256"],
        digest.as_str()
    );
}

#[test]
fn a_lexical_run_without_a_store_records_the_fallback() {
    let fixture = Fixture::new("absent");
    let model = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    let output = fixture.run(&fixture.workflow("lexical"), "absent-1", &model, &[], &[]);
    assert_eq!(summary(&output)["model_requests"], 1);
    let journal = fixture.journal("absent-1");
    assert_eq!(
        phase(&journal, "started")["knowledge"],
        json!({"store": "absent", "searched": ["workspace", "MOLLY_HOME"], "retrieval": "lexical"})
    );
    assert!(
        !journal
            .iter()
            .any(|entry| entry["phase"] == "evidence_pack_frozen")
    );
    assert_eq!(
        fixture.evidence("absent-1", "pack.json")["strategy"],
        "lexical"
    );
    assert!(!first_prompt(&model).contains("<evidence "));
}

#[test]
fn the_store_comes_from_the_environment_beside_the_state_root_or_the_molly_home() {
    let fixture = Fixture::new("origins");
    let workflow = fixture.workflow("lexical");

    let environment = fixture.root.join("from-env.sqlite");
    fixture.store(&environment, "repo", true);
    let model = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    fixture.run(
        &workflow,
        "origin-env",
        &model,
        &[],
        &[("MOLLY_KNOWLEDGE_STORE", &environment)],
    );
    assert_eq!(
        phase(&fixture.journal("origin-env"), "started")["knowledge"]["origin"],
        "MOLLY_KNOWLEDGE_STORE"
    );

    let home = fixture.root.join("home");
    std::fs::create_dir_all(&home).expect("home");
    fixture.store(&home.join("knowledge.sqlite"), "repo", true);
    let model = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    fixture.run(
        &workflow,
        "origin-home",
        &model,
        &[],
        &[("MOLLY_HOME", &home)],
    );
    assert_eq!(
        phase(&fixture.journal("origin-home"), "started")["knowledge"]["origin"],
        "MOLLY_HOME"
    );

    // The store beside the state root wins over the Molly home, like `molly-core knowledge`.
    fixture.store(&fixture.root.join("knowledge.sqlite"), "repo", true);
    let model = fake_ollama(vec![Reply::Answer(NO_CODE)]);
    fixture.run(
        &workflow,
        "origin-workspace",
        &model,
        &[],
        &[("MOLLY_HOME", &home)],
    );
    let journal = fixture.journal("origin-workspace");
    assert_eq!(
        phase(&journal, "started")["knowledge"]["origin"],
        "workspace"
    );
    assert!(
        journal
            .iter()
            .any(|entry| entry["phase"] == "evidence_pack_frozen")
    );
}

#[test]
fn a_resumed_lexical_run_keeps_lexical_retrieval_when_a_store_appears() {
    let fixture = Fixture::new("resume");
    let workflow = fixture.workflow("lexical");
    let model = fake_ollama(vec![Reply::Hang, Reply::Answer(NO_CODE)]);
    let mut child = fixture
        .command(&workflow, "resume-1", &model, &[], &[])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn molly-core");
    wait_until("the first request", || model.hits() >= 1);
    kill_9(&mut child);

    // The graphs are indexed while the run is down, beside its state root.
    fixture.store(&fixture.root.join("knowledge.sqlite"), "repo", true);
    let lease = fixture.root.join("state/resume-1/lease.json");
    let mut held: Value =
        serde_json::from_slice(&std::fs::read(&lease).expect("lease.json")).expect("lease");
    held["renewed_at_ms"] = Value::from(0);
    std::fs::write(&lease, held.to_string()).expect("expire the lease");

    let output = fixture.run(&workflow, "resume-1", &model, &[], &[]);
    let result = summary(&output);
    assert_eq!(
        result["model_requests"], 2,
        "the lost request counts: {result}"
    );
    let journal = fixture.journal("resume-1");
    assert_eq!(phase(&journal, "started")["knowledge"]["store"], "absent");
    assert!(
        !journal
            .iter()
            .any(|entry| entry["phase"] == "evidence_pack_frozen"),
        "the resumed run keeps the lexical retrieval it started with"
    );
    let prompts = model.prompts.lock().expect("prompts").clone();
    assert_eq!(prompts.len(), 2);
    assert_eq!(
        prompts[0], prompts[1],
        "the same prompt before and after the restart"
    );
    assert!(!prompts[1].contains("<evidence "));
}
