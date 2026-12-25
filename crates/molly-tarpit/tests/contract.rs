//! The baseline's route input against `contracts/wave0`: `route.schema.json`'s
//! `inputs.tarpit_baseline`, with `common.schema.json`'s `tarpit_finding`, and the workflow stage
//! types and reply schema the contract names for Tarpit.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use jsonschema::{Retrieve, Uri};
use molly_tarpit::provider::{
    Availability, Provider, ProviderError, ProviderKind, Reply, Request, Tier, Usage,
};
use molly_tarpit::{Framing, NoCache, Reviewer, baseline};
use serde_json::{Value, json};

fn wave0(path: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/wave0")
        .join(path);
    serde_json::from_slice(&std::fs::read(&path).expect("contract file")).expect("JSON")
}

/// Serves the wave 0 schemas from disk by their `$id`; nothing is fetched.
struct Schemas;

impl Retrieve for Schemas {
    fn retrieve(
        &self,
        uri: &Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let prefix = "https://github.com/sifrious/molly/contracts/wave0/schemas/";
        let name = uri
            .as_str()
            .strip_prefix(prefix)
            .ok_or_else(|| format!("not a wave 0 schema: {uri}"))?;
        Ok(wave0(&format!("schemas/{name}")))
    }
}

fn route_validator() -> jsonschema::Validator {
    jsonschema::options()
        .with_retriever(Schemas)
        .build(&wave0("schemas/route.schema.json"))
        .expect("route schema compiles")
}

struct Scripted(Mutex<Vec<String>>);

impl Provider for Scripted {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Ollama
    }
    fn availability(&self, _model: &str) -> Availability {
        Availability::Ready
    }
    fn warm(&self, _model: &str, _keep_alive: Option<i64>) -> Result<(), ProviderError> {
        Ok(())
    }
    fn ask(&self, _request: &Request) -> Result<Reply, ProviderError> {
        Ok(Reply {
            text: self
                .0
                .lock()
                .unwrap()
                .pop()
                .ok_or(ProviderError::Interrupted)?,
            model: "fake".into(),
            usage: Usage::default(),
            request_ms: 0,
            total_duration_ns: None,
            cost_usd: None,
            truncated: false,
        })
    }
}

fn baseline_input(reply: &str) -> Value {
    let provider = Scripted(Mutex::new(vec![reply.to_owned()]));
    let reviewer = Reviewer {
        provider: &provider,
        tier: Tier::Local,
        model: "qwen".into(),
        framing: Framing::Chat,
        max_output_tokens: 2048,
        max_prompt_tokens: None,
        timeout: Duration::from_secs(5),
        cache: &NoCache,
    };
    let receipt = baseline(
        &reviewer,
        &[("app/Weight.php".into(), b"<?php\n$a = 1;\n".to_vec())],
    );
    receipt.route_input(Some(&"b".repeat(64)))
}

fn with_baseline(fixture: &str, tarpit: Value) -> Value {
    let mut route = wave0(fixture);
    route["inputs"]["tarpit_baseline"] = tarpit;
    route
}

#[test]
fn route_fixtures_validate_before_substitution() {
    let validator = route_validator();
    for fixture in [
        "full",
        "minimal",
        "parity",
        "five-files",
        "refused-missing-baseline",
    ] {
        let route = wave0(&format!("fixtures/route/{fixture}.json"));
        assert!(validator.is_valid(&route), "{fixture}");
    }
}

#[test]
fn every_baseline_outcome_fits_route_json() {
    let validator = route_validator();
    let mut checks = serde_json::Map::new();
    for code in ["A", "B", "C", "D", "E", "F", "G"] {
        checks.insert(
            code.into(),
            json!({"status": "clean", "evidence": "Read it."}),
        );
    }
    let clean = json!({"checks": checks, "findings": []}).to_string();
    checks.insert(
        "A".into(),
        json!({"status": "findings", "evidence": "Line 2."}),
    );
    let accidental = json!({"checks": checks, "findings": [{
        "code": "A", "classification": "accidental", "severity": "blocking", "path": "app/Weight.php",
        "line": 2, "problem": "Stored.", "recommendation": "Derive.", "observations": []
    }]})
    .to_string();

    for (reply, status) in [
        (clean.as_str(), "clean"),
        (accidental.as_str(), "accidental_found"),
        ("{}", "missing"),
    ] {
        let input = baseline_input(reply);
        assert_eq!(input["status"], status);
        for fixture in [
            "fixtures/route/full.json",
            "fixtures/route/refused-missing-baseline.json",
        ] {
            let route = with_baseline(fixture, input.clone());
            let errors: Vec<String> = validator
                .iter_errors(&route)
                .map(|e| e.to_string())
                .collect();
            assert!(errors.is_empty(), "{status} in {fixture}: {errors:?}");
        }
    }
}

#[test]
fn the_workflow_contract_names_tarpit_stages_and_reply_schema() {
    let text = wave0("schemas/workflow.schema.json").to_string();
    for name in [
        "\"tarpit.baseline\"",
        "\"tarpit.delta\"",
        "\"tarpit.review.v1\"",
    ] {
        assert!(text.contains(name), "{name}");
    }
}
