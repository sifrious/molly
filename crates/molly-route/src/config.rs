//! The routing config (`routing-config.v1`). Every threshold, model and sensitive glob the
//! router uses comes from here (decision 4); nothing in code is a default.

use serde::Deserialize;

use crate::vocab::{self, Tier};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema_version: String,
    pub models: Models,
    pub transport: Transport,
    pub opus: Opus,
    pub haiku: Haiku,
    #[serde(default)]
    pub local: Option<Local>,
    pub escalation: Escalation,
    pub budget: Budget,
    pub sensitive_paths: Vec<SensitivePaths>,
    /// 1.1, keyed by model id.
    #[serde(default)]
    pub prices: Option<std::collections::BTreeMap<String, Price>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Models {
    #[serde(default)]
    pub local: Option<String>,
    pub haiku: String,
    pub sonnet: String,
    pub opus: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transport {
    pub claude: String,
    pub fallback: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opus {
    pub min_authorized_files: u32,
    pub from_attempt: u32,
    pub on_sensitive_area: bool,
    pub on_diverged: bool,
    pub on_person_mapping: bool,
    pub on_tarpit_accidental: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Haiku {
    pub enabled: bool,
    pub max_authorized_files: u32,
    pub change_kinds: Vec<String>,
    pub max_web_diff_lines: u32,
    pub require_one_to_one: bool,
    pub require_clean_tarpit_baseline: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Local {
    pub enabled: bool,
    pub change_kinds: Vec<String>,
    /// 1.1. Default 1.
    #[serde(default)]
    pub max_authorized_files: Option<u32>,
    /// 1.1. Default `haiku.max_web_diff_lines`.
    #[serde(default)]
    pub max_web_diff_lines: Option<u32>,
    /// 1.1. Default true.
    #[serde(default)]
    pub require_clean_tarpit_baseline: Option<bool>,
}

/// 1.1. Metered prices of one model, in US dollars per million tokens.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
    #[serde(default)]
    pub cache_read_per_mtok: Option<f64>,
    #[serde(default)]
    pub cache_write_per_mtok: Option<f64>,
    #[serde(default)]
    pub as_of: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Escalation {
    pub haiku_fails_to_sonnet: u32,
    pub sonnet_fails_to_opus: u32,
    pub same_fingerprint_to_opus: u32,
    pub opus_fail: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub attempts_per_task: u32,
    pub attempts_per_fingerprint: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SensitivePaths {
    pub area: String,
    pub globs: Vec<String>,
}

impl Config {
    /// Parse and check a routing config. Everything the schema forbids is an error here.
    pub fn parse(text: &str) -> Result<Config, String> {
        let config: Config =
            serde_json::from_str(text).map_err(|e| format!("routing config: {e}"))?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), String> {
        let bad = |what: &str| Err(format!("routing config: {what}"));
        if self.schema_version != "routing-config.v1" {
            return bad(&format!("unknown schema_version {:?}", self.schema_version));
        }
        for (name, model) in [
            ("models.haiku", Some(&self.models.haiku)),
            ("models.sonnet", Some(&self.models.sonnet)),
            ("models.opus", Some(&self.models.opus)),
            ("models.local", self.models.local.as_ref()),
        ] {
            if let Some(model) = model
                && !vocab::model_id(model)
            {
                return bad(&format!("{name} is not a model id"));
            }
        }
        if !matches!(
            self.transport.claude.as_str(),
            "claude-code" | "anthropic-api"
        ) {
            return bad("transport.claude must be claude-code or anthropic-api");
        }
        if !matches!(self.transport.fallback.as_str(), "none" | "anthropic-api") {
            return bad("transport.fallback must be none or anthropic-api");
        }
        if self.opus.min_authorized_files < 2 {
            return bad("opus.min_authorized_files must be at least 2");
        }
        if !(2..=3).contains(&self.opus.from_attempt) {
            return bad("opus.from_attempt must be 2 or 3");
        }
        if self.haiku.max_authorized_files != 1 {
            return bad("haiku.max_authorized_files must be 1");
        }
        if self.haiku.max_web_diff_lines < 1 {
            return bad("haiku.max_web_diff_lines must be at least 1");
        }
        let kinds = self
            .haiku
            .change_kinds
            .iter()
            .chain(self.local.iter().flat_map(|l| &l.change_kinds));
        for kind in kinds {
            if !vocab::CHANGE_KINDS.contains(&kind.as_str()) {
                return bad(&format!("unknown change kind {kind:?}"));
            }
        }
        if self.escalation.haiku_fails_to_sonnet < 1 || self.escalation.sonnet_fails_to_opus < 1 {
            return bad("escalation counts must be at least 1");
        }
        if self.escalation.same_fingerprint_to_opus < 2 {
            return bad("escalation.same_fingerprint_to_opus must be at least 2");
        }
        if self.escalation.opus_fail != "ask" {
            return bad("escalation.opus_fail must be ask");
        }
        if self.budget.attempts_per_task < 1 || self.budget.attempts_per_fingerprint < 1 {
            return bad("budget counts must be at least 1");
        }
        if let Some(local) = &self.local {
            if local.max_authorized_files == Some(0) {
                return bad("local.max_authorized_files must be at least 1");
            }
            if local.max_web_diff_lines == Some(0) {
                return bad("local.max_web_diff_lines must be at least 1");
            }
        }
        for (model, price) in self.prices.iter().flatten() {
            if !vocab::model_id(model) {
                return bad(&format!("prices key {model:?} is not a model id"));
            }
            let amounts = [
                Some(price.input_per_mtok),
                Some(price.output_per_mtok),
                price.cache_read_per_mtok,
                price.cache_write_per_mtok,
            ];
            if amounts
                .into_iter()
                .flatten()
                .any(|p| !p.is_finite() || p < 0.0)
            {
                return bad(&format!(
                    "prices of {model} must be finite and not negative"
                ));
            }
        }
        for entry in &self.sensitive_paths {
            if !vocab::SENSITIVE_AREAS.contains(&entry.area.as_str()) {
                return bad(&format!("unknown sensitive area {:?}", entry.area));
            }
            if entry.globs.is_empty() {
                return bad("a sensitive_paths entry needs at least one glob");
            }
            if let Some(glob) = entry.globs.iter().find(|g| !vocab::repo_path(g)) {
                return bad(&format!("sensitive glob {glob:?} is not a repository path"));
            }
        }
        Ok(())
    }

    /// The model a tier sends, or `None` when the config names none (only `local`).
    pub fn model(&self, tier: Tier) -> Option<&str> {
        match tier {
            Tier::Local => self.models.local.as_deref(),
            Tier::Haiku => Some(&self.models.haiku),
            Tier::Sonnet => Some(&self.models.sonnet),
            Tier::Opus => Some(&self.models.opus),
        }
    }

    /// The provider a tier goes to: Ollama for `local`, `transport.claude` otherwise.
    pub fn provider(&self, tier: Tier) -> &str {
        match tier {
            Tier::Local => "ollama",
            _ => &self.transport.claude,
        }
    }
}
