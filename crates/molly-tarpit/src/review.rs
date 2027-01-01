//! One Tarpit review: `ReviewChanges::handle()` (PR #159) through the wave 0 provider trait.
//!
//! The structure packet is checked against the files before the model is asked; the reply is
//! decoded and validated as PHP does. A valid review is cached under the digest of the exact
//! request, which holds every file's bytes, so a cached review is reused only for the same bytes,
//! the same model and the same prompt.

use std::time::Duration;

use molly_complexity::structure::{php_encode, to_php};
use molly_loop::handoff::{FieldError, TarpitOutput};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::Finding;
use crate::cache::{CachedReview, ReviewCache};
use crate::decode;
use crate::input::{self, Files, InputError};
use crate::observations;
use crate::prompt::{self, Framing};
use crate::provider::{Availability, Provider, ProviderError, ProviderKind, Request, Tier, Usage};
use crate::validate;

/// What sends a review and where it is cached.
pub struct Reviewer<'a> {
    pub provider: &'a dyn Provider,
    pub tier: Tier,
    /// The model name sent to the provider.
    pub model: String,
    pub framing: Framing,
    pub max_output_tokens: u32,
    pub max_prompt_tokens: Option<u32>,
    pub timeout: Duration,
    pub cache: &'a dyn ReviewCache,
}

/// The request that answered a review, for accounting. `None` on a cache hit: nothing was sent.
#[derive(Clone, Debug)]
pub struct Call {
    pub provider: ProviderKind,
    pub tier: Tier,
    /// The model the provider says answered.
    pub model: String,
    pub usage: Usage,
    pub request_ms: u64,
    pub prompt_sha256: String,
}

/// A validated review. It is advice for a person and the router: it passes nothing.
#[derive(Clone, Debug)]
pub struct Review {
    /// `checks.A` to `checks.G`, each `{status, evidence}`, as the model wrote them.
    pub checks: Value,
    pub findings: Vec<Finding>,
    /// `ReviewObservations::summary()` of the structure packet the reviewer was given.
    pub structure: Value,
    pub cache_key: String,
    pub cached: bool,
    pub call: Option<Call>,
}

impl Review {
    /// The review as PHP's `handle()` returns it: checks, findings, structure.
    pub fn to_value(&self) -> Value {
        json!({
            "checks": self.checks,
            "findings": self.findings.iter().map(Finding::to_value).collect::<Vec<_>>(),
            "structure": self.structure,
        })
    }

    /// The versioned document that hands the review of these files over.
    ///
    /// # Errors
    /// Every field that the schema refuses.
    pub fn to_handoff(&self, files: &[String]) -> Result<TarpitOutput, Vec<FieldError>> {
        TarpitOutput::from_review(self.to_value(), files)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReviewError {
    /// `REVIEW_EVIDENCE_INVALID` or `REVIEW_EVIDENCE_STALE`; the model was not asked.
    Evidence(String),
    /// A file is not UTF-8 text; the model was not asked.
    Input(InputError),
    /// The provider is not set up or its usage window is spent; the model was not asked.
    Unavailable(String),
    /// The request failed.
    Provider(ProviderError),
    /// `REVIEW_INVALID`: the reply is not a complete, consistent review.
    Invalid,
}

impl std::fmt::Display for ReviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReviewError::Evidence(message) => f.write_str(message),
            ReviewError::Input(error) => write!(f, "{error}"),
            ReviewError::Unavailable(reason) => write!(f, "REVIEW_PROVIDER_UNAVAILABLE: {reason}"),
            ReviewError::Provider(error) => write!(f, "REVIEW_PROVIDER_FAILED: {error}"),
            ReviewError::Invalid => f.write_str("REVIEW_INVALID: The model did not return a complete, consistent review of the supplied files and observations."),
        }
    }
}

impl std::error::Error for ReviewError {}

fn sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// Convert a decoded PHP value to JSON (lists stay lists, other arrays become objects).
pub(crate) fn php_to_json(value: &molly_phpjson::Value) -> Value {
    use molly_phpjson::Value as Php;
    match value {
        Php::Null => Value::Null,
        Php::Bool(flag) => Value::Bool(*flag),
        Php::Int(number) => json!(number),
        Php::Float(number) => json!(number),
        Php::Str(text) => Value::String(text.clone()),
        Php::Array(array) if array.is_list() => {
            Value::Array(array.iter().map(|(_, item)| php_to_json(item)).collect())
        }
        Php::Array(array) => {
            let mut map = Map::new();
            for (key, item) in array.iter() {
                map.insert(key.to_text(), php_to_json(item));
            }
            Value::Object(map)
        }
    }
}

/// `hasValidStructure()`, `findingsMatchFiles()` and `citationsMatch()` together: what a reply
/// (fresh or cached) must pass to be a review.
fn accept(
    decoded: &molly_phpjson::Value,
    after: &Files,
    structure: &Value,
) -> Option<validate::Valid> {
    let valid = validate::structure(decoded)?;
    (validate::findings_match_files(&valid.findings, after)
        && observations::citations_match(&valid.findings, structure))
    .then_some(valid)
}

impl Reviewer<'_> {
    /// The cache key of a request: provider kind, model, framing and the digests of the exact text sent.
    pub fn cache_key(&self, request: &prompt::Prompt) -> String {
        let key = json!({
            "version": 2,
            "provider": self.provider.kind().as_str(),
            "model": self.model,
            "framing": match self.framing { Framing::Chat => "chat", Framing::Single => "single" },
            "system_sha256": request.system.as_deref().map(sha256),
            "prompt_sha256": sha256(&request.prompt),
        });
        sha256(&php_encode(&key, false))
    }

    /// Review `after` against `before` for `task`. `structure` is a `ReviewObservations` packet
    /// for exactly these files; `None` reviews check F from the files alone, as PHP does.
    pub fn review(
        &self,
        task: &str,
        before: &Files,
        after: &Files,
        structure: Option<Value>,
    ) -> Result<Review, ReviewError> {
        let structure = structure
            .unwrap_or_else(|| observations::unmeasured(before, after, observations::NOT_SUPPLIED));
        if let Some(problem) = observations::problem(&structure, before, after) {
            return Err(ReviewError::Evidence(problem));
        }
        let input = input::encode(task, &structure, before, after).map_err(ReviewError::Input)?;
        let request_text = prompt::build(self.framing, &input);
        let cache_key = self.cache_key(&request_text);

        if let Some(cached) = self.cache.get(&cache_key)
            && let Some(review) = self.cached_review(&cached, &cache_key, &structure, after)
        {
            return Ok(review);
        }

        match self.provider.availability(&self.model) {
            Availability::Ready => {}
            Availability::Unavailable { reason } => return Err(ReviewError::Unavailable(reason)),
            Availability::WindowExhausted { .. } => {
                return Err(ReviewError::Unavailable(
                    "the usage window is spent".to_owned(),
                ));
            }
            Availability::MeteredNotAllowed => {
                return Err(ReviewError::Unavailable(
                    "the metered API is listed but usage.allow_metered is false".to_owned(),
                ));
            }
        }

        let prompt_sha256 = sha256(&request_text.prompt);
        let request = Request {
            tier: self.tier,
            model: self.model.clone(),
            system: request_text.system.clone(),
            prompt: request_text.prompt.clone(),
            prompt_sha256: prompt_sha256.clone(),
            max_output_tokens: self.max_output_tokens,
            max_prompt_tokens: self.max_prompt_tokens,
            timeout: self.timeout,
            tools: Vec::new(),
            keep_alive: None,
        };
        let reply = self.provider.ask(&request).map_err(ReviewError::Provider)?;
        // A reply cut off at the token limit is not a complete review, whatever it decodes to.
        if reply.truncated {
            return Err(ReviewError::Invalid);
        }

        let decoded = match self.framing {
            Framing::Chat => Some(decode::chat(&reply.text)),
            Framing::Single => decode::single(&reply.text),
        };
        let valid = decoded
            .as_ref()
            .and_then(|decoded| accept(decoded, after, &structure))
            .ok_or(ReviewError::Invalid)?;

        let checks = php_to_json(&molly_phpjson::Value::Array(valid.checks));
        let summary = observations::summary(&structure, &valid.findings);
        let review = Review {
            checks,
            findings: valid.findings,
            structure: summary,
            cache_key: cache_key.clone(),
            cached: false,
            call: Some(Call {
                provider: self.provider.kind(),
                tier: self.tier,
                model: reply.model.clone(),
                usage: reply.usage,
                request_ms: reply.request_ms,
                prompt_sha256,
            }),
        };
        // A review that cannot be cached is still a review; the next run asks again.
        let _ = self.cache.put(
            &cache_key,
            &CachedReview {
                model: reply.model,
                review: review.to_value(),
            },
        );

        Ok(review)
    }

    /// A cached review, put through the same validation as a fresh reply, against these files
    /// and this packet. A cache entry that fails it is ignored and the model is asked.
    fn cached_review(
        &self,
        cached: &CachedReview,
        cache_key: &str,
        structure: &Value,
        after: &Files,
    ) -> Option<Review> {
        let document = json!({
            "checks": cached.review.get("checks")?,
            "findings": cached.review.get("findings")?,
        });
        let valid = accept(&to_php(&document), after, structure)?;

        Some(Review {
            checks: php_to_json(&molly_phpjson::Value::Array(valid.checks)),
            structure: observations::summary(structure, &valid.findings),
            findings: valid.findings,
            cache_key: cache_key.to_owned(),
            cached: true,
            call: None,
        })
    }
}
