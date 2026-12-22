//! Scoped custom agentic loop steps (install / project / subset) persisted as JSON.
//!
//! Users can add, edit, reorder, enable/disable, and delete custom steps in the Molly UI
//! (or on disk at `<state>/loop-steps.json`). Each step carries specific instructions
//! scoped to the whole Molly install, a specific project, or a subset (file path glob
//! or task tag/id prefix) and hooks into a stage of the agentic loop.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The default filename inside `<state>` where custom loop steps live.
pub const STEPS_FILE: &str = "loop-steps.json";

/// Scope level at which a custom step applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepScopeKind {
    /// Applies to every run on this Molly installation.
    Install,
    /// Applies to runs matching a project name or repository path.
    Project,
    /// Applies to runs touching a file path glob (e.g. `crates/molly-core/**`) or task id/tag.
    Subset,
}

impl StepScopeKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Project => "project",
            Self::Subset => "subset",
        }
    }
}

/// Where in the agentic loop a custom step attaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepHook {
    BeforeImplement,
    DuringImplement,
    AfterVerify,
    BeforeRepair,
    CustomStage,
}

impl StepHook {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeImplement => "before_implement",
            Self::DuringImplement => "during_implement",
            Self::AfterVerify => "after_verify",
            Self::BeforeRepair => "before_repair",
            Self::CustomStage => "custom_stage",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BeforeImplement => "Before Implement",
            Self::DuringImplement => "During Implement",
            Self::AfterVerify => "After Verify",
            Self::BeforeRepair => "Before Repair",
            Self::CustomStage => "Custom Stage",
        }
    }

    /// Whether this hook injects instructions on an initial implement attempt or repair attempt.
    #[must_use]
    pub const fn applies_to_attempt(self, is_repair: bool) -> bool {
        match self {
            Self::BeforeImplement | Self::DuringImplement | Self::CustomStage => true,
            Self::BeforeRepair | Self::AfterVerify => is_repair,
        }
    }
}

/// One user-configured custom step in the agentic loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomStep {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub order: i32,
    pub hook: StepHook,
    pub scope_kind: StepScopeKind,
    #[serde(default)]
    pub scope_value: String,
    pub instructions: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub created_at_ms: u64,
    #[serde(default)]
    pub updated_at_ms: u64,
}

const fn default_true() -> bool {
    true
}

/// Current epoch milliseconds for timestamps.
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Path to `<state>/loop-steps.json`.
#[must_use]
pub fn store_path(state_root: &Path) -> PathBuf {
    state_root.join(STEPS_FILE)
}

/// Load custom steps from `<state>/loop-steps.json`. Missing file returns an empty list.
///
/// # Errors
///
/// Returns an error string if the file exists and cannot be read or parsed.
pub fn load_steps(state_root: &Path) -> Result<Vec<CustomStep>, String> {
    let path = store_path(state_root);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let mut steps: Vec<CustomStep> =
                serde_json::from_str(&text).map_err(|e| format!("parse {STEPS_FILE}: {e}"))?;
            steps.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
            Ok(steps)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("read {STEPS_FILE}: {error}")),
    }
}

/// Persist custom steps atomically to `<state>/loop-steps.json`.
///
/// # Errors
///
/// Returns an error string if serialization or writing fails.
pub fn save_steps(state_root: &Path, steps: &[CustomStep]) -> Result<(), String> {
    std::fs::create_dir_all(state_root).map_err(|e| format!("create state dir: {e}"))?;
    let mut ordered = steps.to_vec();
    ordered.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    let json =
        serde_json::to_string_pretty(&ordered).map_err(|e| format!("serialize steps: {e}"))?;
    let path = store_path(state_root);
    let tmp = state_root.join(format!(".{STEPS_FILE}.tmp"));
    std::fs::write(&tmp, json.as_bytes()).map_err(|e| format!("write temp steps: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("rename steps: {e}"))?;
    Ok(())
}

/// Validate a custom step before saving.
///
/// # Errors
///
/// Returns a human-readable reason when a required field is blank or malformed.
pub fn validate_step(step: &CustomStep) -> Result<(), String> {
    if step.name.trim().is_empty() {
        return Err("Step name is required.".to_owned());
    }
    if step.name.len() > 160 {
        return Err("Step name must be at most 160 characters.".to_owned());
    }
    if step.instructions.trim().is_empty() {
        return Err("Step instructions are required.".to_owned());
    }
    if step.instructions.len() > 32 * 1024 {
        return Err("Step instructions must be at most 32 KiB.".to_owned());
    }
    if step.scope_kind != StepScopeKind::Install && step.scope_value.trim().is_empty() {
        return Err(format!(
            "A scope value is required for {} scope.",
            step.scope_kind.as_str()
        ));
    }
    Ok(())
}

/// Whether `pattern` (supporting `*`, `**`, and `?`) matches `text`.
#[must_use]
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() || pat == "*" || pat == "**" {
        return true;
    }
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_dp(&p, &t)
}

fn glob_dp(p: &[char], t: &[char]) -> bool {
    let (m, n) = (p.len(), t.len());
    let mut dp = vec![vec![false; n + 1]; m + 1];
    dp[0][0] = true;
    for i in 1..=m {
        if p[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=m {
        for j in 1..=n {
            if p[i - 1] == '*' {
                let is_double = i >= 2 && p[i - 2] == '*';
                if is_double {
                    dp[i][j] = dp[i - 1][j] || dp[i][j - 1];
                } else {
                    dp[i][j] = dp[i - 1][j] || (t[j - 1] != '/' && dp[i][j - 1]);
                }
            } else if p[i - 1] == '?' {
                dp[i][j] = t[j - 1] != '/' && dp[i - 1][j - 1];
            } else {
                dp[i][j] = p[i - 1].eq_ignore_ascii_case(&t[j - 1]) && dp[i - 1][j - 1];
            }
        }
    }
    dp[m][n]
}

/// Whether one custom step matches the given project, task id, and target files.
#[must_use]
pub fn step_matches(step: &CustomStep, project: &str, task_id: &str, files: &[String]) -> bool {
    if !step.enabled {
        return false;
    }
    let scope = step.scope_value.trim();
    match step.scope_kind {
        StepScopeKind::Install => true,
        StepScopeKind::Project => {
            if scope.is_empty() || scope == "*" {
                return true;
            }
            let proj_lower = project.to_ascii_lowercase();
            let scope_lower = scope.to_ascii_lowercase();
            proj_lower == scope_lower
                || proj_lower.ends_with(&format!("/{scope_lower}"))
                || glob_matches(scope, project)
        }
        StepScopeKind::Subset => {
            if scope.is_empty() {
                return false;
            }
            if let Some(prefix) = scope.strip_prefix("task:") {
                return task_id
                    .to_ascii_lowercase()
                    .contains(&prefix.trim().to_ascii_lowercase());
            }
            files.iter().any(|file| {
                glob_matches(scope, file)
                    || file.starts_with(scope)
                    || file
                        .to_ascii_lowercase()
                        .contains(&scope.to_ascii_lowercase())
            })
        }
    }
}

/// Resolve all enabled custom steps matching the project, task, and target files, sorted by
/// specificity (install -> project -> subset) and then explicit `order`.
#[must_use]
pub fn resolve_steps<'a>(
    steps: &'a [CustomStep],
    project: &str,
    task_id: &str,
    files: &[String],
    is_repair: Option<bool>,
) -> Vec<&'a CustomStep> {
    let mut matched: Vec<&'a CustomStep> = steps
        .iter()
        .filter(|step| step_matches(step, project, task_id, files))
        .filter(|step| match is_repair {
            Some(repair) => step.hook.applies_to_attempt(repair),
            None => true,
        })
        .collect();
    matched.sort_by(|a, b| {
        scope_rank(a.scope_kind)
            .cmp(&scope_rank(b.scope_kind))
            .then_with(|| a.order.cmp(&b.order))
            .then_with(|| a.id.cmp(&b.id))
    });
    matched
}

const fn scope_rank(kind: StepScopeKind) -> u8 {
    match kind {
        StepScopeKind::Install => 0,
        StepScopeKind::Project => 1,
        StepScopeKind::Subset => 2,
    }
}

/// Format resolved custom steps into a deterministic prompt section.
#[must_use]
pub fn render_custom_instructions(steps: &[&CustomStep]) -> String {
    if steps.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nCustom loop step instructions (scoped):\n");
    for step in steps {
        let scope = if step.scope_kind == StepScopeKind::Install {
            "install".to_owned()
        } else {
            format!("{}:{}", step.scope_kind.as_str(), step.scope_value)
        };
        out.push_str(&format!(
            "- [{} | {} | {}]: {}\n",
            step.name,
            step.hook.as_str(),
            scope,
            step.instructions.trim()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(
        id: &str,
        scope_kind: StepScopeKind,
        scope_value: &str,
        hook: StepHook,
    ) -> CustomStep {
        CustomStep {
            id: id.to_owned(),
            name: format!("Step {id}"),
            enabled: true,
            order: 0,
            hook,
            scope_kind,
            scope_value: scope_value.to_owned(),
            instructions: format!("Follow rule {id}"),
            model: None,
            created_at_ms: 1,
            updated_at_ms: 1,
        }
    }

    #[test]
    fn resolves_install_project_and_subset_scopes_in_order() {
        let steps = vec![
            sample(
                "sub",
                StepScopeKind::Subset,
                "crates/molly-core/**",
                StepHook::BeforeImplement,
            ),
            sample(
                "proj",
                StepScopeKind::Project,
                "molly",
                StepHook::DuringImplement,
            ),
            sample(
                "inst",
                StepScopeKind::Install,
                "",
                StepHook::BeforeImplement,
            ),
            sample(
                "other",
                StepScopeKind::Project,
                "burdgen",
                StepHook::BeforeImplement,
            ),
            sample("rep", StepScopeKind::Install, "", StepHook::BeforeRepair),
        ];

        let impl_steps = resolve_steps(
            &steps,
            "/Users/mme/gits/sifrious/molly",
            "MME-9527",
            &["crates/molly-core/src/dashboard.rs".to_owned()],
            Some(false),
        );
        let ids: Vec<&str> = impl_steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["inst", "proj", "sub"]);

        let repair_steps = resolve_steps(
            &steps,
            "/Users/mme/gits/sifrious/molly",
            "MME-9527",
            &["crates/molly-core/src/dashboard.rs".to_owned()],
            Some(true),
        );
        let repair_ids: Vec<&str> = repair_steps.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(repair_ids, vec!["inst", "rep", "proj", "sub"]);
    }

    #[test]
    fn round_trips_steps_on_disk() {
        let dir = std::env::temp_dir().join(format!("molly-steps-test-{}", now_ms()));
        let steps = vec![
            sample("a", StepScopeKind::Install, "", StepHook::BeforeImplement),
            sample(
                "b",
                StepScopeKind::Subset,
                "src/Http/**",
                StepHook::AfterVerify,
            ),
        ];
        save_steps(&dir, &steps).expect("save");
        let loaded = load_steps(&dir).expect("load");
        assert_eq!(loaded, steps);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_scoped_instructions() {
        let s1 = sample("a", StepScopeKind::Install, "", StepHook::BeforeImplement);
        let s2 = sample("b", StepScopeKind::Subset, "src/**", StepHook::BeforeRepair);
        let rendered = render_custom_instructions(&[&s1, &s2]);
        assert!(rendered.contains("[Step a | before_implement | install]: Follow rule a"));
        assert!(rendered.contains("[Step b | before_repair | subset:src/**]: Follow rule b"));
    }
}
