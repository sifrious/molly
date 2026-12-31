//! The local model's client: one request to Ollama on a loopback address, what it says it
//! consumed, and what its errors say.
//!
//! Every model call is measured twice. [`request`] measures the exact prompt before it is sent,
//! so a call that a crash interrupts still has its size and logical tokens. [`ask`] and [`warm`]
//! keep each counter that Ollama reported after it answered, and `null` for each one it left out.
//! [`local_request`] adds the Ollama version, which says how to read those counters.

use std::io::Read as _;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use molly_provider::ollama::NumPredict;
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

/// [`request`] for the local Ollama at `url`, with `ollama_version`: the version of that Ollama
/// (see [`ollama_version`]), or `null`. Accounting reads it to know what `prompt_eval_count`
/// counts. It is not an input of the command, so it changes no key and no receipt.
pub(crate) fn local_request(url: &str, prompt: &str) -> Value {
    let mut request = request(prompt);
    request["ollama_version"] = json!(ollama_version(url));
    request
}

/// The variable that sets the Ollama version that Molly records, instead of `ollama --version`:
/// a version, or `none` for unknown. Tests set it, so what they record does not depend on the
/// Ollama of the machine.
pub const OLLAMA_VERSION_VARIABLE: &str = "MOLLY_OLLAMA_VERSION";

/// How long `ollama --version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(2);

/// The version of the Ollama server at `url`, or `None` when it is not known.
///
/// [`OLLAMA_VERSION_VARIABLE`] decides when it is set. Otherwise the version is what
/// `ollama --version` says, read once in a process. That command asks its own server, the one
/// in `OLLAMA_HOST`, so it is run only when that server is `url` (see [`cli_asks`]). Molly sends
/// no request of its own, and a model on another port, such as a test's fake, is never asked.
pub(crate) fn ollama_version(url: &str) -> Option<String> {
    match std::env::var(OLLAMA_VERSION_VARIABLE) {
        Ok(set) if set.trim() == "none" => return None,
        Ok(set) if !set.trim().is_empty() => return version_text(&set),
        _ => {}
    }
    let host = std::env::var("OLLAMA_HOST").ok();
    if !cli_asks(url, host.as_deref()) {
        return None;
    }
    static VERSION: OnceLock<Option<String>> = OnceLock::new();
    VERSION.get_or_init(cli_version).clone()
}

/// Whether `ollama --version`, with `OLLAMA_HOST` set to `ollama_host`, asks the server at `url`:
/// both are plain HTTP on a loopback address, with the same port. Without `OLLAMA_HOST`, Ollama
/// asks `127.0.0.1:11434`. An `OLLAMA_HOST` without a port, or on another host, is not compared.
fn cli_asks(url: &str, ollama_host: Option<&str>) -> bool {
    let cli = match ollama_host.map(str::trim).filter(|host| !host.is_empty()) {
        None => "http://127.0.0.1:11434".to_owned(),
        Some(host) if host.contains("://") => host.to_owned(),
        Some(host) => format!("http://{host}"),
    };
    let port = |url: &str| url::Url::parse(url).ok().and_then(|url| url.port());
    local_url::is_loopback_http(url)
        && local_url::is_loopback_http(&cli)
        && port(&cli).is_some_and(|cli| port(url) == Some(cli))
}

/// What `ollama --version` says the server's version is, or `None` when it says none within
/// [`VERSION_TIMEOUT`].
fn cli_version() -> Option<String> {
    let mut child = std::process::Command::new("ollama")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < VERSION_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    server_version(&output)
}

/// The server's version in the output of `ollama --version`: the line `ollama version is X`.
/// A line `Warning: client version is X` is about the command, not the server that evaluates
/// prompts, and is not read.
fn server_version(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("ollama version is "))
        .and_then(version_text)
}

/// `text` without the spaces around it, when it can be a version: 1 to 64 letters, digits, `.`,
/// `-` or `+`.
fn version_text(text: &str) -> Option<String> {
    let text = text.trim();
    let fits = |byte: u8| byte.is_ascii_alphanumeric() || b".-+".contains(&byte);
    (!text.is_empty() && text.len() <= 64 && text.bytes().all(fits)).then(|| text.to_owned())
}

/// A counter from Ollama's answer, `null` when Ollama did not report it as a whole number.
fn counter(answer: &Value, name: &str) -> Value {
    answer[name].as_u64().map_or(Value::Null, Value::from)
}

/// What Ollama says one call consumed, under Molly's names. `prompt_tokens_evaluated` is
/// `prompt_eval_count`. Whether that includes a prefix that Ollama reused from its cache depends
/// on the version: older versions left it out, 0.40.21 and 0.40.22 count the whole prompt.
/// Accounting records which reading applies as `prompt_eval_count_semantics`.
/// `prompt_tokens_cached` is `prompt_eval_cached_count`, which only some versions report.
/// Neither is added to the other or derived from the logical input tokens.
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

/// How many more requests one model request may send after an answer that Ollama cut off at
/// its token limit (`done_reason: "length"`). Each one has more room ([`NumPredict::more`]).
pub const LENGTH_RETRIES: usize = 2;

/// The local models Molly knows are reasoning models, for an Ollama whose `/api/tags` list
/// names no capabilities: the two that a pinned bounded edit accepts.
const REASONING_MODELS: [&str; 2] = crate::bounded_edit::LOCAL_BOUNDED_MODELS;

/// The `options.num_predict` of the first request of a run to its stage model:
/// `MOLLY_OLLAMA_NUM_PREDICT` when it sets a limit, else no limit for a reasoning model and
/// `molly_provider::ollama::DEFAULT_NUM_PREDICT` for a model known not to think
/// (`molly_provider::ollama::default_num_predict`). `reasoning` is what [`reasoning`] says.
pub(crate) fn first_room(reasoning: Option<bool>) -> NumPredict {
    molly_provider::ollama::default_num_predict(
        molly_provider::ollama::configured_num_predict(),
        reasoning,
    )
}

/// Requested controls only, not proof of what the installed model honored. `num_predict` is
/// the limit of the first request. One that follows a cut answer has more room, and the reply
/// names it.
pub(crate) fn bounded_generation_request(num_predict: u32) -> Value {
    // `num_predict` stays the first key, where the journal always had it.
    let mut requested = json!({"num_predict": num_predict});
    if let (Value::Object(fields), Value::Object(controls)) = (&mut requested, bounded_controls()) {
        fields.extend(controls);
    }
    requested
}

/// What a pinned bounded edit asks of Ollama besides its limit: no thinking, and its JSON schema.
fn bounded_controls() -> Value {
    json!({
        "think": false,
        "format": {
            "type": "object",
            "required": ["schema_version", "edits"],
            "additionalProperties": false,
            "properties": {
                "schema_version": {"type": "string", "enum": [crate::pack::tier_zero::SCHEMA_VERSION]},
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 1,
                    "items": {
                        "type": "object",
                        "required": ["path", "find", "replace"],
                        "additionalProperties": false,
                        "properties": {
                            "path": {"type": "string"},
                            "find": {"type": "string"},
                            "replace": {"type": "string"}
                        }
                    }
                }
            }
        }
    })
}

/// The JSON body of one `/api/generate` request. `keep_alive` is sent only when the
/// workflow sets it, so Ollama's own default applies otherwise. A warm-up asks for one token.
/// Any other request sends `room` as `options.num_predict`: a limit, `-1` for none, or no
/// `num_predict` at all. A pinned bounded edit (`bounded`) also asks for no thinking and for
/// its JSON schema.
fn generate_body(
    model: &str,
    prompt: &str,
    keep_alive: Option<i64>,
    warmup: bool,
    bounded: bool,
    room: NumPredict,
) -> Value {
    let mut body =
        json!({"model": model, "prompt": prompt, "stream": false, "options": {"temperature": 0}});
    if warmup {
        body["options"]["num_predict"] = json!(1);
    } else {
        if bounded {
            let requested = bounded_controls();
            body["think"] = requested["think"].clone();
            body["format"] = requested["format"].clone();
        }
        if room != NumPredict::Unset {
            body["options"]["num_predict"] = room.to_json();
        }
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
/// the error or what Ollama reported, and the empty prompt it sent with the Ollama version.
pub(crate) fn warm(url: &str, workflow: &Workflow) -> Value {
    let (result, ms) = timed(url, workflow, "", true, false, NumPredict::Unset);
    let mut entry = json!({"phase": "warmup", "request_ms": ms});
    if let Err(error) = &result {
        entry["error"] = json!(error);
    }
    entry["request"] = local_request(url, "");
    if let (Ok(answer), Value::Object(fields)) = (&result, &mut entry) {
        fields.extend(usage(answer));
    }
    entry
}

/// Send one prompt to the model. Gives the reply as the journal keeps it. `prompt_tokens` is the
/// name that schema 1 gave `prompt_tokens_evaluated`; both hold Ollama's `prompt_eval_count`.
///
/// `room` is the `options.num_predict` of the first request, and `bounded` says the request
/// is a pinned bounded edit. An answer that Ollama cut off at its token limit (`done_reason:
/// "length"`) is not used. The prompt is sent again with more room ([`NumPredict::more`]), at
/// most [`LENGTH_RETRIES`] times. Each cut answer is handed to `cut` when it arrives, and the
/// reply keeps all of them in `cut_replies`, oldest first, with the `num_predict` they were
/// asked under. A reply that is still cut when no room or no retry is left says
/// `output_truncated: true`, and keeps its text.
///
/// A reply keeps the `thinking` of the model beside its `response`, when Ollama gave any.
pub(crate) fn ask(
    url: &str,
    workflow: &Workflow,
    prompt: &str,
    bounded: bool,
    room: NumPredict,
    cut: &mut dyn FnMut(&Value),
) -> Value {
    let mut room = room;
    let mut cut_replies = Vec::new();
    loop {
        let mut reply = ask_once(url, workflow, prompt, bounded, room);
        let cut_off = reply["done_reason"] == "length";
        if cut_off || !cut_replies.is_empty() {
            reply["num_predict"] = room.to_json();
        }
        let more = room
            .more()
            .filter(|_| cut_off && cut_replies.len() < LENGTH_RETRIES);
        match more {
            Some(more) => {
                cut(&reply);
                cut_replies.push(reply);
                room = more;
            }
            None => {
                if cut_off {
                    reply["output_truncated"] = json!(true);
                }
                if !cut_replies.is_empty() {
                    reply["cut_replies"] = Value::Array(cut_replies);
                }
                return reply;
            }
        }
    }
}

/// One request and its reply, or its error.
fn ask_once(
    url: &str,
    workflow: &Workflow,
    prompt: &str,
    bounded: bool,
    room: NumPredict,
) -> Value {
    let (result, ms) = timed(url, workflow, prompt, false, bounded, room);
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
            // The reasoning of the model is part of what it said. A reply without any keeps
            // the fields it always had.
            if let Some(thinking) = answer["thinking"].as_str().filter(|text| !text.is_empty()) {
                reply["thinking"] = json!(thinking);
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
    bounded: bool,
    room: NumPredict,
) -> (Result<Value, String>, u64) {
    let start = Instant::now();
    let result = ollama(
        url,
        workflow.model(),
        prompt,
        workflow.request_timeout_s(),
        workflow.keep_alive(),
        warmup,
        bounded,
        room,
    );
    let ms = elapsed_ms(start);
    let result = result.map_err(|error| {
        let redactor = Redactor::of_process();
        redactor.text(error.as_bytes()).escape_ascii().to_string()
    });
    (result, ms)
}

#[allow(clippy::too_many_arguments)]
fn ollama(
    url: &str,
    model: &str,
    prompt: &str,
    timeout_s: u64,
    keep_alive: Option<i64>,
    warmup: bool,
    bounded: bool,
    room: NumPredict,
) -> Result<Value, String> {
    check_local_model_url(url).map_err(|error| error.to_string())?;
    let _slot = molly_provider::local_model_slot()
        .map_err(|_| "local model slot is unavailable".to_owned())?;
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let response = agent
        .post(&format!("{url}/api/generate"))
        .timeout(std::time::Duration::from_secs(timeout_s))
        .send_json(generate_body(
            model, prompt, keep_alive, warmup, bounded, room,
        ))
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
    match entry(url, model) {
        Ok(Some(_)) => Listed::Installed,
        Ok(None) => Listed::Missing,
        Err(other) => other,
    }
}

/// Whether `model` is a reasoning model, which thinks before it answers. The entry of the model
/// in the `/api/tags` list of the Ollama at `url` decides when it names its capabilities
/// (`molly_provider::ollama::thinks`). Without that, a model in [`REASONING_MODELS`] is one, and
/// nothing is known about any other: `None`.
pub(crate) fn reasoning(url: &str, model: &str) -> Option<bool> {
    let listed = entry(url, model)
        .ok()
        .flatten()
        .and_then(|entry| molly_provider::ollama::thinks(&entry));
    listed.or_else(|| REASONING_MODELS.contains(&model).then_some(true))
}

/// The entry of `model` in the `/api/tags` list of the Ollama at `url`, `None` when the list
/// does not have the model. The error is [`Listed::NoList`] or [`Listed::Unreachable`].
fn entry(url: &str, model: &str) -> Result<Option<Value>, Listed> {
    if check_local_model_url(url).is_err() {
        return Err(Listed::Unreachable(
            "the address is not http:// on a loopback address".to_owned(),
        ));
    }
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(LIST_TIMEOUT)
        .build();
    let response = match agent.get(&format!("{url}/api/tags")).call() {
        Ok(response) => response,
        Err(ureq::Error::Status(..)) => return Err(Listed::NoList),
        Err(ureq::Error::Transport(transport)) => {
            let mut said = transport.kind().to_string();
            if let Some(cause) = std::error::Error::source(&transport) {
                said = format!("{said}: {cause}");
            }
            return Err(Listed::Unreachable(said));
        }
    };
    let Ok(list) = response.into_json::<Value>() else {
        return Err(Listed::NoList);
    };
    let Some(models) = list["models"].as_array() else {
        return Err(Listed::NoList);
    };
    let wanted = tagged(model);
    let named = |entry: &&Value| {
        ["name", "model"].iter().any(|key| {
            entry[*key]
                .as_str()
                .is_some_and(|name| tagged(name) == wanted)
        })
    };
    Ok(models.iter().find(named).cloned())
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
