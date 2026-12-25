//! What a run from a hand-off needs beyond its options: the hand-off and routing config files,
//! where providers come from, whether metered requests are allowed, and who resolves a pin.
//!
//! `molly-core run` builds the real [`Wiring`]: [`SystemProviders`] over molly-provider's
//! transports, `molly_gate::gate::resolve_pin`, and `usage.allow_metered` from molly-settings.
//! Tests hand in fake providers and a gate home in a temp folder. A run without a hand-off uses
//! [`Wiring::local`], which builds no provider and resolves no pin.

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use molly_provider::AllowList;
use molly_provider::{
    Inference as ProviderInference, Provider, ProviderConfig, ProviderKind, build_providers,
};
use serde_json::Value;

use crate::loop_gate::LoopGate;
use crate::workflow::Workflow;

/// Why a provider is not used for a request. Both stop the run before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// `anthropic-api` without `usage.allow_metered: true` (exit 5 `metered_not_allowed`).
    MeteredNotAllowed(String),
    /// The workflow does not allow or list the provider, or it cannot be built (exit 5
    /// `route_refused`: the route chose a provider this run may not use).
    NotAllowed(String),
}

impl Refused {
    #[must_use]
    pub fn detail(&self) -> &str {
        match self {
            Refused::MeteredNotAllowed(detail) | Refused::NotAllowed(detail) => detail,
        }
    }

    /// The `error_kind` the journal records for it.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Refused::MeteredNotAllowed(_) => "metered_not_allowed",
            Refused::NotAllowed(_) => "provider_refused",
        }
    }
}

/// Where the providers of a run come from.
pub trait Providers {
    /// The provider of `kind` for `workflow`. [`allowed`] has already said yes.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the provider cannot be built.
    fn get(&self, workflow: &Workflow, kind: ProviderKind) -> Result<Arc<dyn Provider>, Refused>;
}

/// Whether `workflow` may send a request to `kind`: its `runtime.inference` allows it, its
/// `runtime.providers` lists it, `MOLLY_PROVIDERS` (`list`) does not leave it out, and a metered
/// provider also needs `allow_metered`, which is true only for the JSON value `true` in
/// molly-settings.
///
/// # Errors
///
/// The named refusal.
pub fn allowed(
    workflow: &Workflow,
    kind: ProviderKind,
    list: &AllowList,
    allow_metered: bool,
) -> Result<(), Refused> {
    let id = kind.as_str();
    if !workflow.inference().allows_provider(id) {
        return Err(Refused::NotAllowed(format!(
            "runtime.inference {} does not allow provider {id}",
            workflow.inference().as_str()
        )));
    }
    if !workflow.providers().iter().any(|listed| listed == id) {
        return Err(Refused::NotAllowed(format!(
            "runtime.providers does not list {id}"
        )));
    }
    if !list.allows(kind) {
        return Err(Refused::NotAllowed(format!(
            "provider_not_allowed:{id}: MOLLY_PROVIDERS allows only {list}"
        )));
    }
    if kind == ProviderKind::AnthropicApi && !allow_metered {
        return Err(Refused::MeteredNotAllowed(
            "provider anthropic-api is metered and molly-settings usage.allow_metered is not true"
                .to_owned(),
        ));
    }
    Ok(())
}

/// The providers of molly-provider over the real transports.
#[derive(Debug, Clone)]
pub struct SystemProviders {
    pub ollama_url: String,
    pub allow_metered: bool,
}

impl Providers for SystemProviders {
    fn get(&self, workflow: &Workflow, kind: ProviderKind) -> Result<Arc<dyn Provider>, Refused> {
        let inference =
            ProviderInference::parse(workflow.inference().as_str()).ok_or_else(|| {
                Refused::NotAllowed(format!(
                    "runtime.inference {} is unknown",
                    workflow.inference().as_str()
                ))
            })?;
        let config = ProviderConfig {
            ollama_url: Some(self.ollama_url.clone()),
            allow_metered: self.allow_metered,
        };
        let mut built =
            build_providers(inference, Some(&[kind]), &config).map_err(|error| match error {
                molly_provider::BuildError::MeteredNotAllowed => {
                    Refused::MeteredNotAllowed(error.to_string())
                }
                other => Refused::NotAllowed(other.to_string()),
            })?;
        let provider = built.pop().ok_or_else(|| {
            Refused::NotAllowed(format!("provider {} was not built", kind.as_str()))
        })?;
        Ok(Arc::from(provider))
    }
}

/// No provider: what a run without a hand-off has. Every request is refused by name.
#[derive(Debug, Clone, Copy)]
pub struct NoProviders;

impl Providers for NoProviders {
    fn get(&self, _workflow: &Workflow, kind: ProviderKind) -> Result<Arc<dyn Provider>, Refused> {
        Err(Refused::NotAllowed(format!(
            "provider {} needs a run from a hand-off (molly-core run --handoff --routing)",
            kind.as_str()
        )))
    }
}

/// Resolves a hand-off's `pinned_tier` against the decisions log, given the repository and the
/// task's id: `Ok(decision_id)` only when a person's `tier_pin` of that task to that tier is on
/// record (`molly_gate::gate::resolve_pin`).
pub type ResolvePin<'a> = &'a dyn Fn(&Value, &Path, &str) -> Result<String, String>;

/// Everything a run from a hand-off needs beyond [`crate::Options`].
pub struct Wiring<'a> {
    /// `handoff.json`, checked by `molly_gate::gate::check_handoff` before the run.
    pub handoff: Option<PathBuf>,
    /// `routing-config.json`.
    pub routing: Option<PathBuf>,
    pub providers: &'a dyn Providers,
    /// molly-settings `usage.allow_metered` is JSON `true`.
    pub allow_metered: bool,
    /// The providers this run may contact (`MOLLY_PROVIDERS`), whatever the workflow and the
    /// routing config name. The default allows every provider.
    pub allow_list: AllowList,
    pub resolve_pin: ResolvePin<'a>,
    /// Where each task's state root is bound (`run::bind_state`): `molly-core run` gives
    /// `<Molly home>/task-ledgers` when the Molly home exists. `None` binds nothing.
    pub ledger_index: Option<PathBuf>,
    /// The loop's records that this run has to work from.
    pub loop_gate: Option<&'a LoopGate>,
}

fn no_pin(_pin: &Value, _repo: &Path, _task: &str) -> Result<String, String> {
    Err("this run resolves no pin: it has no hand-off".to_owned())
}

impl Wiring<'static> {
    /// A run without a hand-off: no route, no provider beyond the workflow's own Ollama, no pin.
    #[must_use]
    pub fn local() -> Self {
        Wiring {
            handoff: None,
            routing: None,
            providers: &NoProviders,
            allow_metered: false,
            allow_list: AllowList::default(),
            resolve_pin: &no_pin,
            ledger_index: None,
            loop_gate: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The check of each request, for a route that differs from the one worked out before the run.
    #[test]
    fn a_request_to_a_provider_the_list_leaves_out_is_refused() {
        let text = include_str!("../fixtures/m1/workflow.yaml");
        let workflow = crate::load_workflow(text.as_bytes()).expect("workflow");
        let list = AllowList::parse("claude").expect("list");
        let refused = allowed(&workflow, ProviderKind::Ollama, &list, false).expect_err("refused");
        assert_eq!(refused.kind(), "provider_refused");
        assert!(refused.detail().starts_with("provider_not_allowed:ollama"));
        assert_eq!(
            allowed(
                &workflow,
                ProviderKind::Ollama,
                &AllowList::default(),
                false
            ),
            Ok(())
        );
    }
}
