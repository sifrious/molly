//! Builds the providers a workflow asks for, under its `runtime.inference` rule.

use std::fmt;
use std::sync::Arc;

use crate::anthropic_api::AnthropicApi;
use crate::claude_code::ClaudeCode;
use crate::ollama::Ollama;
use crate::transport::{Http, Runner, SystemHttp, SystemRunner};
use crate::{Inference, Provider, ProviderError, ProviderKind, env};

/// Ollama's default address, the same default `molly-core run --ollama` has.
pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";

/// Settings outside the workflow file.
#[derive(Clone, Debug, Default)]
pub struct ProviderConfig {
    /// `--ollama`. It wins over `MOLLY_OLLAMA_URL`, which wins over the default.
    pub ollama_url: Option<String>,
    /// molly-settings `usage.allow_metered`.
    pub allow_metered: bool,
}

/// Why a provider was not built.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildError {
    /// `runtime.inference` does not allow this provider (`local-only` lists only Ollama).
    NotAllowed { kind: ProviderKind },
    /// `anthropic-api` is listed but `usage.allow_metered` is false.
    MeteredNotAllowed,
    /// The provider could not be set up (a URL that is not loopback, no key).
    Setup {
        kind: ProviderKind,
        error: ProviderError,
    },
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::NotAllowed { kind } => write!(
                f,
                "provider `{}` is not allowed by runtime.inference",
                kind.as_str()
            ),
            BuildError::MeteredNotAllowed => f.write_str(
                "provider `anthropic-api` is listed but usage.allow_metered is false in molly-settings",
            ),
            BuildError::Setup { kind, error } => write!(f, "provider `{}`: {error}", kind.as_str()),
        }
    }
}

impl std::error::Error for BuildError {}

/// The providers to build: `listed` (`runtime.providers`) or, when absent, the inference
/// mode's defaults. Each is built over the real transports; [`build_providers_with`] takes
/// the transports so a test needs none.
///
/// # Errors
///
/// [`BuildError`] for the first provider that is not allowed or cannot be set up.
pub fn build_providers(
    inference: Inference,
    listed: Option<&[ProviderKind]>,
    config: &ProviderConfig,
) -> Result<Vec<Box<dyn Provider>>, BuildError> {
    build_providers_with(
        inference,
        listed,
        config,
        Arc::new(SystemHttp),
        Arc::new(SystemRunner),
    )
}

/// [`build_providers`] over the given transports.
///
/// # Errors
///
/// The same as [`build_providers`].
pub fn build_providers_with(
    inference: Inference,
    listed: Option<&[ProviderKind]>,
    config: &ProviderConfig,
    http: Arc<dyn Http>,
    runner: Arc<dyn Runner>,
) -> Result<Vec<Box<dyn Provider>>, BuildError> {
    let kinds = listed.unwrap_or_else(|| inference.default_providers());
    let mut built: Vec<Box<dyn Provider>> = Vec::new();
    for &kind in kinds {
        if !inference.allows(kind) {
            return Err(BuildError::NotAllowed { kind });
        }
        if built.iter().any(|provider| provider.kind() == kind) {
            continue;
        }
        let provider: Box<dyn Provider> = match kind {
            ProviderKind::Ollama => {
                let url = config
                    .ollama_url
                    .clone()
                    .or_else(|| {
                        std::env::var(env::MOLLY_OLLAMA_URL)
                            .ok()
                            .filter(|value| !value.is_empty())
                    })
                    .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_owned());
                let ollama = Ollama::new(&url, http.clone())
                    .map_err(|error| BuildError::Setup { kind, error })?;
                Box::new(ollama)
            }
            ProviderKind::ClaudeCode => {
                let program = std::env::var(env::MOLLY_CLAUDE_BIN)
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "claude".to_owned());
                Box::new(ClaudeCode::new(&program, runner.clone()))
            }
            ProviderKind::AnthropicApi => {
                if !config.allow_metered {
                    return Err(BuildError::MeteredNotAllowed);
                }
                let api = AnthropicApi::from_env(http.clone())
                    .map_err(|error| BuildError::Setup { kind, error })?;
                Box::new(api)
            }
        };
        built.push(provider);
    }
    Ok(built)
}

#[cfg(test)]
mod tests {
    use crate::testing::{FakeHttp, FakeRunner};

    use super::*;

    fn build(
        inference: Inference,
        listed: Option<&[ProviderKind]>,
        config: &ProviderConfig,
    ) -> Result<Vec<ProviderKind>, BuildError> {
        build_providers_with(
            inference,
            listed,
            config,
            Arc::new(FakeHttp::default()),
            Arc::new(FakeRunner::default()),
        )
        .map(|providers| providers.iter().map(|provider| provider.kind()).collect())
    }

    #[test]
    fn local_only_builds_only_ollama() {
        let config = ProviderConfig::default();
        assert_eq!(
            build(Inference::LocalOnly, None, &config),
            Ok(vec![ProviderKind::Ollama])
        );
        assert_eq!(
            build(
                Inference::LocalOnly,
                Some(&[ProviderKind::ClaudeCode]),
                &config
            ),
            Err(BuildError::NotAllowed {
                kind: ProviderKind::ClaudeCode
            })
        );
    }

    #[test]
    fn a_claude_only_setup_never_builds_ollama() {
        let config = ProviderConfig::default();
        assert_eq!(
            build(Inference::Claude, None, &config),
            Ok(vec![ProviderKind::ClaudeCode])
        );
        assert_eq!(
            build(Inference::Claude, Some(&[ProviderKind::Ollama]), &config),
            Err(BuildError::NotAllowed {
                kind: ProviderKind::Ollama
            })
        );
    }

    #[test]
    fn mixed_builds_both_and_a_remote_ollama_is_still_refused() {
        let config = ProviderConfig::default();
        assert_eq!(
            build(Inference::Mixed, None, &config),
            Ok(vec![ProviderKind::Ollama, ProviderKind::ClaudeCode])
        );
        let remote = ProviderConfig {
            ollama_url: Some("http://10.0.0.5:11434".to_owned()),
            allow_metered: false,
        };
        assert!(matches!(
            build(Inference::Mixed, None, &remote),
            Err(BuildError::Setup {
                kind: ProviderKind::Ollama,
                ..
            })
        ));
    }

    #[test]
    fn the_metered_api_needs_the_setting() {
        assert_eq!(
            build(
                Inference::Claude,
                Some(&[ProviderKind::ClaudeCode, ProviderKind::AnthropicApi]),
                &ProviderConfig::default()
            ),
            Err(BuildError::MeteredNotAllowed)
        );
    }
}
