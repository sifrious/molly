//! The metered Messages API adapter.
//!
//! Built only when the workflow lists `anthropic-api` and molly-settings `usage.allow_metered`
//! is true (see [`crate::build_providers`]). The key is read from `ANTHROPIC_API_KEY` when the
//! adapter is made, held as a [`Secret`], and sent only in the `x-api-key` header.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::text::{scrub, valid_model_id};
use crate::transport::{Http, HttpResponse, SystemHttp, TransportError};
use crate::{
    Availability, Provider, ProviderError, ProviderKind, Reply, Request, Secret, Usage, env,
};

/// The API root. Tests and proxies replace it with [`AnthropicApi::with_base_url`].
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";

/// The `anthropic-version` header the requests carry.
pub const API_VERSION: &str = "2023-06-01";

/// The largest request body sent. `curl` reads the body from a config on stdin and fails on
/// bodies much over 10 MB, so a larger one is refused up front.
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

/// Seconds allowed for the token count that checks the stage's prompt cap.
const COUNT_TIMEOUT_S: u64 = 30;

/// US dollars per million tokens, from the routing config or the person. The Messages API
/// reports tokens, not a price, so a cost exists only when the person gave prices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pricing {
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
    pub cache_read_per_mtok: f64,
    pub cache_write_per_mtok: f64,
}

impl Pricing {
    fn is_valid(&self) -> bool {
        [
            self.input_per_mtok,
            self.output_per_mtok,
            self.cache_read_per_mtok,
            self.cache_write_per_mtok,
        ]
        .iter()
        .all(|price| price.is_finite() && *price >= 0.0)
    }

    fn cost(&self, usage: &Usage) -> Option<f64> {
        let input = usage.input_tokens?;
        let output = usage.output_tokens?;
        let per = |tokens: u64, price: f64| tokens as f64 * price / 1_000_000.0;
        Some(
            per(input, self.input_per_mtok)
                + per(output, self.output_per_mtok)
                + per(
                    usage.cache_read_tokens.unwrap_or(0),
                    self.cache_read_per_mtok,
                )
                + per(
                    usage.cache_write_tokens.unwrap_or(0),
                    self.cache_write_per_mtok,
                ),
        )
    }
}

/// The metered Messages API.
pub struct AnthropicApi {
    key: Secret,
    base_url: String,
    http: Arc<dyn Http>,
    pricing: Option<Pricing>,
}

impl std::fmt::Debug for AnthropicApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AnthropicApi {{ key: {:?}, .. }}", self.key)
    }
}

impl AnthropicApi {
    /// An adapter with the key in `ANTHROPIC_API_KEY`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unavailable`] when the variable is unset or empty. The message names
    /// the variable, never a value.
    pub fn from_env(http: Arc<dyn Http>) -> Result<AnthropicApi, ProviderError> {
        let key =
            Secret::from_env(env::ANTHROPIC_API_KEY).ok_or_else(|| ProviderError::Unavailable {
                reason: format!("{} is not set", env::ANTHROPIC_API_KEY),
            })?;
        Ok(AnthropicApi::new(key, http))
    }

    /// The same, over the real transport.
    ///
    /// # Errors
    ///
    /// The same as [`AnthropicApi::from_env`].
    pub fn system_from_env() -> Result<AnthropicApi, ProviderError> {
        AnthropicApi::from_env(Arc::new(SystemHttp))
    }

    pub fn new(key: Secret, http: Arc<dyn Http>) -> AnthropicApi {
        AnthropicApi {
            key,
            base_url: DEFAULT_BASE_URL.to_owned(),
            http,
            pricing: None,
        }
    }

    /// Another API root, for a proxy or a test: `https://`, or `http://` on loopback.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unsupported`] for any other scheme or host, or a URL with userinfo.
    pub fn with_base_url(mut self, base_url: &str) -> Result<AnthropicApi, ProviderError> {
        let https = base_url.starts_with("https://")
            && url::Url::parse(base_url)
                .is_ok_and(|parsed| parsed.username().is_empty() && parsed.password().is_none());
        if !https && !crate::ollama::is_loopback_http(base_url) {
            return Err(ProviderError::Unsupported {
                detail: "the API base URL must be https://, or http:// on a loopback address"
                    .to_owned(),
            });
        }
        self.base_url = base_url.trim_end_matches('/').to_owned();
        Ok(self)
    }

    /// Prices per million tokens, so a reply carries `cost_usd`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unsupported`] when a price is negative, infinite or not a number.
    pub fn with_pricing(mut self, pricing: Pricing) -> Result<AnthropicApi, ProviderError> {
        if !pricing.is_valid() {
            return Err(ProviderError::Unsupported {
                detail: "prices must be finite and not negative".to_owned(),
            });
        }
        self.pricing = Some(pricing);
        Ok(self)
    }

    fn headers(&self) -> [(&str, &str); 2] {
        [
            ("x-api-key", self.key.expose()),
            ("anthropic-version", API_VERSION),
        ]
    }

    fn messages(request: &Request) -> Value {
        let mut body = json!({
            "model": request.model,
            "max_tokens": request.max_output_tokens,
            "messages": [{"role": "user", "content": request.prompt}],
        });
        if let Some(system) = &request.system {
            body["system"] = json!(system);
        }
        body
    }

    fn transport(error: TransportError, timeout: Duration) -> ProviderError {
        match error {
            TransportError::Timeout => ProviderError::Timeout { after: timeout },
            TransportError::TooLarge => ProviderError::Unsupported {
                detail: "the request is too large to send".to_owned(),
            },
            TransportError::Unreachable(reason) => ProviderError::Unavailable {
                reason: format!("the Messages API is not reachable ({})", scrub(&reason)),
            },
        }
    }

    /// The remote's own message from an error body, redacted and cut short.
    fn api_message(response: &HttpResponse) -> String {
        let parsed = serde_json::from_str::<Value>(&response.body).ok();
        let message = parsed
            .as_ref()
            .and_then(|body| body["error"]["message"].as_str())
            .unwrap_or("no message");
        scrub(message)
    }

    /// Maps a status that is not 200 to the trait's errors.
    fn status_error(response: &HttpResponse) -> ProviderError {
        match response.status {
            401 | 403 => ProviderError::Unavailable {
                reason: format!(
                    "the Messages API refused the key (status {})",
                    response.status
                ),
            },
            429 => ProviderError::RateLimited {
                retry_after: response
                    .header("retry-after")
                    .and_then(|value| value.trim().parse::<u64>().ok())
                    .map(Duration::from_secs),
            },
            408 | 500..=599 => ProviderError::Unavailable {
                reason: format!(
                    "the Messages API is not available (status {}): {}",
                    response.status,
                    AnthropicApi::api_message(response)
                ),
            },
            status => ProviderError::Invalid {
                detail: format!(
                    "the Messages API refused the request (status {status}): {}",
                    AnthropicApi::api_message(response)
                ),
            },
        }
    }

    /// Counts the prompt's tokens with `/v1/messages/count_tokens`, which sends no prompt to a
    /// model, and refuses with [`ProviderError::TokenCap`] when it is over the cap.
    fn check_prompt_cap(&self, request: &Request, cap: u32) -> Result<(), ProviderError> {
        let mut body = AnthropicApi::messages(request);
        if let Some(object) = body.as_object_mut() {
            object.remove("max_tokens");
        }
        let timeout = Duration::from_secs(COUNT_TIMEOUT_S).min(request.timeout);
        let response = self
            .http
            .post_json(
                &format!("{}/v1/messages/count_tokens", self.base_url),
                &self.headers(),
                &body,
                timeout,
            )
            .map_err(|error| AnthropicApi::transport(error, timeout))?;
        if response.status != 200 {
            return Err(AnthropicApi::status_error(&response));
        }
        let counted = serde_json::from_str::<Value>(&response.body)
            .ok()
            .and_then(|body| body["input_tokens"].as_u64())
            .ok_or_else(|| ProviderError::Invalid {
                detail: "the token count has no `input_tokens`".to_owned(),
            })?;
        if counted > u64::from(cap) {
            return Err(ProviderError::TokenCap {
                prompt_tokens: counted,
                cap,
            });
        }
        Ok(())
    }
}

impl Provider for AnthropicApi {
    fn kind(&self) -> ProviderKind {
        ProviderKind::AnthropicApi
    }

    /// The key is present by construction. This sends nothing: a metered request must not be
    /// made to find out whether the next one will work.
    fn availability(&self, _model: &str) -> Availability {
        Availability::Ready
    }

    fn warm(&self, _model: &str, _keep_alive: Option<i64>) -> Result<(), ProviderError> {
        Ok(())
    }

    fn ask(&self, request: &Request) -> Result<Reply, ProviderError> {
        if !request.tools.is_empty() {
            return Err(ProviderError::Unsupported {
                detail: "the Messages API adapter defines no tools; use claude-code for a stage that names tools".to_owned(),
            });
        }
        if !valid_model_id(&request.model) {
            return Err(ProviderError::Unsupported {
                detail: "the model name holds characters a model id may not".to_owned(),
            });
        }
        let body = AnthropicApi::messages(request);
        if body.to_string().len() > MAX_BODY_BYTES {
            return Err(ProviderError::Unsupported {
                detail: "the request is over 8 MB; shrink the pack".to_owned(),
            });
        }
        if let Some(cap) = request.max_prompt_tokens {
            self.check_prompt_cap(request, cap)?;
        }
        let start = Instant::now();
        let response = self
            .http
            .post_json(
                &format!("{}/v1/messages", self.base_url),
                &self.headers(),
                &body,
                request.timeout,
            )
            .map_err(|error| AnthropicApi::transport(error, request.timeout))?;
        let request_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        if response.status != 200 {
            return Err(AnthropicApi::status_error(&response));
        }
        let answer: Value =
            serde_json::from_str(&response.body).map_err(|error| ProviderError::Invalid {
                detail: scrub(&error.to_string()),
            })?;
        let Some(blocks) = answer["content"].as_array() else {
            return Err(ProviderError::Invalid {
                detail: "the reply has no `content`".to_owned(),
            });
        };
        let text: String = blocks
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect();
        if text.trim().is_empty() || answer["stop_reason"].as_str() == Some("refusal") {
            return Err(ProviderError::Invalid {
                detail: if text.trim().is_empty() {
                    "the reply has no text".to_owned()
                } else {
                    "the model refused the request".to_owned()
                },
            });
        }
        let usage = Usage {
            input_tokens: answer["usage"]["input_tokens"].as_u64(),
            output_tokens: answer["usage"]["output_tokens"].as_u64(),
            cache_read_tokens: answer["usage"]["cache_read_input_tokens"].as_u64(),
            cache_write_tokens: answer["usage"]["cache_creation_input_tokens"].as_u64(),
        };
        Ok(Reply {
            text,
            model: answer["model"]
                .as_str()
                .unwrap_or(&request.model)
                .to_owned(),
            usage,
            request_ms,
            total_duration_ns: None,
            cost_usd: self.pricing.and_then(|pricing| pricing.cost(&usage)),
            truncated: answer["stop_reason"].as_str() == Some("max_tokens"),
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::Tier;
    use crate::testing::{FakeHttp, request};

    use super::*;

    const MODEL: &str = "claude-sonnet-5-5";
    const KEY: &str = "sk-ant-test-key-123";

    fn adapter(http: &Arc<FakeHttp>) -> AnthropicApi {
        AnthropicApi::new(Secret(KEY.to_owned()), http.clone())
    }

    fn message(extra: &Value) -> Value {
        let mut base = json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-5-5-20261001",
            "content": [{"type": "text", "text": "the "}, {"type": "text", "text": "patch"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 1000, "output_tokens": 200, "cache_read_input_tokens": 500, "cache_creation_input_tokens": 100}
        });
        for (key, value) in extra.as_object().expect("object") {
            base[key] = value.clone();
        }
        base
    }

    #[test]
    fn a_reply_reports_text_model_usage_and_a_priced_cost() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(200, &message(&json!({})))));
        let mut asked = request(Tier::Sonnet, MODEL, "the prompt");
        asked.system = Some("be exact".to_owned());
        asked.max_output_tokens = 777;
        let adapter = adapter(&http)
            .with_pricing(Pricing {
                input_per_mtok: 3.0,
                output_per_mtok: 15.0,
                cache_read_per_mtok: 0.3,
                cache_write_per_mtok: 3.75,
            })
            .expect("prices");
        let reply = adapter.ask(&asked).expect("reply");
        assert_eq!(reply.text, "the patch");
        assert_eq!(reply.model, "claude-sonnet-5-5-20261001");
        assert_eq!(reply.usage.cache_write_tokens, Some(100));
        let cost = reply.cost_usd.expect("priced");
        assert!(
            (cost - (0.003 + 0.003 + 0.00015 + 0.000375)).abs() < 1e-9,
            "{cost}"
        );

        let sent = &http.requests()[0];
        assert_eq!(sent.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(
            sent.body,
            Some(
                json!({"model": MODEL, "max_tokens": 777, "system": "be exact",
                "messages": [{"role": "user", "content": "the prompt"}]})
            )
        );
        assert!(
            sent.headers
                .contains(&("anthropic-version".to_owned(), API_VERSION.to_owned()))
        );
    }

    #[test]
    fn without_pricing_the_cost_is_unknown_not_zero() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(
            200,
            &message(&json!({"stop_reason": "max_tokens"})),
        )));
        let reply = adapter(&http)
            .ask(&request(Tier::Sonnet, MODEL, "p"))
            .expect("reply");
        assert_eq!(reply.cost_usd, None);
        assert!(reply.truncated);
    }

    #[test]
    fn the_prompt_cap_is_checked_before_anything_is_sent() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(200, &json!({"input_tokens": 9000}))));
        let mut asked = request(Tier::Sonnet, MODEL, "p");
        asked.max_prompt_tokens = Some(8000);
        assert_eq!(
            adapter(&http).ask(&asked).unwrap_err(),
            ProviderError::TokenCap {
                prompt_tokens: 9000,
                cap: 8000
            }
        );
        let seen = http.requests();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].url.ends_with("/v1/messages/count_tokens"));
        assert!(
            seen[0]
                .body
                .as_ref()
                .expect("body")
                .get("max_tokens")
                .is_none()
        );

        http.push(Ok(FakeHttp::json(200, &json!({"input_tokens": 100}))));
        http.push(Ok(FakeHttp::json(200, &message(&json!({})))));
        assert!(adapter(&http).ask(&asked).is_ok());
    }

    #[test]
    fn statuses_map_to_the_trait_errors() {
        let http = Arc::new(FakeHttp::default());
        let mut limited = FakeHttp::json(429, &json!({"error": {"message": "slow down"}}));
        limited
            .headers
            .push(("retry-after".to_owned(), "12".to_owned()));
        http.push(Ok(limited));
        http.push(Ok(FakeHttp::json(
            401,
            &json!({"error": {"message": "invalid x-api-key"}}),
        )));
        http.push(Ok(FakeHttp::json(
            529,
            &json!({"error": {"message": "overloaded"}}),
        )));
        http.push(Ok(FakeHttp::json(
            400,
            &json!({"error": {"message": "bad model"}}),
        )));
        http.push(Err(TransportError::Timeout));
        http.push(Ok(FakeHttp::raw(200, "{}")));
        let adapter = adapter(&http);
        let asked = request(Tier::Sonnet, MODEL, "p");
        assert_eq!(
            adapter.ask(&asked).unwrap_err(),
            ProviderError::RateLimited {
                retry_after: Some(Duration::from_secs(12))
            }
        );
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Unavailable { .. })
        ));
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Unavailable { .. })
        ));
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
        assert_eq!(
            adapter.ask(&asked).unwrap_err(),
            ProviderError::Timeout {
                after: asked.timeout
            }
        );
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
    }

    #[test]
    fn empty_replies_and_refusals_are_invalid() {
        let http = Arc::new(FakeHttp::default());
        http.push(Ok(FakeHttp::json(
            200,
            &message(&json!({"content": [{"type": "tool_use"}]})),
        )));
        http.push(Ok(FakeHttp::json(
            200,
            &message(&json!({"stop_reason": "refusal"})),
        )));
        let adapter = adapter(&http);
        let asked = request(Tier::Sonnet, MODEL, "p");
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
        assert!(matches!(
            adapter.ask(&asked),
            Err(ProviderError::Invalid { .. })
        ));
    }

    #[test]
    fn base_urls_prices_and_sizes_are_checked() {
        let http = Arc::new(FakeHttp::default());
        for url in [
            "http://api.example.com",
            "ftp://x",
            "https://user:pw@api.example.com",
        ] {
            assert!(adapter(&http).with_base_url(url).is_err(), "{url}");
        }
        assert!(
            adapter(&http)
                .with_base_url("https://proxy.example.com/")
                .is_ok()
        );
        assert!(
            adapter(&http)
                .with_base_url("http://127.0.0.1:8080")
                .is_ok()
        );
        for bad in [f64::NAN, f64::INFINITY, -1.0] {
            let pricing = Pricing {
                input_per_mtok: bad,
                output_per_mtok: 1.0,
                cache_read_per_mtok: 1.0,
                cache_write_per_mtok: 1.0,
            };
            assert!(adapter(&http).with_pricing(pricing).is_err());
        }
        let huge = request(Tier::Sonnet, MODEL, &"x".repeat(MAX_BODY_BYTES));
        assert!(matches!(
            adapter(&http).ask(&huge),
            Err(ProviderError::Unsupported { .. })
        ));
        let odd_model = request(Tier::Sonnet, "bad model\nname", "p");
        assert!(matches!(
            adapter(&http).ask(&odd_model),
            Err(ProviderError::Unsupported { .. })
        ));
        assert!(http.requests().is_empty());
    }

    #[test]
    fn tools_are_refused_before_anything_is_sent() {
        let http = Arc::new(FakeHttp::default());
        let mut asked = request(Tier::Sonnet, MODEL, "p");
        asked.tools = vec!["Read".to_owned()];
        assert!(matches!(
            adapter(&http).ask(&asked),
            Err(ProviderError::Unsupported { .. })
        ));
        assert!(http.requests().is_empty());
    }

    #[test]
    fn the_key_never_appears_in_debug_output_or_an_error() {
        let http = Arc::new(FakeHttp::default());
        let adapter = adapter(&http);
        assert!(!format!("{adapter:?}").contains(KEY));
        // A remote that echoes the key in its error message: the text is redacted by the
        // process redactor only for keys the process knows; the 401 path never repeats the body.
        http.push(Ok(FakeHttp::json(
            401,
            &json!({"error": {"message": format!("bad key {KEY}")}}),
        )));
        let error = adapter.ask(&request(Tier::Sonnet, MODEL, "p")).unwrap_err();
        assert!(!error.to_string().contains(KEY));
    }

    #[test]
    fn a_missing_key_is_unavailable_and_names_only_the_variable() {
        // The test environment has no key by default; if a developer has one, skip.
        if std::env::var(env::ANTHROPIC_API_KEY).is_ok() {
            return;
        }
        let http = Arc::new(FakeHttp::default());
        let error = AnthropicApi::from_env(http).unwrap_err();
        assert_eq!(
            error,
            ProviderError::Unavailable {
                reason: "ANTHROPIC_API_KEY is not set".to_owned()
            }
        );
    }
}
