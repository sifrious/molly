//! The `molly-core/1` contract: one JSON request envelope in, one JSON result envelope out.
//!
//! Schemas live in `resources/contracts/molly-core/`. A caller sends a request to
//! `molly-core call` on stdin and reads the result from stdout. The exit code is 0 only
//! when `status` is `ok`, 1 for `error` and 3 for `unsupported`. An unknown capability is
//! `unsupported`, never a silent pass.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const CONTRACT: &str = "molly-core/1";
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

const LINE_COUNT_CORPUS: &[u8] =
    include_bytes!("../../../resources/parity/line-classifier/expected.json");

/// A capability the binary serves, and the parity corpus it was built against.
struct Capability {
    id: &'static str,
    corpus: &'static str,
    corpus_bytes: &'static [u8],
}

const CAPABILITIES: &[Capability] = &[Capability {
    id: "clever.line-count",
    corpus: "resources/parity/line-classifier/expected.json",
    corpus_bytes: LINE_COUNT_CORPUS,
}];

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
    let capabilities: Vec<Value> = CAPABILITIES
        .iter()
        .map(|capability| {
            json!({
                "id": capability.id,
                "corpus": capability.corpus,
                "corpus_sha256": format!("{:x}", Sha256::digest(capability.corpus_bytes)),
            })
        })
        .collect();

    json!({
        "contract": CONTRACT,
        "core_version": CORE_VERSION,
        "capabilities": capabilities,
    })
}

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
            capability,
            "contract_mismatch",
            &format!("This binary speaks {CONTRACT}."),
        );
    }

    let Some(capability) = capability.filter(|name| !name.is_empty()) else {
        return failure(None, "request_invalid", "The request needs a capability.");
    };

    let Some(input) = envelope.get("input").and_then(Value::as_object) else {
        return failure(
            Some(capability),
            "request_invalid",
            "The request needs an input object.",
        );
    };

    match capability {
        "clever.line-count" => line_count(input),
        other => (
            Status::Unsupported,
            result(
                Status::Unsupported,
                Some(other),
                Value::Null,
                json!({"code": "capability_unsupported", "message": format!("This binary does not serve {other}.")}),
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
