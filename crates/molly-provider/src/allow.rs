//! The providers Molly may contact, from `MOLLY_PROVIDERS`: a comma-separated list of provider
//! names, or the shorthands `claude` and `all`. `src/Settings/AllowedProviders.php` reads the
//! same variable with the same names and rules. `docs/providers.md` explains it.

use std::fmt;

use crate::env_file::{ProviderSettings, ProviderSettingsError};
use crate::{ProviderKind, env};

/// Every name a list may hold, in the order a list is printed. `amp` and `typesafe` are
/// providers of the PHP package, which reads the same variable; no Rust adapter has them.
const NAMES: [&str; 6] = [
    "claude-code",
    "anthropic",
    "gemini",
    "ollama",
    "amp",
    "typesafe",
];

/// What the shorthand `claude` stands for.
const CLAUDE: [&str; 2] = ["claude-code", "anthropic"];

/// PHP's `trim()` characters, so both readers accept the same text.
const TRIMMED: [char; 6] = [' ', '\t', '\n', '\r', '\0', '\x0B'];

/// The providers a run may contact. The default allows every provider.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllowList {
    /// `None` allows every provider.
    names: Option<Vec<&'static str>>,
}

/// A `MOLLY_PROVIDERS` value that is not a list of providers. It allows nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllowListError(String);

impl fmt::Display for AllowListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "providers_invalid: {}. Use a comma-separated list of {}, claude, or all, or unset {} to allow every provider.",
            self.0,
            NAMES.join(", "),
            env::MOLLY_PROVIDERS
        )
    }
}

impl std::error::Error for AllowListError {}

impl AllowListError {
    /// A `MOLLY_PROVIDERS` in the environment of the process that is not text.
    pub(crate) fn not_utf8() -> AllowListError {
        AllowListError(format!("{} is not UTF-8 text", env::MOLLY_PROVIDERS))
    }
}

impl AllowList {
    /// The list of this process: `MOLLY_PROVIDERS` in its environment, else the same line of
    /// the Molly env file ([`ProviderSettings`]). A variable that is unset or blank in both
    /// allows every provider. A target repository's `.env` is never read.
    ///
    /// # Errors
    ///
    /// [`ProviderSettingsError`] for a value that is not a list of providers and for an env
    /// file that cannot be used.
    pub fn from_env() -> Result<AllowList, ProviderSettingsError> {
        ProviderSettings::of_process().map(|settings| settings.allow_list().clone())
    }

    /// Whether `value` is the blank text that allows every provider, as an unset variable does.
    pub(crate) fn is_blank(value: &str) -> bool {
        value.trim_matches(TRIMMED).is_empty()
    }

    /// Read a list. Names are trimmed and case-sensitive.
    ///
    /// # Errors
    ///
    /// [`AllowListError`] for an unknown name or an empty item.
    pub fn parse(value: &str) -> Result<AllowList, AllowListError> {
        if AllowList::is_blank(value) {
            return Ok(AllowList::default());
        }
        let mut named: Vec<&str> = Vec::new();
        for item in value.split(',').map(|item| item.trim_matches(TRIMMED)) {
            match item {
                "all" => named.extend(NAMES),
                "claude" => named.extend(CLAUDE),
                "anthropic-api" => named.push("anthropic"),
                "" => {
                    return Err(AllowListError(format!(
                        "{} has an empty item",
                        env::MOLLY_PROVIDERS
                    )));
                }
                name if NAMES.contains(&name) => named.push(name),
                unknown => {
                    return Err(AllowListError(format!(
                        "{} names {unknown:?}, which is not a provider",
                        env::MOLLY_PROVIDERS
                    )));
                }
            }
        }
        let names: Vec<&'static str> = NAMES
            .into_iter()
            .filter(|name| named.contains(name))
            .collect();
        Ok(AllowList {
            names: (names.len() < NAMES.len()).then_some(names),
        })
    }

    /// Whether Molly may contact `kind`.
    #[must_use]
    pub fn allows(&self, kind: ProviderKind) -> bool {
        self.allows_name(kind.as_str())
    }

    /// Whether Molly may contact the provider `name`. A provider that no list can name, such as
    /// a hosted endpoint of the dashboard's Ask panel, is allowed only without a list.
    #[must_use]
    pub fn allows_name(&self, name: &str) -> bool {
        // Existing workflows and accounting records call the same provider anthropic-api.
        let name = if name == "anthropic-api" {
            "anthropic"
        } else {
            name
        };
        self.names
            .as_ref()
            .is_none_or(|names| names.contains(&name))
    }

    /// Why `what` (a stage or a route) may not use `kind`, or `None` when it may.
    #[must_use]
    pub fn refusal(&self, what: &str, kind: ProviderKind, model: &str) -> Option<String> {
        if self.allows(kind) {
            return None;
        }
        let provider = kind.as_str();
        Some(format!(
            "provider_not_allowed:{provider}: {what} asks {provider} for model {model}, and {} allows only {self}. Molly does not switch to another provider.",
            env::MOLLY_PROVIDERS
        ))
    }
}

impl fmt::Display for AllowList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.names {
            None => f.write_str("all"),
            Some(names) => f.write_str(&names.join(", ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [ProviderKind; 3] = [
        ProviderKind::Ollama,
        ProviderKind::ClaudeCode,
        ProviderKind::AnthropicApi,
    ];

    fn allowed(value: &str) -> Vec<&'static str> {
        let list = AllowList::parse(value).expect(value);
        KINDS
            .into_iter()
            .filter(|kind| list.allows(*kind))
            .map(ProviderKind::as_str)
            .collect()
    }

    #[test]
    fn a_list_allows_what_it_names() {
        let every = vec!["ollama", "claude-code", "anthropic-api"];
        for value in [
            "",
            " \t\n",
            "all",
            "ollama,all",
            "claude,gemini,ollama,amp,typesafe",
        ] {
            assert_eq!(
                AllowList::parse(value),
                Ok(AllowList::default()),
                "{value:?}"
            );
            assert_eq!(allowed(value), every, "{value:?}");
        }
        assert_eq!(allowed("claude"), ["claude-code", "anthropic-api"]);
        assert_eq!(allowed("anthropic-api,ollama"), ["ollama", "anthropic-api"]);
        assert_eq!(allowed(" claude-code , claude-code"), ["claude-code"]);
        assert_eq!(allowed("ollama"), ["ollama"]);
        assert_eq!(allowed("claude,ollama"), every);
        assert!(allowed("amp,typesafe").is_empty());
        assert_eq!(
            AllowList::parse("ollama,claude").expect("list").to_string(),
            "claude-code, anthropic, ollama"
        );
    }

    #[test]
    fn a_value_that_is_not_a_list_is_an_error() {
        for value in [
            "claud",
            "Claude",
            "all,mistral",
            "claude,,ollama",
            "claude,",
            ",",
            "claude ollama",
            "null",
            "\u{a0}claude",
        ] {
            let error = AllowList::parse(value).expect_err(value).to_string();
            assert!(error.starts_with("providers_invalid: "), "{error}");
            assert!(error.contains("typesafe, claude, or all"), "{error}");
        }
    }

    #[test]
    fn a_refusal_names_the_stage_the_model_and_the_list() {
        let list = AllowList::parse("claude").expect("list");
        assert_eq!(
            list.refusal("stage patch", ProviderKind::ClaudeCode, "m"),
            None
        );
        let refusal = list
            .refusal("stage patch", ProviderKind::Ollama, "qwen3-coder:30b")
            .expect("refused");
        assert!(refusal.starts_with("provider_not_allowed:ollama: stage patch asks"));
        assert!(refusal.contains("qwen3-coder:30b"));
        assert!(refusal.contains("claude-code, anthropic"));
    }
}
