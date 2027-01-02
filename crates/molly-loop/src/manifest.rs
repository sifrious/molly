//! The captures of one run, and the environment that they were taken in.
//!
//! The same captures are taken before and after a repair, so the two manifests can be
//! compared side by side.

use crate::claim::is_repo_path;
use crate::digest::{self, is_commit, is_sha256};
use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// How close an environment is to the real one, from the closest down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Logs and existing records. Nothing is reproduced by writing there.
    ProductionReadOnly,
    /// Staging, or a copy with the same services.
    Staging,
    /// The local application with a real server, browser, queue, cache and database.
    LocalRealParts,
    /// An automated test. Only the application code is real.
    AutomatedFakes,
}

/// What another actor needs to repeat the run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Environment {
    pub commit: String,
    pub level: Option<Level>,
    pub versions: BTreeMap<String, String>,
    pub configuration: BTreeMap<String, String>,
    pub seed_data: String,
    /// The kind of user or program that ran it.
    pub actor: String,
    /// The browser or device, when the run used one.
    pub device: Option<String>,
    pub replay_command: String,
    /// The names of the secrets that the run needs. Their values are never stored.
    pub secrets: Vec<String>,
    /// How it differs from the real environment.
    pub differs_from_real: Vec<String>,
}

impl Environment {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let commit = is_commit(&self.commit);
        gaps.need(commit, format!("{field}.commit"), "not a full commit id");
        let level = self.level.is_some();
        gaps.need(level, format!("{field}.level"), "not given");
        let versions = !self.versions.is_empty();
        gaps.need(versions, format!("{field}.versions"), "nothing listed");
        for (name, version) in &self.versions {
            gaps.text(format!("{field}.versions.{name}"), version);
        }
        let configuration = !self.configuration.is_empty();
        let place = format!("{field}.configuration");
        gaps.need(configuration, place, "nothing listed");
        gaps.text(format!("{field}.seed_data"), &self.seed_data);
        gaps.text(format!("{field}.actor"), &self.actor);
        if let Some(device) = &self.device {
            gaps.text(format!("{field}.device"), device);
        }
        gaps.text(format!("{field}.replay_command"), &self.replay_command);
        self.check_secrets(field, gaps);
        if self.level != Some(Level::ProductionReadOnly) {
            let place = format!("{field}.differs_from_real");
            gaps.some(place.clone(), &self.differs_from_real);
            for difference in &self.differs_from_real {
                gaps.text(place.clone(), difference);
            }
        }
    }

    /// The refusals name the setting or the position, and never repeat a value.
    fn check_secrets(&self, field: &str, gaps: &mut Gaps<'_>) {
        for (i, secret) in self.secrets.iter().enumerate() {
            let place = format!("{field}.secrets[{i}]");
            gaps.text(place.clone(), secret);
            let only_name = !secret.contains('=');
            gaps.need(only_name, place, "give the name without a value");
        }
        for key in self.configuration.keys() {
            let public = !self.secrets.contains(key);
            let place = format!("{field}.configuration.{key}");
            gaps.need(public, place, "a secret is named and never stored");
        }
    }

    /// The fingerprint of the environment. The order of the two lists does not change it.
    #[must_use]
    pub fn sha256(&self) -> String {
        digest::of(&self.in_order())
    }

    fn in_order(&self) -> Self {
        let mut environment = self.clone();
        environment.secrets.sort();
        environment.differs_from_real.sort();
        environment
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CaptureKind {
    Screenshot,
    Recording,
    /// The output or log of a command, with its exit code.
    Output,
    /// A count or record that was saved, queued or sent.
    State,
}

/// One stored file that shows what happened in a case.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Capture {
    pub case: String,
    pub kind: Option<CaptureKind>,
    /// Whether the case is one that works, captured for comparison.
    pub is_control: bool,
    /// The path from the top of the repository.
    pub path: String,
    /// The SHA-256 of the file.
    pub sha256: String,
    /// What the file shows.
    pub description: String,
    pub story: Option<String>,
    /// Whether the file was checked for personal data and secrets.
    pub checked_for_secrets: bool,
}

impl Capture {
    fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.case"), &self.case);
        gaps.need(self.kind.is_some(), format!("{field}.kind"), "not given");
        let path = is_repo_path(&self.path);
        let why = "not a path from the top of the repository";
        gaps.need(path, format!("{field}.path"), why);
        let sha256 = is_sha256(&self.sha256);
        gaps.need(sha256, format!("{field}.sha256"), "not a SHA-256");
        gaps.text(format!("{field}.description"), &self.description);
        if let Some(story) = &self.story {
            gaps.text(format!("{field}.story"), story);
        }
        let place = format!("{field}.checked_for_secrets");
        let why = "not checked for personal data and secrets";
        gaps.need(self.checked_for_secrets, place, why);
    }
}

/// Every capture of one run, with the environment that they share.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Manifest {
    pub environment: Environment,
    pub captures: Vec<Capture>,
}

impl Manifest {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        self.environment
            .check(&format!("{field}.environment"), gaps);
        let place = format!("{field}.captures");
        let has = |control: bool| self.captures.iter().any(|c| c.is_control == control);
        gaps.need(has(false), place.clone(), "no capture of the case itself");
        gaps.need(has(true), place.clone(), "no capture of a control");
        let mut seen = BTreeSet::new();
        for (i, capture) in self.captures.iter().enumerate() {
            let place = format!("{place}[{i}]");
            capture.check(&place, gaps);
            let new = capture.kind.is_none() || seen.insert((&capture.case, capture.kind));
            gaps.need(new, place, "the case already has a capture of this kind");
        }
    }
}

/// The captures of one case and kind, side by side. `None` means that the capture is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub case: String,
    pub kind: Option<CaptureKind>,
    pub before: Option<Capture>,
    pub after: Option<Capture>,
}

/// Matches the captures of two manifests by case and kind, sorted by both.
///
/// Check the manifests first. When one has two captures of the same case and kind, which
/// [`Manifest::check`] refuses, only the first is used.
#[must_use]
pub fn compare(before: &Manifest, after: &Manifest) -> Vec<Pair> {
    let before = by_case(before);
    let after = by_case(after);
    let keys: BTreeSet<_> = before.keys().chain(after.keys()).copied().collect();
    let pair = |key: (&str, Option<CaptureKind>)| Pair {
        case: key.0.to_owned(),
        kind: key.1,
        before: before.get(&key).copied().cloned(),
        after: after.get(&key).copied().cloned(),
    };
    keys.into_iter().map(pair).collect()
}

fn by_case(manifest: &Manifest) -> BTreeMap<(&str, Option<CaptureKind>), &Capture> {
    let mut captures = BTreeMap::new();
    for capture in &manifest.captures {
        let key = (capture.case.as_str(), capture.kind);
        captures.entry(key).or_insert(capture);
    }
    captures
}

/// Whether both runs used the same environment, apart from the commit.
#[must_use]
pub fn same_setup(before: &Manifest, after: &Manifest) -> bool {
    let setup = |manifest: &Manifest| Environment {
        commit: String::new(),
        ..manifest.environment.in_order()
    };
    setup(before) == setup(after)
}
