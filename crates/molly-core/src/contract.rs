//! The `molly-core/1` contract: one JSON request envelope in, one JSON result envelope out.
//!
//! Schemas live in `resources/contracts/molly-core/`. A caller sends a request to
//! `molly-core call` on stdin and reads the result from stdout. The exit code is 0 only
//! when `status` is `ok`, 1 for `error` and 3 for `unsupported`. An unknown capability is
//! `unsupported`, never a silent pass.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use molly_redaction::{DotenvError, EnvPair, Redactor, WorkspaceEnv, read_workspace_env};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const CONTRACT: &str = "molly-core/1";
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

const LINE_COUNT_CORPUS: &[u8] =
    include_bytes!("../../../resources/parity/line-classifier/expected.json");
const REDACTION_CORPUS: &[u8] = include_bytes!("../../../resources/parity/redaction/expected.json");

/// A capability the binary serves, and the parity corpus it was built against.
struct Capability {
    id: &'static str,
    corpus: &'static str,
    corpus_bytes: &'static [u8],
}

const CAPABILITIES: &[Capability] = &[
    Capability {
        id: "clever.line-count",
        corpus: "resources/parity/line-classifier/expected.json",
        corpus_bytes: LINE_COUNT_CORPUS,
    },
    Capability {
        id: "redaction.redact",
        corpus: "resources/parity/redaction/expected.json",
        corpus_bytes: REDACTION_CORPUS,
    },
];

/// How a call ended; the process exit code follows from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Error,
    Unsupported,
}

impl Status {
    #[must_use]
    pub fn exit_code(self) -> u8 {
        match self {
            Status::Ok => 0,
            Status::Error => 1,
            Status::Unsupported => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Error => "error",
            Status::Unsupported => "unsupported",
        }
    }
}

/// The `capabilities --json` document.
#[must_use]
pub fn capabilities() -> Value {
    let mut capabilities: Vec<Value> = CAPABILITIES
        .iter()
        .map(|capability| {
            json!({
                "id": capability.id,
                "corpus": capability.corpus,
                "corpus_sha256": format!("{:x}", Sha256::digest(capability.corpus_bytes)),
            })
        })
        .collect();

    // Read-only commands served outside the call contract (MME-9853). They are listed in
    // the same capability shape, naming the corpus that describes their request and output.
    let corpus_sha256 = format!("{:x}", Sha256::digest(crate::knowledge_cli::CLI_CORPUS));
    for id in ["knowledge.pack", "ask"] {
        capabilities.push(json!({
            "id": id,
            "corpus": "crates/molly-core/contracts/knowledge-cli.json",
            "corpus_sha256": corpus_sha256,
        }));
    }

    // Merry's message turns (wave 2, I3) start only when this says 1. `molly-core turn` is not
    // built yet, so it says 0 and names why.
    json!({
        "contract": CONTRACT,
        "core_version": CORE_VERSION,
        "capabilities": capabilities,
        "message_turn": 0,
        // `run` obeys MOLLY_PROVIDERS. An older binary ignores the variable and has no key.
        "provider_allow_list": 1,
        // `loop check` and `loop next` answer. An older binary has no key and exits 2.
        "loop_records": 1,
        // `run --loop` lets the loop's records decide first. An older binary exits 2 on it.
        "loop_run": 1,
        // `run` takes a hand-off with `shared_task` (handoff 1.2). An older binary refuses it.
        "shared_task": 1,
        // The real path of the gate folder `run` reads (`~/.molly/gate` of this account).
        // Merry compares it with the folder it audits and hands nothing off when they differ.
        "gate_home": molly_gate::gate::this_users_gate_home()
            .map(|home| home.to_string_lossy().into_owned()),
        "unsupported": {"message_turn": TURN_UNSUPPORTED},
    })
}

/// Why `molly-core turn` refuses every request: the command, its read-only profile and its
/// result file are not built (`docs/rust/wave2/requests/molly-to-merry.md`).
pub const TURN_UNSUPPORTED: &str = "turn_not_built";

/// Answer one request envelope given as raw stdin bytes.
#[must_use]
pub fn call(request: &[u8]) -> (Status, Value) {
    let request: Value = match serde_json::from_slice(request) {
        Ok(request) => request,
        Err(error) => {
            return failure(
                None,
                "request_invalid",
                &format!("The request is not valid JSON: {error}."),
            );
        }
    };

    let Some(envelope) = request.as_object() else {
        return failure(
            None,
            "request_invalid",
            "The request must be a JSON object.",
        );
    };

    let capability = envelope.get("capability").and_then(Value::as_str);

    if envelope.get("contract").and_then(Value::as_str) != Some(CONTRACT) {
        return failure(
            capability.filter(|name| CAPABILITIES.iter().any(|served| served.id == *name)),
            "contract_mismatch",
            &format!("This binary speaks {CONTRACT}."),
        );
    }

    let Some(capability) = capability.filter(|name| !name.is_empty()) else {
        return failure(None, "request_invalid", "The request needs a capability.");
    };

    let Some(input) = envelope.get("input").and_then(Value::as_object) else {
        return failure(
            CAPABILITIES
                .iter()
                .any(|served| served.id == capability)
                .then_some(capability),
            "request_invalid",
            "The request needs an input object.",
        );
    };

    match capability {
        "clever.line-count" => line_count(input),
        "redaction.redact" => redact(input),
        // The caller's capability id is not echoed back: it is caller text.
        _ => (
            Status::Unsupported,
            result(
                Status::Unsupported,
                None,
                Value::Null,
                json!({"code": "capability_unsupported", "message": "This binary does not serve that capability. See capabilities --json."}),
            ),
        ),
    }
}

fn line_count(input: &Map<String, Value>) -> (Status, Value) {
    let capability = Some("clever.line-count");
    let fields: Vec<&str> = input.keys().map(String::as_str).collect();

    if fields
        .iter()
        .any(|name| !matches!(*name, "profile" | "contents_base64"))
    {
        return failure(
            capability,
            "input_invalid",
            "Input accepts only profile and contents_base64.",
        );
    }

    let Some(profile) = input
        .get("profile")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
    else {
        return failure(capability, "input_invalid", "Input needs a profile string.");
    };

    let Some(encoded) = input.get("contents_base64").and_then(Value::as_str) else {
        return failure(
            capability,
            "input_invalid",
            "Input needs a contents_base64 string.",
        );
    };

    let Ok(contents) = STANDARD.decode(encoded) else {
        return failure(
            capability,
            "input_invalid",
            "contents_base64 is not valid base64.",
        );
    };

    let counts = molly_complexity::count_lines(&contents, profile);

    (
        Status::Ok,
        result(
            Status::Ok,
            capability,
            json!({"code": counts.code, "comment": counts.comment, "blank": counts.blank}),
            Value::Null,
        ),
    )
}

/// `redaction.redact`: redact a string, a JSON value or a settings snapshot.
///
/// The caller sends the environment pairs PHP would read (`getenv()`, `$_ENV`, `$_SERVER`,
/// in that order) so the answer does not depend on this process's own environment. A
/// workspace `.env` that uses a form this port cannot resolve is `unsupported`, so the
/// caller falls back to PHP rather than getting a weaker redaction.
fn redact(input: &Map<String, Value>) -> (Status, Value) {
    let capability = Some("redaction.redact");

    if input.keys().any(|name| {
        !matches!(
            name.as_str(),
            "mode" | "value" | "environment" | "workspace"
        )
    }) {
        return failure(
            capability,
            "input_invalid",
            "Input accepts only mode, value, environment and workspace.",
        );
    }

    let mode = input
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or_default();

    if !matches!(mode, "text" | "value" | "settings") {
        return failure(
            capability,
            "input_invalid",
            "Input needs a mode of text, value or settings.",
        );
    }

    let Some(value) = input.get("value") else {
        return failure(capability, "input_invalid", "Input needs a value.");
    };

    let Some(pairs) = input.get("environment").and_then(Value::as_array) else {
        return failure(
            capability,
            "input_invalid",
            "Input needs an environment array.",
        );
    };

    let mut environment: Vec<EnvPair> = Vec::with_capacity(pairs.len());

    for pair in pairs {
        let name = pair.get("name").and_then(Value::as_str);
        let value = pair.get("value").and_then(Value::as_str);

        let (Some(name), Some(value)) = (name, value) else {
            return failure(
                capability,
                "input_invalid",
                "Each environment entry needs a name and a value string.",
            );
        };

        environment.push((name.to_owned(), value.as_bytes().to_vec()));
    }

    let workspace = match input.get("workspace") {
        None | Some(Value::Null) => None,
        Some(Value::String(path)) => Some(path.as_str()),
        Some(_) => {
            return failure(
                capability,
                "input_invalid",
                "workspace must be a string or null.",
            );
        }
    };

    let workspace_environment = match read_workspace_env(workspace.map(Path::new)) {
        Ok(environment) => environment,
        Err(DotenvError::Unsupported(form)) => {
            return (
                Status::Unsupported,
                result(
                    Status::Unsupported,
                    capability,
                    Value::Null,
                    json!({"code": "dotenv_unsupported", "message": format!("The workspace .env uses {form}, which molly-core does not resolve.")}),
                ),
            );
        }
        Err(DotenvError::Invalid) => WorkspaceEnv::Invalid,
    };

    let redactor = Redactor::new(&environment, &workspace_environment);

    let redacted = if mode == "text" {
        let Some(text) = value.as_str() else {
            return failure(
                capability,
                "input_invalid",
                "Text mode needs a string value.",
            );
        };

        Value::String(String::from_utf8_lossy(&redactor.text(text.as_bytes())).into_owned())
    } else if mode == "value" {
        redactor.value(value)
    } else {
        redactor.settings(value)
    };

    (
        Status::Ok,
        result(
            Status::Ok,
            capability,
            json!({"value": redacted}),
            Value::Null,
        ),
    )
}

fn failure(capability: Option<&str>, code: &str, message: &str) -> (Status, Value) {
    (
        Status::Error,
        result(
            Status::Error,
            capability,
            Value::Null,
            json!({"code": code, "message": message}),
        ),
    )
}

fn result(status: Status, capability: Option<&str>, output: Value, error: Value) -> Value {
    json!({
        "contract": CONTRACT,
        "core_version": CORE_VERSION,
        "capability": capability,
        "status": status.name(),
        "output": output,
        "error": error,
    })
}
