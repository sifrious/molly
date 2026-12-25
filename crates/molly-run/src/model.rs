//! The local model's client: one request to Ollama on a loopback address, what it says it
//! consumed, and what its errors say.
//!
//! Every model call is measured twice. [`request`] measures the exact prompt before it is sent,
//! so a call that a crash interrupts still has its size and logical tokens. [`ask`] and [`warm`]
//! keep each counter that Ollama reported after it answered, and `null` for each one it left out.

use std::time::Instant;

use molly_redaction::Redactor;
use molly_verify::sha256_hex;
use serde_json::{Map, Value, json};

use crate::durable::elapsed_ms;
use crate::{RunError, Workflow, local_url};

/// The workflow says `inference: local-only`, so the model endpoint must be plain HTTP on
/// a loopback address: `127.0.0.0/8`, `[::1]` or `localhost`. Nothing else is contacted.
///
/// # Errors
///
/// The message does not repeat the URL, because a URL can hold a password or a token.
///
/// Returns [`RunError::Task`] for any other scheme or host.
pub fn check_local_model_url(url: &str) -> Result<(), RunError> {
    if local_url::is_loopback_http(url) {
        Ok(())
    } else {
        Err(RunError::Task(
            "local_only: the model endpoint (--ollama) must be http:// on a loopback address (127.0.0.1, [::1] or localhost)".to_string(),
        ))
    }
}

/// Default seconds allowed for one model request, when the stage sets no
/// `request_timeout_s`.
pub const DEFAULT_REQUEST_TIMEOUT_S: u64 = 600;

/// The rule that counts a prompt's logical input tokens. Molly has no offline copy of a local
/// model's tokenizer, so the count is an estimate: one token for every four bytes of UTF-8, rounded
/// up. The context pack budgets its files with the same rule.
pub const TOKENIZER: &str = "utf8_bytes_div_4_ceil_v1";

/// What is known about a model call before it is sent: the provider, the size, digest and
/// logical input tokens of the exact prompt, and the cost. The endpoint is Ollama on a loopback
/// address (see [`check_local_model_url`]), so the call bills nothing. The model name comes from
/// the workflow and is not copied into the journal, where nothing redacts it.
///
/// The same prompt always has the same measurements, whatever Ollama has cached.
#[must_use]
pub fn request(prompt: &str) -> Value {
    json!({
        "provider": "ollama",
        "prompt_bytes": prompt.len(),
        "prompt_chars": prompt.chars().count(),
        "prompt_sha256": sha256_hex(prompt.as_bytes()),
        "logical_input_tokens": prompt.len().div_ceil(4),
        "logical_input_tokens_kind": "estimate",
        "tokenizer": TOKENIZER,
        "billed_cost_usd": 0.0,
        "billed_cost_status": "local_zero",
    })
}

/// A counter from Ollama's answer, `null` when Ollama did not report it as a whole number.
fn counter(answer: &Value, name: &str) -> Value {
    answer[name].as_u64().map_or(Value::Null, Value::from)
}

/// What Ollama says one call consumed, under Molly's names. `prompt_tokens_evaluated` is
/// `prompt_eval_count`: the prompt tokens Ollama evaluated, which leaves out a prefix it reused
/// from its cache. `prompt_tokens_cached` is `prompt_eval_cached_count`, which only some versions
/// report. Neither is added to the other or derived from the logical input tokens.
fn usage(answer: &Value) -> Map<String, Value> {
    let mut usage = Map::new();
    for (name, from) in [
        ("prompt_tokens_evaluated", "prompt_eval_count"),
        ("prompt_tokens_cached", "prompt_eval_cached_count"),
        ("completion_tokens", "eval_count"),
        ("total_duration_ns", "total_duration"),
        ("load_duration_ns", "load_duration"),
        ("prompt_eval_duration_ns", "prompt_eval_duration"),
        ("eval_duration_ns", "eval_duration"),
    ] {
        usage.insert(name.to_owned(), counter(answer, from));
    }
    usage.insert(
        "done_reason".to_owned(),
        answer["done_reason"]
            .as_str()
            .map_or(Value::Null, Value::from),
    );
    usage
}

/// The JSON body of one `/api/generate` request. `keep_alive` is sent only when the
/// workflow sets it, so Ollama's own default applies otherwise.
fn generate_body(model: &str, prompt: &str, keep_alive: Option<i64>, warmup: bool) -> Value {
    let mut body =
        json!({"model": model, "prompt": prompt, "stream": false, "options": {"temperature": 0}});
    if warmup {
        body["options"]["num_predict"] = json!(1);
    }
    if let Some(keep_alive) = keep_alive {
        body["keep_alive"] = json!(keep_alive);
    }
    body
}

/// The message for a failed `/api/generate` request. Ollama answers 404 for a model it
/// does not have, so that case names the model and the command that fixes it.
fn request_error(model: &str, error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(404, _) => {
            format!(
                "model `{model}` is not installed in Ollama (status code 404); run `ollama pull {model}`"
            )
        }
        other => other.to_string(),
    }
}

/// Load the model before the first prompt. Gives the journal entry about it: how long it took,
/// the error or what Ollama reported, and the empty prompt it sent.
pub(crate) fn warm(url: &str, workflow: &Workflow) -> Value {
    let (result, ms) = timed(url, workflow, "", true);
    let mut entry = json!({"phase": "warmup", "request_ms": ms});
    if let Err(error) = &result {
        entry["error"] = json!(error);
    }
    entry["request"] = request("");
    if let (Ok(answer), Value::Object(fields)) = (&result, &mut entry) {
        fields.extend(usage(answer));
    }
    entry
}

/// Send one prompt to the model. Gives the reply as the journal keeps it. `prompt_tokens` is the
/// name that schema 1 gave `prompt_tokens_evaluated`; both hold Ollama's `prompt_eval_count`.
pub(crate) fn ask(url: &str, workflow: &Workflow, prompt: &str) -> Value {
    let (result, ms) = timed(url, workflow, prompt, false);
    match result {
        Ok(answer) => {
            let usage = usage(&answer);
            let mut reply = json!({
                "response": answer["response"],
                "prompt_tokens": usage["prompt_tokens_evaluated"],
                "completion_tokens": usage["completion_tokens"],
                "total_duration_ns": usage["total_duration_ns"],
                "request_ms": ms,
            });
            if let Value::Object(fields) = &mut reply {
                // The three that schema 1 already had keep their place.
                fields.extend(usage);
            }
            reply
        }
        Err(error) => json!({"error": error, "request_ms": ms}),
    }
}

/// Time one `/api/generate` call. The error is redacted here, before anything can store
/// it, so a journal entry never sees the raw text.
fn timed(
    url: &str,
    workflow: &Workflow,
    prompt: &str,
    warmup: bool,
) -> (Result<Value, String>, u64) {
    let start = Instant::now();
    let result = ollama(
        url,
        workflow.model(),
        prompt,
        workflow.request_timeout_s(),
        workflow.keep_alive(),
        warmup,
    );
    let ms = elapsed_ms(start);
    let result = result.map_err(|error| {
        let redactor = Redactor::of_process();
        redactor.text(error.as_bytes()).escape_ascii().to_string()
    });
    (result, ms)
}

fn ollama(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_s: u64,
    keep_alive: Option<i64>,
    warmup: bool,
) -> Result<Value, String> {
    check_local_model_url(url).map_err(|error| error.to_string())?;
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let response = agent
        .post(&format!("{url}/api/generate"))
        .timeout(std::time::Duration::from_secs(timeout_s))
        .send_json(generate_body(model, prompt, keep_alive, warmup))
        .map_err(|error| request_error(model, error))?;

    response
        .into_json::<Value>()
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
