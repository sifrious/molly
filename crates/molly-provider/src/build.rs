//! Builds the providers a workflow asks for, under its `runtime.inference` rule.

use std::fmt;
use std::sync::Arc;

use crate::allow::Excluded;
use crate::anthropic_api::AnthropicApi;
use crate::claude_code::ClaudeCode;
use crate::ollama::Ollama;
use crate::settings::{SettingError, Settings};
use crate::transport::{Http, Runner, SystemHttp, SystemRunner};
use crate::{Inference, Provider, ProviderError, ProviderKind, Secret, env};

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
    /// `MOLLY_PROVIDERS` leaves this provider out (`provider_excluded`). Nothing was built.
    Excluded(Excluded),
    /// `MOLLY_PROVIDERS` or the Molly env file cannot be used, so nothing is built.
    Setting(SettingError),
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
            BuildError::Excluded(refusal) => write!(f, "{refusal}"),
            BuildError::Setting(error) => write!(f, "{error}"),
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

/// [`build_providers`] over the given transports, under the settings of this process: its
/// environment, then the Molly env file ([`Settings::of_process`]).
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
    let settings = Settings::of_process().map_err(BuildError::Setting)?;
    build_providers_under(settings, inference, listed, config, http, runner)
}

/// [`build_providers_with`] under the given settings, so a test needs no environment.
///
/// A provider `MOLLY_PROVIDERS` leaves out is refused before it is built: no adapter exists
/// for it, so no probe and no request can reach it. Nothing else is built in its place.
///
/// # Errors
///
/// The same as [`build_providers`], and [`BuildError::Excluded`] for the first provider the
/// allow-list leaves out.
pub fn build_providers_under(
    settings: &Settings,
    inference: Inference,
    listed: Option<&[ProviderKind]>,
    config: &ProviderConfig,
    http: Arc<dyn Http>,
    runner: Arc<dyn Runner>,
) -> Result<Vec<Box<dyn Provider>>, BuildError> {
    let kinds = listed.unwrap_or_else(|| inference.default_providers());
    let value = |name: &str| settings.value(name).map(|value| value.expose().to_owned());
    let mut built: Vec<Box<dyn Provider>> = Vec::new();
    for &kind in kinds {
        if !inference.allows(kind) {
            return Err(BuildError::NotAllowed { kind });
        }
        if let Some(refusal) = settings.excluded(kind) {
            return Err(BuildError::Excluded(refusal));
        }
        if built.iter().any(|provider| provider.kind() == kind) {
            continue;
        }
        let provider: Box<dyn Provider> = match kind {
            ProviderKind::Ollama => {
                let url = config
                    .ollama_url
                    .clone()
                    .or_else(|| value(env::MOLLY_OLLAMA_URL))
                    .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_owned());
                let ollama = Ollama::new(&url, http.clone())
                    .map_err(|error| BuildError::Setup { kind, error })?;
                Box::new(ollama)
            }
            ProviderKind::ClaudeCode => {
                let program = value(env::MOLLY_CLAUDE_BIN).unwrap_or_else(|| "claude".to_owned());
                Box::new(ClaudeCode::new(&program, runner.clone()))
            }
            ProviderKind::AnthropicApi => {
                if !config.allow_metered {
                    return Err(BuildError::MeteredNotAllowed);
                }
                let key: Secret =
                    settings
                        .value(env::ANTHROPIC_API_KEY)
                        .cloned()
                        .ok_or_else(|| BuildError::Setup {
                            kind,
                            error: ProviderError::Unavailable {
                                reason: format!("{} is not set", env::ANTHROPIC_API_KEY),
                            },
                        })?;
                Box::new(AnthropicApi::new(key, http.clone()))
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

    /// Builds with `MOLLY_PROVIDERS` unset and no env file, whatever this machine has.
    fn build(
        inference: Inference,
        listed: Option<&[ProviderKind]>,
        config: &ProviderConfig,
    ) -> Result<Vec<ProviderKind>, BuildError> {
        build_under(&Settings::default(), inference, listed, config).0
    }

    /// Builds under `settings` over fakes. Returns the kinds built, how many HTTP requests
    /// were made and how many programs were run.
    fn build_under(
        settings: &Settings,
        inference: Inference,
        listed: Option<&[ProviderKind]>,
        config: &ProviderConfig,
    ) -> (Result<Vec<ProviderKind>, BuildError>, usize, usize) {
        let http = Arc::new(FakeHttp::default());
        let runner = Arc::new(FakeRunner::default());
        let built = build_providers_under(
            settings,
            inference,
            listed,
            config,
            http.clone(),
            runner.clone(),
        )
        .map(|providers| providers.iter().map(|provider| provider.kind()).collect());
        (built, http.requests().len(), runner.runs().len())
    }

    fn providers(value: &str) -> Settings {
        Settings::with_providers(value).expect("settings")
    }

    const METERED: ProviderConfig = ProviderConfig {
        ollama_url: None,
        allow_metered: true,
    };

    #[test]
    fn claude_only_builds_no_ollama_adapter_and_contacts_nothing() {
        let claude = providers("claude");
        let config = ProviderConfig::default();
        // A Claude workflow builds its Claude adapter. Nothing is probed or sent to build it.
        assert_eq!(
            build_under(&claude, Inference::Claude, None, &config),
            (Ok(vec![ProviderKind::ClaudeCode]), 0, 0)
        );
        // A mixed workflow lists Ollama first: the build stops there by name. No adapter of
        // any kind comes back, so there is nothing to probe and nothing to fall back to.
        let (built, requests, runs) = build_under(&claude, Inference::Mixed, None, &config);
        let Err(BuildError::Excluded(refusal)) = built else {
            panic!("built {built:?}");
        };
        assert_eq!(refusal.kind, ProviderKind::Ollama);
        assert_eq!((requests, runs), (0, 0));
        // The Claude half of the same workflow is still built when it is asked for alone.
        assert_eq!(
            build_under(
                &claude,
                Inference::Mixed,
                Some(&[ProviderKind::ClaudeCode]),
                &config
            ),
            (Ok(vec![ProviderKind::ClaudeCode]), 0, 0)
        );
    }

    #[test]
    fn a_model_only_ollama_serves_is_refused_by_name_under_claude_only() {
        // The `local` tier names an Ollama model, and only Ollama serves it.
        let kind = crate::provider_for(crate::Tier::Local, ProviderKind::ClaudeCode);
        assert_eq!(kind, ProviderKind::Ollama);
        for inference in [Inference::Mixed, Inference::LocalOnly] {
            let (built, requests, runs) = build_under(
                &providers("claude"),
                inference,
                Some(&[kind]),
                &ProviderConfig::default(),
            );
            let error = built.expect_err("refused");
            assert_eq!(
                error.to_string(),
                "provider_excluded: MOLLY_PROVIDERS in the process environment leaves out provider `ollama` and allows claude-code, anthropic-api. Nothing was sent to `ollama`."
            );
            assert_eq!((requests, runs), (0, 0));
        }
    }

    #[test]
    fn unset_builds_what_it_built_before() {
        let unset = Settings::default();
        let config = ProviderConfig::default();
        assert_eq!(
            build_under(&unset, Inference::LocalOnly, None, &config),
            (Ok(vec![ProviderKind::Ollama]), 0, 0)
        );
        assert_eq!(
            build_under(&unset, Inference::Claude, None, &config),
            (Ok(vec![ProviderKind::ClaudeCode]), 0, 0)
        );
        assert_eq!(
            build_under(&unset, Inference::Mixed, None, &config),
            (
                Ok(vec![ProviderKind::Ollama, ProviderKind::ClaudeCode]),
                0,
                0
            )
        );
        // An empty value is the unset setting.
        assert_eq!(
            build_under(&providers(""), Inference::Mixed, None, &config).0,
            Ok(vec![ProviderKind::Ollama, ProviderKind::ClaudeCode])
        );
        // The inference rule is still asked first, and its refusal is the one it always was.
        assert_eq!(
            build_under(
                &providers("ollama"),
                Inference::LocalOnly,
                Some(&[ProviderKind::ClaudeCode]),
                &config
            )
            .0,
            Err(BuildError::NotAllowed {
                kind: ProviderKind::ClaudeCode
            })
        );
    }

    #[test]
    fn ollama_only_still_works_and_builds_no_claude_adapter() {
        let local = providers("ollama");
        let config = ProviderConfig::default();
        assert_eq!(
            build_under(&local, Inference::LocalOnly, None, &config),
            (Ok(vec![ProviderKind::Ollama]), 0, 0)
        );
        assert_eq!(
            build_under(
                &local,
                Inference::Mixed,
                Some(&[ProviderKind::Ollama]),
                &config
            ),
            (Ok(vec![ProviderKind::Ollama]), 0, 0)
        );
        for listed in [ProviderKind::ClaudeCode, ProviderKind::AnthropicApi] {
            let (built, requests, runs) =
                build_under(&local, Inference::Claude, Some(&[listed]), &METERED);
            let Err(BuildError::Excluded(refusal)) = built else {
                panic!("built {built:?}");
            };
            assert_eq!(refusal.kind, listed);
            assert_eq!(refusal.allowed, [ProviderKind::Ollama]);
            assert_eq!((requests, runs), (0, 0));
        }
    }

    #[test]
    fn a_mixed_list_builds_exactly_what_it_names() {
        let config = ProviderConfig::default();
        assert_eq!(
            build_under(
                &providers("ollama,claude-code"),
                Inference::Mixed,
                None,
                &config
            )
            .0,
            Ok(vec![ProviderKind::Ollama, ProviderKind::ClaudeCode])
        );
        // `claude-code` alone leaves the metered API out, even with the metered setting on.
        let listed = [ProviderKind::ClaudeCode, ProviderKind::AnthropicApi];
        let (built, _, _) = build_under(
            &providers("claude-code"),
            Inference::Claude,
            Some(&listed),
            &METERED,
        );
        assert!(matches!(
            built,
            Err(BuildError::Excluded(Excluded {
                kind: ProviderKind::AnthropicApi,
                ..
            }))
        ));
        // `claude` allows the metered API and never turns it on: the setting still decides.
        assert_eq!(
            build_under(
                &providers("claude"),
                Inference::Claude,
                Some(&listed),
                &ProviderConfig::default()
            )
            .0,
            Err(BuildError::MeteredNotAllowed)
        );
    }

    #[test]
    fn the_adapters_take_their_settings_from_the_env_file() {
        let file = "MOLLY_PROVIDERS=claude\nANTHROPIC_API_KEY=sk-ant-file-0010\nMOLLY_CLAUDE_BIN=/opt/file-0011/claude\nMOLLY_OLLAMA_URL=http://10.0.0.5:11434\n";
        let settings = Settings::resolve(
            &|name| (name == "HOME").then(|| "/home/mary".to_owned()),
            &|_| Ok(file.to_owned()),
        )
        .expect("settings");
        let listed = [ProviderKind::ClaudeCode, ProviderKind::AnthropicApi];
        assert_eq!(
            build_under(&settings, Inference::Claude, Some(&listed), &METERED),
            (Ok(listed.to_vec()), 0, 0)
        );
        // Without a key the metered API is unavailable by name, as before.
        let (built, _, _) = build_under(
            &providers("claude"),
            Inference::Claude,
            Some(&[ProviderKind::AnthropicApi]),
            &METERED,
        );
        assert_eq!(
            built.expect_err("no key").to_string(),
            "provider `anthropic-api`: provider unavailable: ANTHROPIC_API_KEY is not set"
        );
        // The file's Ollama URL is not loopback: the refusal does not repeat it, and with
        // Claude only the URL is never looked at.
        let everything = Settings::resolve(
            &|name| (name == "HOME").then(|| "/home/mary".to_owned()),
            &|_| Ok("MOLLY_OLLAMA_URL=http://10.0.0.5:11434\n".to_owned()),
        )
        .expect("settings");
        let (built, requests, _) = build_under(
            &everything,
            Inference::LocalOnly,
            None,
            &ProviderConfig::default(),
        );
        let text = built.expect_err("not loopback").to_string();
        assert!(!text.contains("10.0.0.5"), "{text}");
        assert_eq!(requests, 0);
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
