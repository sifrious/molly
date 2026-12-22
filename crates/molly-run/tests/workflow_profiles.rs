//! `workflow.v1`: inference modes, providers, stage types and agent profiles, against the
//! wave 0 fixtures (contracts/wave0/fixtures/workflow and invalid/workflow).

use std::path::PathBuf;

use molly_run::workflow::{Inference, ModelSource, OutputSchema, Profile, TokenCap, glob_matches};
use molly_run::workflow::{LoopCaps, load_workflow_v1};
use molly_run::{WorkflowError, load_workflow};
use serde_json::{Value, json};

fn contracts() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/wave0")
}

fn files(dir: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(contracts().join(dir))
        .expect("fixture folder")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    found.sort();
    found
}

fn fixture(name: &str) -> Value {
    serde_json::from_slice(
        &std::fs::read(contracts().join("fixtures/workflow").join(name)).expect("fixture"),
    )
    .expect("json")
}

fn load(value: &Value) -> Result<molly_run::Workflow, WorkflowError> {
    load_workflow_v1(value.to_string().as_bytes())
}

fn refused(value: &Value) -> String {
    match load(value).expect_err("must be refused") {
        WorkflowError::Policy(message) | WorkflowError::Parse(message) => message,
    }
}

fn stage_mut<'a>(workflow: &'a mut Value, id: &str) -> &'a mut Value {
    workflow["stages"]
        .as_array_mut()
        .expect("stages")
        .iter_mut()
        .find(|stage| stage["id"] == id)
        .expect("stage")
}

#[test]
fn every_valid_fixture_loads() {
    let paths = files("fixtures/workflow");
    assert!(paths.len() >= 4);
    for path in paths {
        let bytes = std::fs::read(&path).expect("fixture");
        load_workflow_v1(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    }
}

#[test]
fn every_invalid_fixture_is_refused() {
    let paths = files("invalid/workflow");
    assert!(paths.len() >= 5);
    for path in paths {
        let bytes = std::fs::read(&path).expect("fixture");
        assert!(
            load_workflow_v1(&bytes).is_err(),
            "{} loaded but is invalid",
            path.display()
        );
    }
}

#[test]
fn each_invalid_fixture_is_refused_for_its_own_reason() {
    let reason = |name: &str| {
        let bytes = std::fs::read(contracts().join("invalid/workflow").join(name)).expect("file");
        load_workflow_v1(&bytes).expect_err("refused").to_string()
    };
    assert!(reason("finalize-without-passed.json").contains("verification.passed"));
    assert!(reason("local-only-with-route-model.json").contains("local-only"));
    assert!(reason("patch-stage-gets-write-tool.json").contains("tool"));
    assert!(reason("profiles-without-schema-version.json").contains("schema_version"));
    assert!(reason("timeout-on-non-patch-stage.json").contains("request_timeout_s"));
    // Contracts revision 4 (workflow 1.1): the schema now says what the loader already refused.
    assert!(reason("max-file-bytes-over-1-mib.json").contains("max_file_bytes"));
    assert!(reason("model-on-deterministic-stage.json").contains("model"));
    assert!(reason("mcp-tool-of-another-server.json").contains("mcp__filesystem__write_file"));
    assert!(reason("mcp-tool-wildcard.json").contains("mcp__molly-engineering__*"));
    assert!(reason("write-path-with-space.json").contains("src/my file.rs"));
}

#[test]
fn the_full_fixture_reads_as_mixed_with_three_providers() {
    let workflow = load(&fixture("full.json")).expect("loads");
    assert_eq!(workflow.inference(), Inference::Mixed);
    assert_eq!(
        workflow.providers(),
        ["ollama", "claude-code", "anthropic-api"]
    );
    assert!(workflow.uses_ollama() && workflow.uses_claude() && workflow.lists_metered());
    assert!(workflow.patch_model_from_route());
    let patch = workflow.patch_profile();
    assert_eq!(patch.output_schema, OutputSchema::MultiPatch);
    assert_eq!(
        patch.token_cap,
        Some(TokenCap {
            prompt_tokens: 80000,
            completion_tokens: 16000
        })
    );
    let review = workflow.profile("tarpit.delta").expect("stage");
    assert_eq!(review.model_source, ModelSource::Stage);
    assert_eq!(review.tools.len(), 3);
    assert!(workflow.stage("route.select").is_some());
}

#[test]
fn a_workflow_without_profiles_loads_as_before() {
    let workflow = load_workflow(
        &std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml"))
            .expect("workflow"),
    )
    .expect("loads");
    assert_eq!(workflow.inference(), Inference::LocalOnly);
    assert_eq!(workflow.providers(), ["ollama"]);
    assert!(!workflow.uses_claude());
    assert!(workflow.schema_version.is_none());
    assert_eq!(workflow.patch_profile(), Profile::legacy_patch());
    assert!(!workflow.patch_model_from_route());
    assert_eq!(
        workflow.profile("verification.independent"),
        Some(Profile::deterministic())
    );
}

#[test]
fn inference_defaults_and_provider_rules() {
    let mut base = fixture("minimal.json");
    base["runtime"]["inference"] = json!("claude");
    assert_eq!(
        load(&base).expect("claude without providers").providers(),
        ["claude-code"]
    );
    base["runtime"]["providers"] = json!(["claude-code", "anthropic-api"]);
    assert!(load(&base).is_ok());

    base["runtime"]["providers"] = json!(["ollama"]);
    assert!(refused(&base).contains("not allowed with claude"));

    base["runtime"]["inference"] = json!("local-only");
    base["runtime"]["providers"] = json!(["claude-code"]);
    assert!(refused(&base).contains("not allowed with local-only"));

    base["runtime"]["providers"] = json!([]);
    assert!(refused(&base).contains("at least one"));
    base["runtime"]["providers"] = json!(["ollama", "ollama"]);
    assert!(refused(&base).contains("twice"));
    base["runtime"]["providers"] = json!(["gemini"]);
    assert!(refused(&base).contains("unknown provider"));

    base["runtime"]["inference"] = json!("hosted");
    base["runtime"]["providers"] = Value::Null;
    base["runtime"]
        .as_object_mut()
        .expect("runtime")
        .remove("providers");
    assert!(refused(&base).contains("local-only inference"));
}

#[test]
fn a_claude_only_workflow_needs_no_ollama() {
    let mut workflow = fixture("full.json");
    workflow["runtime"]["inference"] = json!("claude");
    workflow["runtime"]["providers"] = json!(["claude-code"]);
    let workflow = load(&workflow).expect("loads");
    assert!(!workflow.uses_ollama());
    assert!(workflow.uses_claude());
    assert!(!workflow.lists_metered());
}

#[test]
fn local_only_refuses_a_routed_model_and_keeps_stage_models() {
    let mut workflow = fixture("full.json");
    workflow["runtime"]["inference"] = json!("local-only");
    workflow["runtime"]["providers"] = json!(["ollama"]);
    assert!(refused(&workflow).contains("model_source route"));
    for id in ["implement", "repair"] {
        let stage = stage_mut(&mut workflow, id);
        stage["profile"]["model_source"] = json!("stage");
        stage["model"] = json!("qwen3-coder:30b");
    }
    assert!(load(&workflow).is_ok());
}

#[test]
fn a_routed_patch_stage_needs_no_model_and_a_stage_one_does() {
    let mut workflow = fixture("full.json");
    assert!(stage_mut(&mut workflow, "implement").get("model").is_none());
    assert!(load(&workflow).is_ok());
    stage_mut(&mut workflow, "implement")["profile"]["model_source"] = json!("stage");
    assert!(refused(&workflow).contains("agent.patch needs a local model"));
}

#[test]
fn profiles_need_the_schema_version() {
    let mut workflow = fixture("full.json");
    workflow
        .as_object_mut()
        .expect("object")
        .remove("schema_version");
    assert!(refused(&workflow).contains("schema_version"));
    workflow["schema_version"] = json!("workflow.v2");
    assert!(refused(&workflow).contains("workflow.v1"));
}

#[test]
fn tools_are_read_only() {
    for bad in [
        "Write",
        "Edit",
        "NotebookEdit",
        "Bash",
        "read",
        "mcp__x",
        "mcp__Bad__t",
        "mcp____t",
        "mcp__srv__",
        "mcp__filesystem__write_file",
        "mcp__shell__exec_command",
        "mcp__filesystem__*",
        "mcp__x__*",
        "mcp__-__run",
        "mcp__molly-engineering__*",
        "mcp__molly-engineering__a-b",
    ] {
        let mut workflow = fixture("full.json");
        stage_mut(&mut workflow, "critique")["profile"]["tools"] = json!([bad]);
        assert!(refused(&workflow).contains("tool"), "{bad} was accepted");
    }
    let mut workflow = fixture("full.json");
    stage_mut(&mut workflow, "critique")["profile"]["tools"] = json!([
        "Read",
        "Glob",
        "Grep",
        "mcp__molly-engineering__molly_engineering_check"
    ]);
    assert!(load(&workflow).is_ok());
    stage_mut(&mut workflow, "critique")["profile"]["tools"] = json!(["Read", "Read"]);
    assert!(refused(&workflow).contains("twice"));
}

#[test]
fn write_paths_are_globs_or_the_authorized_token() {
    for bad in [
        "/etc/x", "../x", "a/./b", "a//b", "a/", "", "a b", "src/\\x", "a\tb", "a\n",
    ] {
        let mut workflow = fixture("full.json");
        stage_mut(&mut workflow, "implement")["profile"]["write_paths"] = json!([bad]);
        assert!(
            refused(&workflow).contains("write path"),
            "{bad:?} was accepted"
        );
    }
    let mut workflow = fixture("full.json");
    stage_mut(&mut workflow, "implement")["profile"]["write_paths"] =
        json!(["src/**", "resources/views/*.php"]);
    assert!(load(&workflow).is_ok());
}

#[test]
fn deterministic_stages_call_no_model() {
    for (id, field, value) in [
        ("retrieve", "tools", json!(["Read"])),
        ("verify", "write_paths", json!(["authorized_files"])),
        ("finalize", "model_source", json!("stage")),
        ("route", "model_source", json!("route")),
    ] {
        let mut workflow = fixture("full.json");
        stage_mut(&mut workflow, id)["profile"][field] = value;
        assert!(
            refused(&workflow).contains("never calls a model"),
            "{id} {field}"
        );
    }
}

#[test]
fn a_stage_with_no_model_has_no_cap_tools_or_schema() {
    for (field, value) in [
        (
            "token_cap",
            json!({"prompt_tokens": 1, "completion_tokens": 1}),
        ),
        ("output_schema", json!("tarpit.review.v1")),
    ] {
        let mut workflow = fixture("full.json");
        stage_mut(&mut workflow, "retrieve")["profile"][field] = value;
        assert!(refused(&workflow).contains("model_source none"), "{field}");
    }
}

#[test]
fn a_token_cap_needs_both_counts_of_at_least_one() {
    let mut workflow = fixture("full.json");
    stage_mut(&mut workflow, "implement")["profile"]["token_cap"] =
        json!({"prompt_tokens": 0, "completion_tokens": 10});
    assert!(refused(&workflow).contains("token_cap"));
    stage_mut(&mut workflow, "implement")["profile"]["token_cap"] = json!({"prompt_tokens": 10});
    assert!(matches!(load(&workflow), Err(WorkflowError::Parse(_))));
}

#[test]
fn every_profile_key_is_required_and_unknown_ones_are_refused() {
    for key in [
        "model_source",
        "tools",
        "write_paths",
        "token_cap",
        "output_schema",
    ] {
        let mut workflow = fixture("full.json");
        stage_mut(&mut workflow, "implement")["profile"]
            .as_object_mut()
            .expect("profile")
            .remove(key);
        assert!(
            matches!(load(&workflow), Err(WorkflowError::Parse(_))),
            "{key}"
        );
    }
    let mut workflow = fixture("full.json");
    stage_mut(&mut workflow, "implement")["profile"]["shell"] = json!(true);
    assert!(matches!(load(&workflow), Err(WorkflowError::Parse(_))));
}

#[test]
fn write_access_is_the_intersection_with_authorized_files() {
    let authorized: Vec<String> = ["src/a.rs", "src/deep/b.rs", "docs/c.md"]
        .map(str::to_owned)
        .to_vec();
    let mut profile = Profile::legacy_patch();
    assert_eq!(profile.writable(&authorized).len(), 3);
    profile.write_paths = vec!["src/**".to_owned(), "other/**".to_owned()];
    assert_eq!(profile.writable(&authorized), ["src/a.rs", "src/deep/b.rs"]);
    assert!(
        !profile.may_write("other/x.rs", &authorized),
        "not authorized"
    );
    profile.write_paths = Vec::new();
    assert!(profile.writable(&authorized).is_empty());
}

#[test]
fn globs_match_like_protected_entries() {
    assert!(glob_matches("src/**", "src/a/b.rs"));
    assert!(glob_matches("src/*.rs", "src/a.rs"));
    assert!(!glob_matches("src/*.rs", "src/a/b.rs"));
    assert!(glob_matches("**/b.rs", "src/a/b.rs"));
    assert!(glob_matches("a.rs", "a.rs"));
    assert!(!glob_matches("a.rs", "b.rs"));
    assert!(glob_matches("src/*", "src/lib.rs"));
    assert!(!glob_matches("src/*", "src"));
}

#[test]
fn the_loops_loader_refuses_every_workflow_v1_feature() {
    let refuses = |value: &Value, what: &str| {
        let error = load_workflow(value.to_string().as_bytes()).expect_err(what);
        assert!(
            error.to_string().contains(what) || error.to_string().contains("workflow.v1"),
            "{what}: {error}"
        );
    };
    let mut minimal = fixture("minimal.json");
    assert!(load_workflow(minimal.to_string().as_bytes()).is_ok());
    for inference in ["claude", "mixed"] {
        minimal["runtime"]["inference"] = json!(inference);
        refuses(&minimal, inference);
    }
    minimal["runtime"]["inference"] = json!("local-only");
    minimal["runtime"]["providers"] = json!(["ollama"]);
    refuses(&minimal, "providers");
    minimal["runtime"]
        .as_object_mut()
        .expect("o")
        .remove("providers");
    minimal["schema_version"] = json!("workflow.v1");
    refuses(&minimal, "schema_version");
    minimal.as_object_mut().expect("o").remove("schema_version");
    minimal["budget"] = json!({"attempts_per_task": 3, "attempts_per_fingerprint": 3});
    refuses(&minimal, "budget");
    minimal.as_object_mut().expect("o").remove("budget");

    let full = fixture("full.json");
    refuses(&full, "mixed");
    // A local-only file with a profile, then with a new stage type.
    let mut local = fixture("full.json");
    local["runtime"]["inference"] = json!("local-only");
    local["runtime"]["providers"] = json!(["ollama"]);
    for id in ["implement", "repair"] {
        let stage = stage_mut(&mut local, id);
        stage["profile"]["model_source"] = json!("stage");
        stage["model"] = json!("qwen3-coder:30b");
    }
    assert!(load(&local).is_ok(), "valid under workflow.v1");
    refuses(&local, "providers");
    local["runtime"]
        .as_object_mut()
        .expect("o")
        .remove("providers");
    local.as_object_mut().expect("o").remove("schema_version");
    let error = load_workflow(local.to_string().as_bytes()).expect_err("refused");
    assert!(matches!(error, WorkflowError::Policy(_)), "{error}");
}

#[test]
fn a_stage_type_added_by_workflow_v1_is_refused_by_the_loops_loader() {
    let mut workflow = fixture("minimal.json");
    workflow["stages"]
        .as_array_mut()
        .expect("stages")
        .insert(1, json!({"id": "route", "uses": "route.select"}));
    let error = load_workflow(workflow.to_string().as_bytes()).expect_err("refused");
    assert!(error.to_string().contains("route.select"), "{error}");
    assert!(load_workflow_v1(workflow.to_string().as_bytes()).is_ok());
}

#[test]
fn an_unsupported_workflow_is_refused_by_name_before_any_run() {
    let full = load(&fixture("full.json")).expect("loads");
    let today = LoopCaps::today();
    assert_eq!(
        full.require_supported(&today),
        Err("inference_not_wired:mixed".to_owned())
    );
    let inferences = [
        molly_run::workflow::Inference::LocalOnly,
        molly_run::workflow::Inference::Mixed,
    ];
    let stages = [
        "graph.retrieve",
        "agent.patch",
        "verification.independent",
        "agent.repair",
        "evidence.finalize",
        "route.select",
    ];
    let caps = LoopCaps {
        stages: &stages,
        inferences: &inferences,
        route: true,
        profiles: true,
    };
    assert_eq!(
        full.require_supported(&caps),
        Err("stage_not_wired:tarpit.baseline".to_owned())
    );
    let all: Vec<&str> = full.stages.iter().map(|s| s.uses.as_str()).collect();
    let caps = LoopCaps {
        stages: &all,
        ..caps
    };
    assert_eq!(full.require_supported(&caps), Ok(()));
    let caps = LoopCaps {
        profiles: false,
        ..caps
    };
    assert_eq!(
        full.require_supported(&caps),
        Err("profile_not_wired:retrieve".to_owned())
    );
    let caps = LoopCaps {
        profiles: true,
        route: false,
        ..caps
    };
    assert_eq!(
        full.require_supported(&caps),
        Err("profile_not_wired:implement".to_owned())
    );
    let plain = load_workflow(
        &std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml"))
            .expect("workflow"),
    )
    .expect("loads");
    assert_eq!(plain.require_supported(&today), Ok(()));
}

#[test]
fn a_pathological_glob_matches_in_polynomial_time() {
    let pattern = format!("{}x", "**/".repeat(30));
    let path = vec!["a"; 40].join("/");
    let started = std::time::Instant::now();
    assert!(!glob_matches(&pattern, &path));
    assert!(glob_matches(&pattern, &format!("{path}/x")));
    assert!(glob_matches("**/**/a", "a"));
    assert!(started.elapsed() < std::time::Duration::from_millis(500));
}

#[test]
fn incoherent_profiles_are_refused() {
    let cases: [(&str, &str, Value, &str); 6] = [
        (
            "implement",
            "model_source",
            json!("none"),
            "model_source none",
        ),
        (
            "implement",
            "output_schema",
            json!("tarpit.review.v1"),
            "molly.patch.v1",
        ),
        (
            "critique",
            "write_paths",
            json!(["authorized_files"]),
            "write_paths must be empty",
        ),
        (
            "baseline",
            "model_source",
            json!("none"),
            "model_source none",
        ),
        ("repair", "output_schema", json!("none"), "molly.patch.v1"),
        ("baseline", "model_source", json!("stage"), "x"),
    ];
    for (id, field, value, reason) in cases {
        let mut workflow = fixture("full.json");
        let stage = stage_mut(&mut workflow, id);
        stage["profile"][field] = value;
        if reason == "x" {
            stage.as_object_mut().expect("o").remove("model");
            assert!(refused(&workflow).contains("non-empty model"));
        } else {
            let message = refused(&workflow);
            assert!(
                message.contains(reason)
                    || message.contains("model_source none")
                    || message.contains("needs a local model")
                    || message.contains("calls a model"),
                "{id} {field}: {message}"
            );
        }
    }
    let mut workflow = fixture("full.json");
    stage_mut(&mut workflow, "retrieve")["model"] = json!("qwen3-coder:30b");
    assert!(refused(&workflow).contains("carries no model"));
}

#[test]
fn budget_when_and_retry_to_are_checked_at_load() {
    let mut workflow = fixture("full.json");
    assert_eq!(workflow_budget(&workflow), (3, 3), "absent means 3 and 3");
    for (task, fingerprint, ok) in [(1, 10, true), (0, 3, false), (3, 11, false)] {
        workflow["budget"] =
            json!({"attempts_per_task": task, "attempts_per_fingerprint": fingerprint});
        assert_eq!(load(&workflow).is_ok(), ok, "{task} {fingerprint}");
    }
    workflow["budget"] = json!({"attempts_per_task": 3});
    assert!(matches!(load(&workflow), Err(WorkflowError::Parse(_))));
    workflow.as_object_mut().expect("object").remove("budget");

    for when in [
        "none",
        "always",
        "verification.failed",
        "verification.passed",
    ] {
        stage_mut(&mut workflow, "repair")["when"] = json!(when);
        assert!(load(&workflow).is_ok(), "{when}");
    }
    stage_mut(&mut workflow, "repair")["when"] = json!("verification.fail");
    assert!(refused(&workflow).contains("verification.fail"));
    stage_mut(&mut workflow, "repair")["when"] = json!("verification.failed");

    stage_mut(&mut workflow, "repair")["retry_to"] = json!("retrieve");
    assert!(refused(&workflow).contains("graph.retrieve"));
    stage_mut(&mut workflow, "repair")["retry_to"] = json!("implement");
    assert!(load(&workflow).is_ok());
}

fn workflow_budget(value: &Value) -> (usize, usize) {
    let limits = load(value).expect("loads").budget_limits();
    (limits.attempts_per_task, limits.attempts_per_fingerprint)
}

fn legacy_workflow() -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/m1/workflow.yaml"),
    )
    .expect("workflow")
}

#[test]
fn the_loops_loader_accepts_what_base_accepted() {
    // Base took any `when` text and a retry_to naming any stage.
    let text = legacy_workflow()
        .replace("when: verification.failed", "when: verification.fail")
        .replace("retry_to: verify", "retry_to: inspect");
    assert!(text.contains("verification.fail,") && text.contains("retry_to: inspect"));
    let workflow = load_workflow(text.as_bytes()).expect("base accepted it");
    assert_eq!(
        workflow
            .stage("agent.repair")
            .and_then(|s| s.when.as_deref()),
        Some("verification.fail")
    );
    // A model on graph.retrieve was accepted too.
    let text = legacy_workflow().replace(
        "{ id: inspect, uses: graph.retrieve }",
        "{ id: inspect, uses: graph.retrieve, model: \"x\" }",
    );
    assert!(load_workflow(text.as_bytes()).is_ok());
    // workflow.v1 refuses all three.
    for text in [
        legacy_workflow().replace("when: verification.failed", "when: verification.fail"),
        legacy_workflow().replace("retry_to: verify", "retry_to: inspect"),
        legacy_workflow().replace(
            "{ id: inspect, uses: graph.retrieve }",
            "{ id: inspect, uses: graph.retrieve, model: \"x\" }",
        ),
    ] {
        assert!(matches!(
            load_workflow_v1(text.as_bytes()),
            Err(WorkflowError::Policy(_))
        ));
    }
}

#[test]
fn a_deterministic_stage_carries_no_model_even_without_a_profile() {
    let mut workflow = fixture("minimal.json");
    stage_mut(&mut workflow, "retrieve")["model"] = json!("qwen3-coder:30b");
    assert!(refused(&workflow).contains("carries no model"));
}

#[test]
fn max_file_bytes_is_a_v1_setting_with_a_default() {
    let mut workflow = fixture("full.json");
    assert_eq!(load(&workflow).expect("loads").max_file_bytes(), 65_536);
    workflow["runtime"]["max_file_bytes"] = json!(1000);
    assert_eq!(load(&workflow).expect("loads").max_file_bytes(), 1000);
    for bad in [0, 1_048_577] {
        workflow["runtime"]["max_file_bytes"] = json!(bad);
        assert!(refused(&workflow).contains("max_file_bytes"));
    }
    let mut minimal = fixture("minimal.json");
    minimal["runtime"]["max_file_bytes"] = json!(1000);
    assert!(
        load_workflow(minimal.to_string().as_bytes()).is_err(),
        "the loop's loader refuses it"
    );
}
