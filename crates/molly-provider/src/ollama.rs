//! The Ollama adapter: what `crates/molly-run/src/model.rs` does today, behind [`Provider`].
//!
//! Loopback http only, as `check_local_model_url` enforces. That holds under `mixed` too:
//! no workflow setting sends a prompt to a remote Ollama.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use url::Url;

use crate::text::{scrub, valid_model_id};
use crate::transport::{Http, HttpResponse, SystemHttp, TransportError};
use crate::{Availability, Provider, ProviderError, ProviderKind, Reply, Request, Usage};

/// Default seconds allowed for the warm-up request, the same as a model request's default
/// in `molly-run` (`DEFAULT_REQUEST_TIMEOUT_S`).
pub const DEFAULT_REQUEST_TIMEOUT_S: u64 = 600;

/// Seconds allowed for the availability check, which only lists installed models.
const AVAILABILITY_TIMEOUT_S: u64 = 5;

/// The message `check_local_model_url` gives. It does not repeat the URL, because a URL can
/// hold a password or a token.
pub const NOT_LOOPBACK: &str = "local_only: the model endpoint (--ollama) must be http:// on a loopback address (127.0.0.1, [::1] or localhost)";

/// Whether `url` is plain `http://` on a loopback address: `127.0.0.0/8`, `[::1]` or
/// `localhost`, with no userinfo and no percent-encoded host.
pub fn is_loopback_http(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || has_userinfo(url) {
        return false;
    }
    if host_as_written(url).is_some_and(|host| host.contains('%')) {
        return false;
    }
    if parsed.scheme() != "http" {
        return false;
    }
    match parsed.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        // A trailing dot is a DNS root suffix (`localhost.`), not the loopback name.
        Some(url::Host::Domain(name)) => {
            !name.ends_with('.') && name.eq_ignore_ascii_case("localhost")
        }
        None => false,
    }
}

fn has_userinfo(url: &str) -> bool {
    url.split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(rest))
        .is_some_and(|authority| authority.contains('@'))
}

fn host_as_written(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(rest) = hostport.strip_prefix('[') {
        return rest.split(']').next();
    }
    Some(hostport.split(':').next().unwrap_or(hostport))
}

/// The variable that caps the tokens of one Ollama answer (`options.num_predict`): a whole
/// number above zero. `off` or `-1` asks for no limit. Without it Molly sizes the limit from the
/// model ([`default_num_predict`]).
pub const NUM_PREDICT_VARIABLE: &str = "MOLLY_OLLAMA_NUM_PREDICT";

/// The first `options.num_predict` of a request to a model that Ollama lists without the
/// `thinking` capability, when [`NUM_PREDICT_VARIABLE`] is not set. A reasoning model gets no
/// limit, because its thinking counts against `num_predict` before its answer does.
pub const DEFAULT_NUM_PREDICT: u32 = 16_384;

/// What [`NUM_PREDICT_VARIABLE`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Configured {
    /// Not set, or not a value the variable takes: the model decides ([`default_num_predict`]).
    ByModel,
    /// `off` or `-1`: no limit.
    Off,
    /// A whole number above zero: this limit, whatever the model is.
    Limit(u32),
}

/// What `value` asks for, as [`NUM_PREDICT_VARIABLE`] holds it.
#[must_use]
pub fn num_predict_from(value: Option<&str>) -> Configured {
    match value.map(str::trim) {
        Some(off) if off.eq_ignore_ascii_case("off") || off == "-1" => Configured::Off,
        Some(number) => match number.parse::<u32>() {
            Ok(limit) if limit > 0 => Configured::Limit(limit),
            _ => Configured::ByModel,
        },
        None => Configured::ByModel,
    }
}

/// What this process asks for: [`num_predict_from`] the value of [`NUM_PREDICT_VARIABLE`].
#[must_use]
pub fn configured_num_predict() -> Configured {
    num_predict_from(std::env::var(NUM_PREDICT_VARIABLE).ok().as_deref())
}

/// The `options.num_predict` of one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumPredict {
    /// Send none, so the default of Ollama or of the Modelfile applies.
    Unset,
    /// Send `-1`: no limit.
    Unlimited,
    /// Send this limit.
    Limit(u32),
}

impl NumPredict {
    /// The value as the request and the journal hold it: `null`, `-1` or the limit.
    #[must_use]
    pub fn to_json(self) -> Value {
        match self {
            NumPredict::Unset => Value::Null,
            NumPredict::Unlimited => json!(-1),
            NumPredict::Limit(limit) => json!(limit),
        }
    }

    /// The room of the request that follows an answer this one cut off (`done_reason:
    /// "length"`): twice the limit, or `-1` after a request that sent none. `None` when the
    /// request already had no limit, so the context window cut the answer and another request
    /// would be cut the same way.
    #[must_use]
    pub fn more(self) -> Option<NumPredict> {
        match self {
            NumPredict::Unset => Some(NumPredict::Unlimited),
            NumPredict::Unlimited => None,
            NumPredict::Limit(limit) => limit.checked_mul(2).map(NumPredict::Limit),
        }
    }
}

/// Whether the entry of a model in Ollama's `/api/tags` list says the model is a reasoning
/// model: its `capabilities` name `thinking`. `None` when the entry has no `capabilities`, as
/// in an Ollama that does not report them.
#[must_use]
pub fn thinks(entry: &Value) -> Option<bool> {
    let capabilities = entry["capabilities"].as_array()?;
    Some(
        capabilities
            .iter()
            .any(|capability| capability.as_str() == Some("thinking")),
    )
}

/// The `num_predict` of the first request to a model. A configured limit wins. Otherwise a
/// reasoning model (`thinking: Some(true)`) gets no limit, a model known not to think gets
/// [`DEFAULT_NUM_PREDICT`], and a model nobody knows about gets none sent, as before
/// [`NUM_PREDICT_VARIABLE`] existed.
#[must_use]
pub fn default_num_predict(configured: Configured, thinking: Option<bool>) -> NumPredict {
    match (configured, thinking) {
        (Configured::Limit(limit), _) => NumPredict::Limit(limit),
        (Configured::Off, _) | (Configured::ByModel, None) => NumPredict::Unset,
        (Configured::ByModel, Some(true)) => NumPredict::Unlimited,
        (Configured::ByModel, Some(false)) => NumPredict::Limit(DEFAULT_NUM_PREDICT),
    }
}

/// The limit that [`NUM_PREDICT_VARIABLE`] sets for the adapter, `None` without one.
fn configured_limit() -> Option<u32> {
    match configured_num_predict() {
        Configured::Limit(limit) => Some(limit),
        Configured::ByModel | Configured::Off => None,
    }
}

/// The JSON body of one `/api/generate` request. `keep_alive` is sent only when the workflow
/// sets it, so Ollama's own default applies otherwise. `system` and `num_predict` are sent
/// only when given.
fn generate_body(
    model: &str,
    prompt: &str,
    system: Option<&str>,
    keep_alive: Option<i64>,
    num_predict: Option<u32>,
    warmup: bool,
) -> Value {
    let mut body =
        json!({"model": model, "prompt": prompt, "stream": false, "options": {"temperature": 0}});
    if let Some(system) = system {
        body["system"] = json!(system);
    }
    if warmup {
        body["options"]["num_predict"] = json!(1);
    } else if let Some(limit) = num_predict {
        body["options"]["num_predict"] = json!(limit);
    }
    if let Some(keep_alive) = keep_alive {
        body["keep_alive"] = json!(keep_alive);
    }
    body
}

/// The message for a model Ollama does not have: it answers 404, so this names the model and
/// the command that fixes it.
fn not_installed(model: &str) -> String {
    format!(
        "model `{model}` is not installed in Ollama (status code 404); run `ollama pull {model}`"
    )
}

/// Ollama on a loopback address.
pub struct Ollama {
    url: String,
    http: Arc<dyn Http>,
    /// The configured cap on an answer's tokens, `None` to send no `num_predict`.
    num_predict: Option<u32>,
    warm_timeout: Duration,
}

impl std::fmt::Debug for Ollama {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL can hold a password; the check refuses that, but never print it anyway.
        f.write_str("Ollama { .. }")
    }
}

impl Ollama {
    /// An adapter for the Ollama at `url`, talking through `http`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unavailable`] when `url` is not plain http on a loopback address.
    pub fn new(url: &str, http: Arc<dyn Http>) -> Result<Ollama, ProviderError> {
        if !is_loopback_http(url) {
            return Err(ProviderError::Unavailable {
                reason: NOT_LOOPBACK.to_owned(),
            });
        }
        Ok(Ollama {
            url: url.trim_end_matches('/').to_owned(),
            http,
            num_predict: configured_limit(),
            warm_timeout: Duration::from_secs(DEFAULT_REQUEST_TIMEOUT_S),
        })
    }

    /// The real transport.
    ///
    /// # Errors
    ///
    /// The same as [`Ollama::new`].
    pub fn system(url: &str) -> Result<Ollama, ProviderError> {
        Ollama::new(url, Arc::new(SystemHttp))
    }

    /// Sends `options.num_predict` when [`NUM_PREDICT_VARIABLE`] sets a limit: the smaller of
    /// the request's `max_output_tokens` and that limit. Without the variable the adapter sends
    /// none, so a reasoning model is not cut off by a default. `false` sends no `num_predict`
    /// whatever the variable says, and `true` puts the configured limit back.
    #[must_use]
    pub fn with_output_cap(mut self, on: bool) -> Ollama {
        self.num_predict = if on { configured_limit() } else { None };
        self
    }

    /// Sets the cap itself, in place of the configured one.
    #[must_use]
    pub fn with_num_predict(mut self, limit: u32) -> Ollama {
        self.num_predict = Some(limit);
        self
    }

    /// The `num_predict` of one request: the cap, lowered to the request's own limit when
    /// that is smaller. A request limit of zero means the request sets none.
    fn output_cap(&self, request: &Request) -> Option<u32> {
        let cap = self.num_predict?;
        Some(match request.max_output_tokens {
            0 => cap,
            limit => limit.min(cap),
        })
    }

    fn post(&self, body: &Value, timeout: Duration) -> Result<HttpResponse, TransportError> {
        let _slot = crate::local_model_slot().map_err(|_| {
            TransportError::Unreachable("local model slot is unavailable".to_owned())
        })?;
        self.http
            .post_json(&format!("{}/api/generate", self.url), &[], body, timeout)
    }

    fn failure(model: &str, error: TransportError, timeout: Duration) -> ProviderError {
        match error {
            TransportError::Timeout => ProviderError::Timeout { after: timeout },
            TransportError::TooLarge => ProviderError::Unsupported {
                detail: "the request is too large to send".to_owned(),
            },
            TransportError::Unreachable(reason) => ProviderError::Unavailable {
                reason: format!(
                    "Ollama is not reachable ({reason}); is it running? model `{model}`"
                ),
            },
        }
    }

    fn status_failure(model: &str, response: &HttpResponse) -> ProviderError {
        if response.status == 404 {
            ProviderError::Unavailable {
                reason: not_installed(model),
            }
        } else {
            ProviderError::Unavailable {
                reason: format!("Ollama answered status code {}", response.status),
            }
        }
    }
}

impl Provider for Ollama {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Ollama
    }

    fn availability(&self, model: &str) -> Availability {
        let timeout = Duration::from_secs(AVAILABILITY_TIMEOUT_S);
        let response = match self
            .http
            .get(&format!("{}/api/tags", self.url), &[], timeout)
        {
            Ok(response) => response,
            Err(_) => {
                return Availability::Unavailable {
                    reason: "Ollama is not reachable on the configured loopback URL".to_owned(),
                };
            }
        };
        if response.status != 200 {
            return Availability::Unavailable {
                reason: format!("Ollama answered status code {}", response.status),
            };
        }
        let installed = serde_json::from_str::<Value>(&response.body)
            .ok()
            .and_then(|body| body["models"].as_array().cloned())
            .unwrap_or_default();
        let wanted = if model.contains(':') {
            model.to_owned()
        } else {
            format!("{model}:latest")
        };
        let found = installed.iter().any(|entry| {
            ["name", "model"]
                .iter()
                .filter_map(|key| entry[*key].as_str())
                .any(|name| name == model || name == wanted)
        });
        if found {
            Availability::Ready
        } else {
            Availability::Unavailable {
                reason: not_installed(model),
            }
        }
    }

    fn warm(&self, model: &str, keep_alive: Option<i64>) -> Result<(), ProviderError> {
        let body = generate_body(model, "", None, keep_alive, None, true);
        let response = self
            .post(&body, self.warm_timeout)
            .map_err(|error| Ollama::failure(model, error, self.warm_timeout))?;
        if response.status == 200 {
            Ok(())
        } else {
            Err(Ollama::status_failure(model, &response))
        }
    }

    fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
        if !request.tools.is_empty() {
            return Err(ProviderError::Unsupported {
                detail: "Ollama takes no tools; Molly applies every edit itself".to_owned(),
            });
        }
        if !valid_model_id(&request.model) {
            return Err(ProviderError::Unsupported {
                detail: "the model name holds characters a model id may not".to_owned(),
            });
        }
        let body = generate_body(
            &request.model,
            &request.prompt,
            request.system.as_deref(),
            request.keep_alive,
            self.output_cap(request),
            false,
        );
        let start = Instant::now();
        let response = self
            .post(&body, request.timeout)
            .map_err(|error| Ollama::failure(&request.model, error, request.timeout))?;
        let request_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        if response.status != 200 {
            return Err(Ollama::status_failure(&request.model, &response));
        }
        let answer: Value =
            serde_json::from_str(&response.body).map_err(|error| ProviderError::Invalid {
                detail: scrub(&error.to_string()),
            })?;
        let Some(text) = answer["response"].as_str() else {
            return Err(ProviderError::Invalid {
                detail: "the reply has no `response` text".to_owned(),
            });
        };
        Ok(Reply {
            text: text.to_owned(),
            model: answer["model"]
                .as_str()
                .unwrap_or(&request.model)
                .to_owned(),
            usage: Usage {
                input_tokens: answer["prompt_eval_count"].as_u64(),
                output_tokens: answer["eval_count"].as_u64(),
                cache_read_tokens: None,
                cache_write_tokens: None,
            },
            request_ms,
            total_duration_ns: answer["total_duration"].as_u64(),
            cost_usd: None,
            truncated: answer["done_reason"].as_str() == Some("length"),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{FakeHttp, request};
    use crate::{CostClass, Tier};

    use super::*;

    const MODEL: &str = "nemotron-3.5-super:120b-a12b-nvfp4";

    /// An adapter with no configured cap, whatever the variable of this process says.
    fn adapter(http: &Arc<FakeHttp>) -> Ollama {
        Ollama::new("http://127.0.0.1:11434", http.clone())
            .expect("loopback")
            .with_output_cap(false)
    }

    #[test]
    fn only_loopback_http_is_accepted() {
        for url in [
            "http://127.0.0.1:11434",
            "http://localhost:11434",
            "http://[::1]:11434",
            "http://127.0.0.2",
        ] {
            assert!(is_loopback_http(url), "{url}");
        }
        for url in [
            "https://127.0.0.1",
            "http://10.0.0.5:11434",
            "http://localhost.:11434",
            "http://localhost.evil.com",
            "http://127.0.0.1.evil.com",
            "http://localhost:1@10.0.0.45:9",
            "http://%6cocalhost",
            "file:///etc/passwd",
            "not a url",
        ] {
            assert!(!is_loopback_http(url), "{url}");
        }
        let http = Arc::new(FakeHttp::default());
        let refused = Ollama::new("http://10.0.0.5:11434", http).unwrap_err();
        assert_eq!(
            refused,
            ProviderError::Unavailable {
                reason: NOT_LOOPBACK.to_owned()
            }
        );
    }

    #[test]
    fn an_answer_keeps_its_tokens_and_its_time() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(
            200,
            &json!({"model": MODEL, "response": "hi", "prompt_eval_count": 7, "eval_count": 3, "total_duration": 9, "context": [1]}),
        )));
        let reply = adapter(&http)
            .ask(&request(Tier::Local, MODEL, "the prompt"))
            .expect("reply");
        assert_eq!(reply.text, "hi");
        assert_eq!(reply.usage.input_tokens, Some(7));
        assert_eq!(reply.usage.output_tokens, Some(3));
        assert_eq!(reply.total_duration_ns, Some(9));
        assert_eq!(reply.cost_usd, None);
        assert!(!reply.truncated);
        let sent = http.requests();
        assert_eq!(sent[0].url, "http://127.0.0.1:11434/api/generate");
        assert_eq!(
            sent[0].body,
            Some(
                json!({"model": MODEL, "prompt": "the prompt", "stream": false, "options": {"temperature": 0}})
            )
        );
    }

    #[test]
    fn an_answer_without_counts_keeps_them_unknown() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(200, &json!({"response": "hi"}))));
        let reply = adapter(&http)
            .ask(&request(Tier::Local, MODEL, "p"))
            .expect("reply");
        assert_eq!(reply.usage, Usage::default());
        assert_eq!(reply.total_duration_ns, None);
        assert_eq!(reply.model, MODEL);
    }

    #[test]
    fn keep_alive_and_system_are_sent_when_asked_for_and_a_lower_request_limit_wins() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(
            200,
            &json!({"response": "x", "done_reason": "length"}),
        )));
        let mut asked = request(Tier::Local, MODEL, "p");
        asked.keep_alive = Some(-1);
        asked.system = Some("be brief".to_owned());
        asked.max_output_tokens = 64;
        let reply = adapter(&http)
            .with_num_predict(4096)
            .ask(&asked)
            .expect("reply");
        assert!(reply.truncated);
        let body = http.requests()[0].body.clone().expect("body");
        assert_eq!(body["keep_alive"], -1);
        assert_eq!(body["system"], "be brief");
        assert_eq!(
            body["options"],
            json!({"temperature": 0, "num_predict": 64})
        );
    }

    #[test]
    fn no_cap_is_sent_by_default_and_a_configured_cap_bounds_a_larger_request_limit() {
        let http = Arc::new(FakeHttp::default());
        for _ in 0..3 {
            http.push(Ok(FakeHttp::json(200, &json!({"response": "x"}))));
        }
        let mut asked = request(Tier::Local, MODEL, "p");
        asked.max_output_tokens = 16_384;
        adapter(&http).ask(&asked).expect("no cap");
        adapter(&http)
            .with_num_predict(8192)
            .ask(&asked)
            .expect("configured cap");
        adapter(&http)
            .with_num_predict(32_768)
            .ask(&asked)
            .expect("the request limit is lower");
        let sent = http.requests();
        let options = |index: usize| sent[index].body.clone().expect("body")["options"].clone();
        assert_eq!(options(0), json!({"temperature": 0}));
        assert_eq!(options(1), json!({"temperature": 0, "num_predict": 8192}));
        assert_eq!(options(2), json!({"temperature": 0, "num_predict": 16_384}));
    }

    #[test]
    fn the_variable_sets_a_limit_or_none_and_anything_else_leaves_it_to_the_model() {
        assert_eq!(num_predict_from(None), Configured::ByModel);
        assert_eq!(num_predict_from(Some(" 2048 ")), Configured::Limit(2048));
        for off in ["off", "OFF", "-1", " -1 "] {
            assert_eq!(num_predict_from(Some(off)), Configured::Off, "{off}");
        }
        for mistyped in ["", "0", "-2", "many", "4096.5"] {
            assert_eq!(
                num_predict_from(Some(mistyped)),
                Configured::ByModel,
                "{mistyped}"
            );
        }
    }

    #[test]
    fn a_reasoning_model_gets_no_limit_and_any_other_model_a_large_one() {
        let by_model = Configured::ByModel;
        assert_eq!(
            default_num_predict(by_model, Some(true)),
            NumPredict::Unlimited
        );
        assert_eq!(
            default_num_predict(by_model, Some(false)),
            NumPredict::Limit(16_384)
        );
        assert_eq!(default_num_predict(by_model, None), NumPredict::Unset);
        // What the variable says holds for every model.
        for thinking in [Some(true), Some(false), None] {
            assert_eq!(
                default_num_predict(Configured::Limit(2048), thinking),
                NumPredict::Limit(2048)
            );
            assert_eq!(
                default_num_predict(Configured::Off, thinking),
                NumPredict::Unset
            );
        }
    }

    #[test]
    fn the_capabilities_of_a_listed_model_say_whether_it_thinks() {
        let thinking = json!({"name": MODEL, "capabilities": ["completion", "tools", "thinking"]});
        let plain = json!({"name": "qwen2.5-coder:7b", "capabilities": ["completion"]});
        let silent = json!({"name": "llama3:latest"});
        assert_eq!(thinks(&thinking), Some(true));
        assert_eq!(thinks(&plain), Some(false));
        assert_eq!(thinks(&silent), None, "an Ollama that reports none");
    }

    #[test]
    fn a_cut_answer_gets_more_room_until_there_is_no_limit_left_to_raise() {
        assert_eq!(
            NumPredict::Limit(4096).more(),
            Some(NumPredict::Limit(8192))
        );
        assert_eq!(NumPredict::Limit(u32::MAX).more(), None);
        assert_eq!(NumPredict::Unset.more(), Some(NumPredict::Unlimited));
        assert_eq!(NumPredict::Unlimited.more(), None);
        assert_eq!(NumPredict::Unset.to_json(), Value::Null);
        assert_eq!(NumPredict::Unlimited.to_json(), json!(-1));
        assert_eq!(NumPredict::Limit(512).to_json(), json!(512));
    }

    #[test]
    fn warm_up_sends_an_empty_prompt_and_one_token() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(200, &json!({"response": ""}))));
        adapter(&http).warm(MODEL, Some(-1)).expect("warm");
        let body = http.requests()[0].body.clone().expect("body");
        assert_eq!(body["prompt"], "");
        assert_eq!(body["options"]["num_predict"], 1);
        assert_eq!(body["keep_alive"], -1);
    }

    #[test]
    fn a_missing_model_names_the_command_that_fixes_it() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(
            404,
            &json!({"error": "model not found"}),
        )));
        let error = adapter(&http)
            .ask(&request(Tier::Local, MODEL, "p"))
            .unwrap_err();
        let ProviderError::Unavailable { reason } = error else {
            panic!("expected Unavailable")
        };
        assert!(reason.contains("not installed in Ollama (status code 404)"));
        assert!(reason.contains(&format!("run `ollama pull {MODEL}`")));
    }

    #[test]
    fn tools_are_refused_before_anything_is_sent() {
        let http = Arc::new(FakeHttp::default());
        let mut asked = request(Tier::Local, MODEL, "p");
        asked.tools = vec!["Read".to_owned()];
        assert!(matches!(
            adapter(&http).ask(&asked),
            Err(ProviderError::Unsupported { .. })
        ));
        assert!(http.requests().is_empty());
    }

    #[test]
    fn failures_map_to_the_trait_errors() {
        let http = Arc::new(FakeHttp::default());
        http.push(Err(TransportError::Timeout));
        http.push(Err(TransportError::Unreachable(
            "connection refused".into(),
        )));
        http.push(Ok(FakeHttp::raw(200, "not json")));
        let adapter = adapter(&http);
        let asked = request(Tier::Local, MODEL, "p");
        assert_eq!(
            adapter.ask(&asked).unwrap_err(),
            ProviderError::Timeout {
                after: asked.timeout
            }
        );
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Unavailable { .. })
        ));
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
    }

    #[test]
    fn availability_reads_the_installed_models() {
        let http = Arc::new(FakeHttp::default());
        let tags = json!({"models": [{"name": MODEL, "model": MODEL}, {"name": "llama3:latest"}]});
        http.push(Ok(FakeHttp::json(200, &tags)));
        http.push(Ok(FakeHttp::json(200, &tags)));
        http.push(Ok(FakeHttp::json(200, &tags)));
        http.push(Err(TransportError::Unreachable("refused".into())));
        let adapter = adapter(&http);
        assert_eq!(adapter.availability(MODEL), Availability::Ready);
        assert_eq!(adapter.availability("llama3"), Availability::Ready);
        assert!(matches!(
            adapter.availability("other:1b"),
            Availability::Unavailable { .. }
        ));
        assert!(matches!(
            adapter.availability(MODEL),
            Availability::Unavailable { .. }
        ));
        assert_eq!(adapter.kind().cost_class(), CostClass::Local);
    }
}
