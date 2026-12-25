//! `MOLLY_PROVIDERS`: the providers a Molly process may build, as an allow-list.
//!
//! Unset or empty means every provider, as before the setting existed. A list only narrows:
//! it never adds a provider a workflow does not list, and `anthropic-api` still needs
//! molly-settings `usage.allow_metered`. A provider the list leaves out is never built, so
//! nothing is sent to it, and the refusal names the setting.

use std::fmt;

use crate::{ProviderKind, env};

/// The code of the refusal for a provider the allow-list leaves out.
pub const PROVIDER_EXCLUDED: &str = "provider_excluded";

/// The code of a `MOLLY_PROVIDERS` value that is not a list of provider ids.
pub const PROVIDERS_SETTING_INVALID: &str = "providers_setting_invalid";

/// Every provider, in the order messages name them.
const EVERY: [ProviderKind; 3] = [
    ProviderKind::Ollama,
    ProviderKind::ClaudeCode,
    ProviderKind::AnthropicApi,
];

/// Where a setting was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A variable of the process environment.
    Process,
    /// A line of the Molly env file.
    EnvFile,
}

impl Source {
    fn phrase(self) -> &'static str {
        match self {
            Source::Process => "in the process environment",
            Source::EnvFile => "in the Molly env file",
        }
    }
}

/// Why `MOLLY_PROVIDERS` is not an allow-list. The value is never repeated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowListError {
    /// Entry `entry` (counted from 1) is not `ollama`, `claude-code`, `anthropic-api` or `claude`.
    UnknownProvider { entry: usize },
    /// The value has commas or spaces and no id.
    NoProvider,
}

impl fmt::Display for AllowListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = env::MOLLY_PROVIDERS;
        match self {
            AllowListError::UnknownProvider { entry } => write!(
                f,
                "{PROVIDERS_SETTING_INVALID}: entry {entry} of {name} is not a provider id. Use ollama, claude-code, anthropic-api or claude, separated by commas."
            ),
            AllowListError::NoProvider => write!(
                f,
                "{PROVIDERS_SETTING_INVALID}: {name} names no provider. Use ollama, claude-code, anthropic-api or claude, separated by commas, or leave it unset for every provider."
            ),
        }
    }
}

impl std::error::Error for AllowListError {}

/// The providers a process may build.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AllowList {
    /// `None`: the setting is unset or empty, so every provider is allowed.
    kinds: Option<Vec<ProviderKind>>,
}

impl AllowList {
    /// Every provider: what an unset or empty `MOLLY_PROVIDERS` means.
    pub fn every() -> AllowList {
        AllowList::default()
    }

    /// The allow-list `value` names: provider ids separated by commas. `claude` stands for
    /// both Claude transports, `claude-code` and `anthropic-api`. Spaces around an id and a
    /// trailing comma are ignored. An empty value is every provider.
    ///
    /// # Errors
    ///
    /// [`AllowListError`] for an id that is not a provider and for a value with no id.
    pub fn parse(value: &str) -> Result<AllowList, AllowListError> {
        if value.trim().is_empty() {
            return Ok(AllowList::every());
        }
        let mut kinds: Vec<ProviderKind> = Vec::new();
        let mut entry = 0;
        for id in value.split(',').map(str::trim) {
            if id.is_empty() {
                continue;
            }
            entry += 1;
            let named: &[ProviderKind] = match id {
                "claude" => &[ProviderKind::ClaudeCode, ProviderKind::AnthropicApi],
                other => match ProviderKind::parse(other) {
                    Some(ProviderKind::Ollama) => &[ProviderKind::Ollama],
                    Some(ProviderKind::ClaudeCode) => &[ProviderKind::ClaudeCode],
                    Some(ProviderKind::AnthropicApi) => &[ProviderKind::AnthropicApi],
                    None => return Err(AllowListError::UnknownProvider { entry }),
                },
            };
            for kind in named {
                if !kinds.contains(kind) {
                    kinds.push(*kind);
                }
            }
        }
        if kinds.is_empty() {
            return Err(AllowListError::NoProvider);
        }
        Ok(AllowList { kinds: Some(kinds) })
    }

    /// True when the setting is unset or empty.
    pub fn is_every(&self) -> bool {
        self.kinds.is_none()
    }

    /// Whether `kind` may be built.
    pub fn allows(&self, kind: ProviderKind) -> bool {
        self.kinds
            .as_ref()
            .is_none_or(|kinds| kinds.contains(&kind))
    }

    /// The providers that may be built, in the contract's order.
    pub fn allowed(&self) -> Vec<ProviderKind> {
        EVERY
            .into_iter()
            .filter(|kind| self.allows(*kind))
            .collect()
    }
}

/// The refusal for a provider `MOLLY_PROVIDERS` leaves out. Nothing was sent to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excluded {
    /// The provider that was asked for.
    pub kind: ProviderKind,
    /// Where `MOLLY_PROVIDERS` was read.
    pub source: Source,
    /// The providers the setting allows.
    pub allowed: Vec<ProviderKind>,
}

impl fmt::Display for Excluded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let allowed: Vec<&str> = self.allowed.iter().map(|kind| kind.as_str()).collect();
        write!(
            f,
            "{PROVIDER_EXCLUDED}: {} {} leaves out provider `{}` and allows {}. Nothing was sent to `{}`.",
            env::MOLLY_PROVIDERS,
            self.source.phrase(),
            self.kind.as_str(),
            allowed.join(", "),
            self.kind.as_str(),
        )
    }
}

impl std::error::Error for Excluded {}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(value: &str) -> Vec<&'static str> {
        AllowList::parse(value)
            .expect("an allow-list")
            .allowed()
            .iter()
            .map(|kind| kind.as_str())
            .collect()
    }

    #[test]
    fn unset_or_empty_allows_every_provider() {
        assert!(AllowList::every().is_every());
        for value in ["", "  ", "\t"] {
            let list = AllowList::parse(value).expect("an allow-list");
            assert!(list.is_every(), "{value:?}");
            assert_eq!(list, AllowList::every());
        }
        assert_eq!(allowed(""), ["ollama", "claude-code", "anthropic-api"]);
    }

    #[test]
    fn claude_is_both_claude_transports_and_never_ollama() {
        let list = AllowList::parse("claude").expect("an allow-list");
        assert!(!list.is_every());
        assert!(!list.allows(ProviderKind::Ollama));
        assert!(list.allows(ProviderKind::ClaudeCode));
        assert!(list.allows(ProviderKind::AnthropicApi));
    }

    #[test]
    fn a_list_allows_exactly_the_ids_it_names() {
        assert_eq!(allowed("ollama"), ["ollama"]);
        assert_eq!(allowed("claude-code"), ["claude-code"]);
        assert_eq!(allowed("anthropic-api"), ["anthropic-api"]);
        assert_eq!(
            allowed(" claude-code , ollama, "),
            ["ollama", "claude-code"]
        );
        assert_eq!(
            allowed("ollama,claude"),
            ["ollama", "claude-code", "anthropic-api"]
        );
        assert_eq!(
            allowed("claude,claude-code"),
            ["claude-code", "anthropic-api"]
        );
        // Naming every provider is a list, not the unset setting, and allows the same three.
        assert!(!AllowList::parse("ollama,claude").expect("list").is_every());
    }

    #[test]
    fn an_unknown_id_is_a_named_error_that_does_not_repeat_it() {
        for (value, entry) in [
            ("claud", 1),
            ("Claude", 1),
            ("ollama,openai", 2),
            ("claude, ,gpt-oss:20b", 2),
            ("claude;ollama", 1),
        ] {
            let error = AllowList::parse(value).expect_err(value);
            assert_eq!(error, AllowListError::UnknownProvider { entry });
            let text = error.to_string();
            assert!(text.starts_with("providers_setting_invalid: "), "{text}");
            assert!(text.contains("MOLLY_PROVIDERS"), "{text}");
            for word in ["claud ", "openai", "gpt-oss", "Claude", ";"] {
                assert!(!text.contains(word), "{text} repeats {word}");
            }
        }
    }

    #[test]
    fn separators_without_an_id_are_an_error() {
        for value in [",", " , ,"] {
            assert_eq!(AllowList::parse(value), Err(AllowListError::NoProvider));
        }
        let text = AllowListError::NoProvider.to_string();
        assert!(text.starts_with("providers_setting_invalid: "), "{text}");
    }

    #[test]
    fn the_refusal_names_the_code_the_setting_and_where_it_was_read() {
        let refusal = Excluded {
            kind: ProviderKind::Ollama,
            source: Source::EnvFile,
            allowed: AllowList::parse("claude").expect("list").allowed(),
        };
        assert_eq!(
            refusal.to_string(),
            "provider_excluded: MOLLY_PROVIDERS in the Molly env file leaves out provider `ollama` and allows claude-code, anthropic-api. Nothing was sent to `ollama`."
        );
    }
}
