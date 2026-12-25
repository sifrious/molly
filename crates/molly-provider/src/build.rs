//! Builds the providers a workflow asks for, under its `runtime.inference` rule.

use std::fmt;
use std::sync::Arc;

use crate::anthropic_api::AnthropicApi;
use crate::claude_code::ClaudeCode;
use crate::env_file::{ProviderSettings, ProviderSettingsError};
use crate::ollama::Ollama;
use crate::transport::{Http, Runner, SystemHttp, SystemRunner};
use crate::{Inference, Provider, ProviderError, ProviderKind};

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
    /// The provider settings cannot be read (`MOLLY_PROVIDERS`, the Molly env file), so
    /// nothing is built.
    Settings(ProviderSettingsError),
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
            BuildError::Settings(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for BuildError {}

/// The providers to build: `listed` (`runtime.providers`) or, when absent, the inference
/// mode's defaults. Each is built over the real transports and under the settings of this
/// process ([`ProviderSettings::of_process`]); [`build_providers_with`] takes both, so a test
/// needs neither.
///
/// # Errors
///
/// [`BuildError`] for the first provider that is not allowed or cannot be set up, and for
/// settings that cannot be read.
pub fn build_providers(
    inference: Inference,
    listed: Option<&[ProviderKind]>,
    config: &ProviderConfig,
) -> Result<Vec<Box<dyn Provider>>, BuildError> {
    let settings = ProviderSettings::of_process().map_err(BuildError::Settings)?;
    build_providers_with(
        inference,
        listed,
        config,
        &settings,
        Arc::new(SystemHttp),
        Arc::new(SystemRunner),
    )
}

/// [`build_providers`] under the given settings and over the given transports.
///
/// # Errors
///
/// The same as [`build_providers`], without the settings that cannot be read.
pub fn build_providers_with(
    inference: Inference,
    listed: Option<&[ProviderKind]>,
    config: &ProviderConfig,
    settings: &ProviderSettings,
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
                    .as_deref()
                    .or(settings.ollama_url())
                    .unwrap_or(DEFAULT_OLLAMA_URL);
                let ollama = Ollama::new(url, http.clone())
                    .map_err(|error| BuildError::Setup { kind, error })?;
                Box::new(ollama)
            }
            ProviderKind::ClaudeCode => {
                let program = settings.claude_bin().unwrap_or("claude");
                Box::new(ClaudeCode::new(program, runner.clone()))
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

    /// Builds with no setting and no env file, whatever this machine has.
    fn build(
        inference: Inference,
        listed: Option<&[ProviderKind]>,
        config: &ProviderConfig,
    ) -> Result<Vec<ProviderKind>, BuildError> {
        build_providers_with(
            inference,
            listed,
            config,
            &ProviderSettings::default(),
            Arc::new(FakeHttp::default()),
            Arc::new(FakeRunner::default()),
        )
        .map(|providers| providers.iter().map(|provider| provider.kind()).collect())
    }

    /// The program the `claude-code` adapter runs and the address the Ollama adapter asks,
    /// under settings read from `file` (the env file) and `process` (the environment).
    fn program_and_address(
        process: &[(&str, &str)],
        file: &str,
        config: &ProviderConfig,
    ) -> (String, String) {
        let settings = ProviderSettings::resolve(
            &|name| {
                process
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, value)| value.into())
            },
            Some("/Users/someone/.molly"),
            &|_| Ok(file.to_owned()),
        )
        .expect("settings");
        let http = Arc::new(FakeHttp::default());
        let runner = Arc::new(FakeRunner::default());
        let providers = build_providers_with(
            Inference::Mixed,
            None,
            config,
            &settings,
            http.clone(),
            runner.clone(),
        )
        .expect("providers");
        for provider in &providers {
            let _ = provider.availability("a-model");
        }
        (
            runner.runs()[0].command.program.clone(),
            http.requests()[0].url.clone(),
        )
    }

    #[test]
    fn the_env_file_names_the_claude_program_and_the_ollama_address() {
        let config = ProviderConfig::default();
        assert_eq!(
            program_and_address(&[], "", &config),
            (
                "claude".to_owned(),
                "http://127.0.0.1:11434/api/tags".to_owned()
            )
        );
        let file =
            "MOLLY_CLAUDE_BIN=/opt/claude/bin/claude\nMOLLY_OLLAMA_URL=http://127.0.0.1:11500\n";
        assert_eq!(
            program_and_address(&[], file, &config),
            (
                "/opt/claude/bin/claude".to_owned(),
                "http://127.0.0.1:11500/api/tags".to_owned()
            )
        );
        // A variable of the process wins over the file, and `--ollama` wins over both.
        let process = [
            ("MOLLY_CLAUDE_BIN", "/usr/local/bin/claude"),
            ("MOLLY_OLLAMA_URL", "http://127.0.0.1:11600"),
        ];
        assert_eq!(
            program_and_address(&process, file, &config),
            (
                "/usr/local/bin/claude".to_owned(),
                "http://127.0.0.1:11600/api/tags".to_owned()
            )
        );
        let flag = ProviderConfig {
            ollama_url: Some("http://127.0.0.1:11700".to_owned()),
            allow_metered: false,
        };
        assert_eq!(
            program_and_address(&process, file, &flag).1,
            "http://127.0.0.1:11700/api/tags"
        );
    }

    #[test]
    fn a_settings_error_keeps_its_coded_message() {
        let error = ProviderSettingsError::EnvFileInvalid {
            line: 3,
            problem: "has no `=`",
        };
        let text = BuildError::Settings(error).to_string();
        assert!(
            text.starts_with("env_file_invalid: line 3 of the Molly env file has no `=`."),
            "{text}"
        );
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
