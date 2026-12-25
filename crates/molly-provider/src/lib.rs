//! Model providers for Molly (agent R1). The trait, its types and the three adapters.
//!
//! The items in this file began as `contracts/wave0/rust/provider.rs` and keep its public
//! shape: names, fields, variants and method signatures. The adapters live in their own
//! modules: [`ollama`], [`claude_code`] and [`anthropic_api`]. They talk through the
//! [`Http`] and [`Runner`] traits, so tests use fakes and recorded replies and never
//! reach a model or the network.
//!
//! `MOLLY_PROVIDERS` narrows the providers a process may build ([`AllowList`]), and the four
//! provider settings may come from the Molly env file ([`Settings`]). A provider the list
//! leaves out is never built, so nothing is sent to it.
//!
//! Every attempt produces one [`AttemptUsage`]; R7 writes it into accounting.json
//! (`attempt.schema.json`: `tier`, `provider`, `usage`). A provider never logs a prompt,
//! a reply or a credential.

pub mod anthropic_api;
pub mod claude_code;
pub mod ollama;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod transport;

mod allow;
mod build;
mod http_curl;
mod settings;
mod text;

pub use allow::{
    AllowList, AllowListError, Excluded, PROVIDER_EXCLUDED, PROVIDERS_SETTING_INVALID, Source,
};
pub use build::{
    BuildError, DEFAULT_OLLAMA_URL, ProviderConfig, build_providers, build_providers_under,
    build_providers_with,
};
pub use settings::{
    ENV_FILE_INVALID, ENV_FILE_UNREADABLE, FILE_NAMES, SettingError, Settings, check_run,
};
pub use transport::{Http, HttpResponse, Runner, SystemHttp, SystemRunner, TransportError};

use std::fmt;
use std::time::Duration;

/// The model tier a route chose (`route.json` `decision.tier`, `common.schema.json#/$defs/tier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tier {
    Local,
    Haiku,
    Sonnet,
    Opus,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Local => "local",
            Tier::Haiku => "haiku",
            Tier::Sonnet => "sonnet",
            Tier::Opus => "opus",
        }
    }

    /// The tier named by `common.schema.json#/$defs/tier`, or `None`.
    pub fn parse(value: &str) -> Option<Tier> {
        match value {
            "local" => Some(Tier::Local),
            "haiku" => Some(Tier::Haiku),
            "sonnet" => Some(Tier::Sonnet),
            "opus" => Some(Tier::Opus),
            _ => None,
        }
    }
}

/// Which provider sent a request (`common.schema.json#/$defs/provider`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    Ollama,
    ClaudeCode,
    AnthropicApi,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Ollama => "ollama",
            ProviderKind::ClaudeCode => "claude-code",
            ProviderKind::AnthropicApi => "anthropic-api",
        }
    }

    /// The provider named by `common.schema.json#/$defs/provider`, or `None`.
    pub fn parse(value: &str) -> Option<ProviderKind> {
        match value {
            "ollama" => Some(ProviderKind::Ollama),
            "claude-code" => Some(ProviderKind::ClaudeCode),
            "anthropic-api" => Some(ProviderKind::AnthropicApi),
            _ => None,
        }
    }

    /// How a request is paid for (`attempt.schema.json` `usage.cost_class`).
    pub fn cost_class(self) -> CostClass {
        match self {
            ProviderKind::Ollama => CostClass::Local,
            ProviderKind::ClaudeCode => CostClass::Subscription,
            ProviderKind::AnthropicApi => CostClass::Metered,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostClass {
    Local,
    Subscription,
    Metered,
}

impl CostClass {
    pub fn as_str(self) -> &'static str {
        match self {
            CostClass::Local => "local",
            CostClass::Subscription => "subscription",
            CostClass::Metered => "metered",
        }
    }
}

/// One request. Molly builds the prompt (pack, task, feedback); the provider only sends it.
#[derive(Clone, Debug)]
pub struct Request {
    pub tier: Tier,
    /// The model name sent to the provider: a routing-config model or an Ollama tag.
    pub model: String,
    pub system: Option<String>,
    pub prompt: String,
    /// lower-case hex SHA-256 of the exact bytes sent; accounting's `prompt_sha256`.
    pub prompt_sha256: String,
    /// From the stage profile's `token_cap.completion_tokens`, or the stage default.
    pub max_output_tokens: u32,
    /// From the stage profile's `token_cap.prompt_tokens`. A provider that can count tokens before
    /// sending refuses with [`ProviderError::TokenCap`] instead of sending.
    pub max_prompt_tokens: Option<u32>,
    pub timeout: Duration,
    /// Tool names from the stage profile. Empty for patch stages: Molly applies every edit itself.
    /// Ollama refuses a non-empty list with [`ProviderError::Unsupported`].
    pub tools: Vec<String>,
    /// Ollama keep_alive and warm-up; ignored by Claude providers.
    pub keep_alive: Option<i64>,
}

/// Token counts the provider reported. A count it did not report is `None`, never 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
}

/// A reply. `text` is the model's answer only; Molly parses and checks it.
#[derive(Clone, Debug)]
pub struct Reply {
    pub text: String,
    /// The model name the provider says answered (may differ from the request, e.g. a dated id).
    pub model: String,
    pub usage: Usage,
    pub request_ms: u64,
    /// Ollama's total_duration; `None` for Claude providers.
    pub total_duration_ns: Option<u64>,
    /// Metered only: the price of this request in US dollars when the provider reports it.
    pub cost_usd: Option<f64>,
    /// The provider stopped because it reached `max_output_tokens`.
    pub truncated: bool,
}

/// What R7 records per attempt, whatever the outcome.
#[derive(Clone, Debug)]
pub struct AttemptUsage {
    pub attempt: u32,
    pub tier: Tier,
    pub provider: ProviderKind,
    pub model: String,
    pub usage: Usage,
    pub cost_class: CostClass,
    pub cost_usd: Option<f64>,
    pub request_ms: Option<u64>,
    /// SHA-256 of the route.json that chose this attempt, or `None` without routing.
    pub route_sha256: Option<String>,
}

impl AttemptUsage {
    /// The record for an attempt whose request was answered.
    pub fn answered(
        attempt: u32,
        tier: Tier,
        provider: ProviderKind,
        reply: &Reply,
        route_sha256: Option<String>,
    ) -> Self {
        AttemptUsage {
            attempt,
            tier,
            provider,
            model: reply.model.clone(),
            usage: reply.usage,
            cost_class: provider.cost_class(),
            cost_usd: reply.cost_usd,
            request_ms: Some(reply.request_ms),
            route_sha256,
        }
    }

    /// The record for an attempt that sent nothing or got no reply: every count is unknown.
    pub fn unanswered(
        attempt: u32,
        tier: Tier,
        provider: ProviderKind,
        model: &str,
        route_sha256: Option<String>,
    ) -> Self {
        AttemptUsage {
            attempt,
            tier,
            provider,
            model: model.to_owned(),
            usage: Usage::default(),
            cost_class: provider.cost_class(),
            cost_usd: None,
            request_ms: None,
            route_sha256,
        }
    }
}

impl Usage {
    /// The `usage` object of `attempt.schema.json`: a count not reported is `null`, never 0.
    pub fn to_json(&self, cost_class: CostClass, cost_usd: Option<f64>) -> serde_json::Value {
        serde_json::json!({
            "input_tokens": self.input_tokens,
            "output_tokens": self.output_tokens,
            "cache_read_tokens": self.cache_read_tokens,
            "cache_write_tokens": self.cache_write_tokens,
            "cost_class": cost_class.as_str(),
            "cost_usd": cost_usd,
        })
    }
}

impl AttemptUsage {
    /// The fields R7 adds to an attempt record in accounting.json: `tier`, `provider`,
    /// `usage` and `route_sha256`. `attempt`, `model` and the old fields are R7's to write.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "tier": self.tier.as_str(),
            "provider": self.provider.as_str(),
            "usage": self.usage.to_json(self.cost_class, self.cost_usd),
            "route_sha256": self.route_sha256,
        })
    }
}

impl AttemptUsage {
    /// The flat `result.attempt_usage` object R7 journals on a `model_request` entry:
    /// `tier`, `provider`, `model`, the four counts, `cost_usd` and `route_sha256`. A count
    /// not reported is `null`, never 0. `cost_usd` is set only for `anthropic-api`, and
    /// `model` is the one the provider says answered (the request's model when unanswered).
    pub fn to_journal_json(&self) -> serde_json::Value {
        serde_json::json!({
            "tier": self.tier.as_str(),
            "provider": self.provider.as_str(),
            "model": self.model,
            "input_tokens": self.usage.input_tokens,
            "output_tokens": self.usage.output_tokens,
            "cache_read_tokens": self.usage.cache_read_tokens,
            "cache_write_tokens": self.usage.cache_write_tokens,
            "cost_usd": if self.cost_class == CostClass::Metered { self.cost_usd } else { None },
            "route_sha256": self.route_sha256,
        })
    }
}

/// Whether a provider can take a request now. Checked before each attempt, never sends a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Ready,
    /// The provider is not set up: no `claude` on PATH, no login, no `ANTHROPIC_API_KEY`, no
    /// Ollama on the loopback URL, or the model is not installed. `reason` names which, never a secret.
    Unavailable {
        reason: String,
    },
    /// The Claude Code usage block is spent until `resets_at_ms` (Unix ms) when known.
    /// Maps to the exit-5 stop `usage_window_exhausted` unless routing allows a fallback.
    WindowExhausted {
        resets_at_ms: Option<u64>,
    },
    /// Metered API listed but molly-settings `usage.allow_metered` is false.
    MeteredNotAllowed,
}

/// Why a request failed. Each variant maps to an accounting outcome (`attempt.schema.json`).
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderError {
    /// Could not reach the provider or it is not set up. Outcome `model_unavailable`.
    Unavailable { reason: String },
    /// The request timed out. Outcome `model_unavailable`.
    Timeout { after: Duration },
    /// The usage window or rate limit refused the request. Outcome `model_unavailable`;
    /// the run stops with `usage_window_exhausted` (exit 5) when no fallback is allowed.
    RateLimited { retry_after: Option<Duration> },
    /// The prompt is over the stage profile's token cap; nothing was sent. Exit 5 `token_cap_reached`.
    TokenCap { prompt_tokens: u64, cap: u32 },
    /// The provider answered with something that is not a reply (bad JSON, an error object).
    /// Outcome `invalid_output`.
    Invalid { detail: String },
    /// The request asked for something this provider does not do (tools on Ollama).
    Unsupported { detail: String },
    /// The process was interrupted (signal, lease lost). Outcome `interrupted`.
    Interrupted,
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderError::Unavailable { reason } => write!(f, "provider unavailable: {reason}"),
            ProviderError::Timeout { after } => {
                write!(f, "provider timed out after {} s", after.as_secs())
            }
            ProviderError::RateLimited {
                retry_after: Some(after),
            } => {
                write!(
                    f,
                    "provider usage limit reached; retry after {} s",
                    after.as_secs()
                )
            }
            ProviderError::RateLimited { retry_after: None } => {
                write!(f, "provider usage limit reached")
            }
            ProviderError::TokenCap { prompt_tokens, cap } => {
                write!(
                    f,
                    "prompt is {prompt_tokens} tokens, over the stage cap of {cap}; not sent"
                )
            }
            ProviderError::Invalid { detail } => {
                write!(f, "provider returned an invalid reply: {detail}")
            }
            ProviderError::Unsupported { detail } => {
                write!(f, "provider does not support this request: {detail}")
            }
            ProviderError::Interrupted => write!(f, "request interrupted"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// A model provider. Implementations are `Send + Sync` so one value serves a whole run.
pub trait Provider: Send + Sync {
    fn kind(&self) -> ProviderKind;

    /// Checks setup and usage without sending a prompt.
    fn availability(&self, model: &str) -> Availability;

    /// Loads the model ahead of the first request. Ollama warms the model (today's warm-up);
    /// Claude providers return `Ok(())` without a request.
    fn warm(&self, model: &str, keep_alive: Option<i64>) -> Result<(), ProviderError>;

    /// Sends one request and waits for the reply. Never retries on its own: retries and escalation
    /// belong to the route (R2) and budget (R6). Never logs the prompt, the reply or a credential.
    fn ask(&self, request: &Request) -> Result<Reply, ProviderError>;
}

/// A credential read from the environment. `Debug` and `Display` never print it.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    /// Reads `name` from the environment. An unset or empty variable is `None`.
    pub fn from_env(name: &str) -> Option<Secret> {
        match std::env::var(name) {
            Ok(value) if !value.trim().is_empty() => Some(Secret(value)),
            _ => None,
        }
    }

    /// The only way to read the value: to put it in a request header or a child's environment.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Environment variables the providers read. Nothing else carries a credential. Each of
/// [`FILE_NAMES`] may also be a line of the Molly env file; the process environment wins.
pub mod env {
    /// Metered API key (decision 2). Read only when `anthropic-api` is built.
    pub const ANTHROPIC_API_KEY: &str = "ANTHROPIC_API_KEY";
    /// Optional path to the `claude` binary; otherwise `claude` on PATH.
    pub const MOLLY_CLAUDE_BIN: &str = "MOLLY_CLAUDE_BIN";
    /// Ollama URL; must be loopback http (model.rs check_local_model_url). `--ollama` wins over it.
    pub const MOLLY_OLLAMA_URL: &str = "MOLLY_OLLAMA_URL";
    /// The allow-list of providers this process may build: `ollama`, `claude-code`,
    /// `anthropic-api` and `claude` (both Claude transports), separated by commas. Unset or
    /// empty is every provider.
    pub const MOLLY_PROVIDERS: &str = "MOLLY_PROVIDERS";
    /// The absolute path of the Molly env file. Unset: `.env` in the Molly home. Read from the
    /// process environment only.
    pub const MOLLY_ENV_FILE: &str = "MOLLY_ENV_FILE";
}

/// `runtime.inference` values of the workflow file (workflow.schema.json).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inference {
    /// Existing: Ollama only, loopback only. No Claude provider is built.
    LocalOnly,
    /// New: Claude providers only; Ollama is never needed.
    Claude,
    /// New: Ollama and Claude, chosen per attempt by route.json.
    Mixed,
}

impl Inference {
    pub fn parse(value: &str) -> Option<Inference> {
        match value {
            "local-only" => Some(Inference::LocalOnly),
            "claude" => Some(Inference::Claude),
            "mixed" => Some(Inference::Mixed),
            _ => None,
        }
    }

    /// Providers built when `runtime.providers` is absent.
    pub fn default_providers(self) -> &'static [ProviderKind] {
        match self {
            Inference::LocalOnly => &[ProviderKind::Ollama],
            Inference::Claude => &[ProviderKind::ClaudeCode],
            Inference::Mixed => &[ProviderKind::Ollama, ProviderKind::ClaudeCode],
        }
    }

    /// Whether a provider may be listed under this inference mode.
    pub fn allows(self, kind: ProviderKind) -> bool {
        match self {
            Inference::LocalOnly => kind == ProviderKind::Ollama,
            Inference::Claude => kind != ProviderKind::Ollama,
            Inference::Mixed => true,
        }
    }
}

/// The provider for a routed tier: Ollama for `local`, the routing config's Claude transport otherwise.
pub fn provider_for(tier: Tier, claude: ProviderKind) -> ProviderKind {
    match tier {
        Tier::Local => ProviderKind::Ollama,
        Tier::Haiku | Tier::Sonnet | Tier::Opus => claude,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print() {
        let secret = Secret("sk-ant-example".to_owned());
        assert_eq!(format!("{secret:?}"), "Secret([redacted])");
        assert_eq!(format!("{secret}"), "[redacted]");
        assert_eq!(secret.expose(), "sk-ant-example");
    }

    #[test]
    fn local_only_builds_only_ollama() {
        assert!(Inference::LocalOnly.allows(ProviderKind::Ollama));
        assert!(!Inference::LocalOnly.allows(ProviderKind::ClaudeCode));
        assert!(!Inference::Claude.allows(ProviderKind::Ollama));
        assert_eq!(Inference::parse("claude"), Some(Inference::Claude));
        assert_eq!(Inference::parse("cloud"), None);
    }

    #[test]
    fn the_journal_object_is_flat_and_carries_the_answering_model() {
        let reply = Reply {
            text: String::new(),
            model: "claude-sonnet-5-5".to_owned(),
            usage: Usage {
                input_tokens: Some(1200),
                output_tokens: Some(300),
                cache_read_tokens: None,
                cache_write_tokens: None,
            },
            request_ms: 1,
            total_duration_ns: None,
            cost_usd: Some(0.5),
            truncated: false,
        };
        let record =
            AttemptUsage::answered(1, Tier::Sonnet, ProviderKind::ClaudeCode, &reply, None);
        assert_eq!(
            record.to_journal_json(),
            serde_json::json!({"tier": "sonnet", "provider": "claude-code", "model": "claude-sonnet-5-5",
                "input_tokens": 1200, "output_tokens": 300, "cache_read_tokens": null,
                "cache_write_tokens": null, "cost_usd": null, "route_sha256": null})
        );
    }

    #[test]
    fn unanswered_attempts_report_unknown_counts() {
        let record = AttemptUsage::unanswered(
            2,
            Tier::Opus,
            ProviderKind::ClaudeCode,
            "claude-opus-5-5",
            None,
        );
        assert_eq!(record.usage, Usage::default());
        assert_eq!(record.cost_class, CostClass::Subscription);
        assert_eq!(
            provider_for(Tier::Local, ProviderKind::ClaudeCode),
            ProviderKind::Ollama
        );
    }
}
