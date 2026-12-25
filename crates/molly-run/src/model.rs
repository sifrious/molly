//! The local model's client: one request to Ollama on a loopback address, and what its
//! errors say.

use std::time::Instant;

use molly_redaction::Redactor;
use serde_json::{Value, json};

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

/// Load the model before the first prompt. Gives the journal entry about it.
pub(crate) fn warm(url: &str, workflow: &Workflow) -> Value {
    let (result, ms) = timed(url, workflow, "", true);
    match result {
        Ok(_) => json!({"phase": "warmup", "request_ms": ms}),
        Err(error) => json!({"phase": "warmup", "request_ms": ms, "error": error}),
    }
}

/// Send one prompt to the model. Gives the reply as the journal keeps it.
pub(crate) fn ask(url: &str, workflow: &Workflow, prompt: &str) -> Value {
    let (result, ms) = timed(url, workflow, prompt, false);
    match result {
        Ok(answer) => json!({
            "response": answer["response"],
            "prompt_tokens": answer["prompt_eval_count"],
            "completion_tokens": answer["eval_count"],
            "total_duration_ns": answer["total_duration"],
            "request_ms": ms,
        }),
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

/// How long Ollama may take to list its models. Listing loads no model.
const LIST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// What the endpoint says about the model of a workflow, before a run asks it anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Listed {
    /// `/api/tags` lists the model.
    Installed,
    /// `/api/tags` lists the models of Ollama, and this one is not among them.
    Missing,
    /// The endpoint gives no list at `/api/tags`, like a scripted model that only answers
    /// `/api/generate`. Nobody knows then, and the first request tells.
    NoList,
    /// Nothing answered at the endpoint, with what went wrong. The text has no URL, because a URL
    /// can hold a password.
    Unreachable(String),
}

/// Ask Ollama at `url` whether it has `model`, with `GET /api/tags`. This loads no model and
/// costs no token.
pub(crate) fn listed(url: &str, model: &str) -> Listed {
    if check_local_model_url(url).is_err() {
        return Listed::Unreachable("the address is not http:// on a loopback address".to_owned());
    }
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(LIST_TIMEOUT)
        .build();
    let response = match agent.get(&format!("{url}/api/tags")).call() {
        Ok(response) => response,
        Err(ureq::Error::Status(..)) => return Listed::NoList,
        Err(ureq::Error::Transport(transport)) => {
            let mut said = transport.kind().to_string();
            if let Some(cause) = std::error::Error::source(&transport) {
                said = format!("{said}: {cause}");
            }
            return Listed::Unreachable(said);
        }
    };
    let Ok(list) = response.into_json::<Value>() else {
        return Listed::NoList;
    };
    let Some(models) = list["models"].as_array() else {
        return Listed::NoList;
    };
    let wanted = tagged(model);
    let named = |entry: &Value| {
        ["name", "model"].iter().any(|key| {
            entry[*key]
                .as_str()
                .is_some_and(|name| tagged(name) == wanted)
        })
    };
    if models.iter().any(named) {
        Listed::Installed
    } else {
        Listed::Missing
    }
}

/// A model name with its tag. Ollama gives a name without one the tag `latest`.
fn tagged(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    if last.contains(':') {
        name.to_owned()
    } else {
        format!("{name}:latest")
    }
}

#[cfg(test)]
mod tests;
