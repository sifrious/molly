//! The routing rules, top down. The order is frozen in `contracts/wave0/README.md`.

use serde_json::{Value, json};

use crate::config::Config;
use crate::handoff::Handoff;
use crate::vocab::Tier;
use crate::{Attempts, Baseline, glob};

/// Every fact a rule looks at, as `route.json` `inputs` records it.
pub struct Facts {
    /// `diverged` or `missing`. A `device_check` hand-off (handoff 1.1) is `missing` here,
    /// because route.v1 `inputs.verdict` takes only those two; `device_check` says so.
    pub verdict: String,
    pub device_check: bool,
    pub change_kind: String,
    pub authorized_files: u32,
    pub mapping_confirmed_by: String,
    pub one_to_one: bool,
    pub web_diff_lines: u64,
    pub sensitive_areas: Vec<String>,
    /// `(path, area, source)`: `glob:<glob>` from the routing config, or `handoff`.
    pub sensitive_matches: Vec<(String, String, String)>,
    pub baseline_status: String,
    /// The `inputs.tarpit_baseline` path that is missing or inconsistent, when one is.
    pub baseline_problem: Option<&'static str>,
    pub pinned: Option<Tier>,
    pub same_fingerprint_count: u32,
    /// local, haiku, sonnet, opus.
    pub fails: [u32; 4],
}

impl Facts {
    pub fn gather(
        handoff: &Handoff,
        config: &Config,
        baseline: &Baseline,
        baseline_problem: Option<&'static str>,
        attempts: &Attempts,
    ) -> Facts {
        // README "Sensitive matches" (route 1.1): one entry per (authorized file, area), files in
        // order, areas in config order; a hand-off fact naming the pair comes first (`handoff`),
        // else the first matching glob. A fact for a path or area the config does not list is
        // kept after them, so no fact Merry sent is ever dropped.
        let fact_names = |path: &str, area: &str| {
            handoff
                .facts
                .iter()
                .any(|f| f.path.as_deref() == Some(path) && f.area == area)
        };
        let mut matched_areas: Vec<String> = Vec::new();
        let mut matches: Vec<(String, String, String)> = Vec::new();
        for path in &handoff.authorized_files {
            for entry in &config.sensitive_paths {
                let source = if fact_names(path, &entry.area) {
                    Some("handoff".to_string())
                } else {
                    entry
                        .globs
                        .iter()
                        .find(|g| glob::matches(g, path))
                        .map(|g| format!("glob:{g}"))
                };
                if let Some(source) = source {
                    matches.push((path.clone(), entry.area.clone(), source));
                    if !matched_areas.contains(&entry.area) {
                        matched_areas.push(entry.area.clone());
                    }
                }
            }
        }
        for fact in &handoff.facts {
            if let Some(path) = &fact.path
                && !matches.iter().any(|(p, a, _)| p == path && *a == fact.area)
            {
                matches.push((path.clone(), fact.area.clone(), "handoff".into()));
            }
        }
        // The union of the hand-off's areas and every matched area, in config order; an area
        // the config does not list keeps its hand-off order after them.
        let mut wanted: Vec<&String> = handoff.areas.iter().chain(&matched_areas).collect();
        wanted.extend(handoff.facts.iter().map(|f| &f.area));
        let mut areas: Vec<String> = config
            .sensitive_paths
            .iter()
            .filter(|entry| wanted.contains(&&entry.area))
            .map(|entry| entry.area.clone())
            .collect();
        for area in wanted {
            if !areas.contains(area) {
                areas.push(area.clone());
            }
        }

        let mut fails = [0u32; 4];
        for previous in attempts.previous.iter().filter(|p| p.outcome == "FAIL") {
            fails[tier_index(previous.tier)] += 1;
        }
        let last = attempts.previous.iter().max_by_key(|p| p.attempt);
        let same_fingerprint_count = match last.and_then(|p| p.fingerprint.as_ref()) {
            Some(fingerprint) => attempts
                .previous
                .iter()
                .filter(|p| {
                    p.fingerprint
                        .as_ref()
                        .is_some_and(|f| f.digest == fingerprint.digest)
                })
                .count() as u32,
            None => 0,
        };

        Facts {
            verdict: if handoff.verdict == "device_check" {
                "missing".to_owned()
            } else {
                handoff.verdict.clone()
            },
            device_check: handoff.verdict == "device_check",
            change_kind: handoff.change_kind.clone(),
            authorized_files: handoff.authorized_files.len().max(1) as u32,
            mapping_confirmed_by: handoff.confirmed_by.clone(),
            one_to_one: handoff.one_to_one,
            web_diff_lines: handoff.web_diff_lines,
            sensitive_areas: areas,
            sensitive_matches: matches,
            baseline_status: if baseline_problem.is_none() {
                baseline.status.clone()
            } else {
                "missing".to_string()
            },
            baseline_problem,
            pinned: handoff.pinned.as_ref().map(|p| p.tier),
            same_fingerprint_count,
            fails,
        }
    }

    /// The verdict as a reason states it: `device_check (routed as missing)` for a device
    /// check, so the route records what the hand-off said.
    fn verdict_said(&self) -> String {
        if self.device_check {
            "device_check (routed as missing)".to_owned()
        } else {
            self.verdict.clone()
        }
    }

    pub fn to_json(&self, baseline: &Baseline) -> Value {
        let mut tarpit = json!({
            "status": self.baseline_status,
            "receipt_sha256": baseline.receipt_sha256,
            "accidental": if baseline.findings_valid() { json!(baseline.accidental) } else { json!([]) },
        });
        if let Some(sha) = &baseline.handoff_sha256 {
            tarpit["handoff_sha256"] = json!(sha);
        }
        if let Some(files) = &baseline.files {
            tarpit["files"] = json!(files);
        }
        json!({
            "verdict": self.verdict,
            "change_kind": self.change_kind,
            "authorized_files": self.authorized_files,
            "mapping_confirmed_by": self.mapping_confirmed_by,
            "one_to_one": self.one_to_one,
            "web_diff_lines": self.web_diff_lines,
            "sensitive_areas": self.sensitive_areas,
            "sensitive_matches": self.sensitive_matches.iter()
                .map(|(path, area, source)| json!({"path": path, "area": area, "source": source}))
                .collect::<Vec<_>>(),
            "tarpit_baseline": tarpit,
            "pinned_tier": self.pinned.map(Tier::as_str),
            "same_fingerprint_count": self.same_fingerprint_count,
            "fails_by_tier": {
                "local": self.fails[0], "haiku": self.fails[1], "sonnet": self.fails[2], "opus": self.fails[3],
            },
        })
    }
}

/// Tiers from cheapest to strongest.
fn rank(tier: Tier) -> usize {
    tier_index(tier)
}

fn tier_index(tier: Tier) -> usize {
    match tier {
        Tier::Local => 0,
        Tier::Haiku => 1,
        Tier::Sonnet => 2,
        Tier::Opus => 3,
    }
}

pub fn decide(facts: &Facts, handoff: &Handoff, config: &Config, attempts: &Attempts) -> Value {
    let number = attempts.number;

    // 1. refuse.missing_field
    let mut missing: Vec<String> = handoff
        .missing
        .iter()
        .map(|path| format!("handoff.{path}"))
        .collect();
    if let Some(path) = facts.baseline_problem {
        missing.push(path.into());
    }
    if !missing.is_empty() {
        let reason = if handoff.missing.is_empty()
            && facts.baseline_problem == Some("inputs.tarpit_baseline.receipt_sha256")
        {
            "R4 wrote no Tarpit baseline, so the route cannot be checked; no model is called and a Needs-you ask is raised.".to_string()
        } else {
            format!(
                "Fields missing or invalid: {}; no model is called and a Needs-you ask is raised.",
                missing.join(", ")
            )
        };
        return refused("refuse.missing_field", "missing_field", missing, reason);
    }

    // 2. refuse.budget
    if number > config.budget.attempts_per_task {
        let reason = format!(
            "Attempt {number} is past budget.attempts_per_task = {}; no model is called.",
            config.budget.attempts_per_task
        );
        return refused("refuse.budget", "budget_exhausted", Vec::new(), reason);
    }
    if facts.same_fingerprint_count >= config.budget.attempts_per_fingerprint {
        let reason = format!(
            "One failure fingerprint repeated {} times, budget.attempts_per_fingerprint = {}; no model is called.",
            facts.same_fingerprint_count, config.budget.attempts_per_fingerprint
        );
        return refused("refuse.budget", "budget_exhausted", Vec::new(), reason);
    }

    // 3. refuse.opus_failed: once Opus has failed, a person decides, pin or not. The answer comes
    // back as a new hand-off with its own id; the router cannot tell a new pin from the old one.
    if let Some(failed) = attempts
        .previous
        .iter()
        .filter(|p| p.tier == Tier::Opus && p.outcome == "FAIL")
        .max_by_key(|p| p.attempt)
    {
        let reason = format!(
            "Attempt {} ran on Opus and failed; escalation.opus_fail is {}, so a person decides.",
            failed.attempt, config.escalation.opus_fail
        );
        return refused(
            "refuse.opus_failed",
            "escalation_exhausted",
            Vec::new(),
            reason,
        );
    }

    // 4 to 15: collect every rule whose condition holds, in order.
    let sensitive = !facts.sensitive_areas.is_empty();
    let [_, haiku_fails, sonnet_fails, _] = facts.fails;
    let local_model = config.models.local.is_some();
    let mut matched: Matched = Vec::new();

    if let Some(pinned) = &handoff.pinned {
        hit(
            &mut matched,
            "pinned",
            pinned.tier,
            format!("{} pinned {}.", pinned.by, capitalized(pinned.tier)),
        );
    }
    if number >= config.opus.from_attempt {
        hit(
            &mut matched,
            "opus.attempt",
            Tier::Opus,
            format!(
                "Attempt {number} meets opus.from_attempt = {}.",
                config.opus.from_attempt
            ),
        );
    }
    if sonnet_fails >= config.escalation.sonnet_fails_to_opus
        || facts.same_fingerprint_count >= config.escalation.same_fingerprint_to_opus
    {
        hit(
            &mut matched,
            "escalate.sonnet_to_opus",
            Tier::Opus,
            format!(
                "Sonnet FAILs {sonnet_fails} of {}; one fingerprint repeated {} of {} times.",
                config.escalation.sonnet_fails_to_opus,
                facts.same_fingerprint_count,
                config.escalation.same_fingerprint_to_opus
            ),
        );
    }
    if facts.authorized_files >= config.opus.min_authorized_files {
        hit(
            &mut matched,
            "opus.files",
            Tier::Opus,
            format!(
                "{} authorized files meets opus.min_authorized_files = {}.",
                facts.authorized_files, config.opus.min_authorized_files
            ),
        );
    }
    if config.opus.on_sensitive_area && sensitive {
        hit(
            &mut matched,
            "opus.sensitive",
            Tier::Opus,
            format!("Sensitive areas: {}.", facts.sensitive_areas.join(", ")),
        );
    }
    if config.opus.on_diverged && facts.verdict == "diverged" {
        hit(
            &mut matched,
            "opus.diverged",
            Tier::Opus,
            "Verdict diverged.".into(),
        );
    }
    if config.opus.on_person_mapping && facts.mapping_confirmed_by == "person" {
        hit(
            &mut matched,
            "opus.person_mapping",
            Tier::Opus,
            "A person confirmed the mapping.".into(),
        );
    }
    if config.opus.on_tarpit_accidental && facts.baseline_status == "accidental_found" {
        hit(
            &mut matched,
            "opus.tarpit_accidental",
            Tier::Opus,
            "The Tarpit baseline found accidental complexity.".into(),
        );
    }
    if haiku_fails >= config.escalation.haiku_fails_to_sonnet {
        hit(
            &mut matched,
            "escalate.haiku_to_sonnet",
            Tier::Sonnet,
            format!(
                "Haiku FAILs {haiku_fails} of {}.",
                config.escalation.haiku_fails_to_sonnet
            ),
        );
    }
    // 13. local.tier_zero, with the routing-config 1.1 limits and their defaults.
    if let Some(local) = &config.local
        && local.enabled
        && local_model
        && local.change_kinds.contains(&facts.change_kind)
        && facts.verdict == "missing"
        && !facts.device_check
        && facts.mapping_confirmed_by == "rule"
        && !sensitive
        && number == 1
        && facts.authorized_files <= local.max_authorized_files.unwrap_or(1)
        && facts.web_diff_lines
            <= u64::from(
                local
                    .max_web_diff_lines
                    .unwrap_or(config.haiku.max_web_diff_lines),
            )
        && (!local.require_clean_tarpit_baseline.unwrap_or(true)
            || facts.baseline_status == "clean")
    {
        hit(
            &mut matched,
            "local.tier_zero",
            Tier::Local,
            format!(
                "Change kind {} is a local kind; attempt 1, {} authorized file, {} web diff lines, no sensitive area.",
                facts.change_kind, facts.authorized_files, facts.web_diff_lines
            ),
        );
    }
    let haiku = &config.haiku;
    if haiku.enabled
        && facts.verdict == "missing"
        && facts.authorized_files <= haiku.max_authorized_files
        && haiku.change_kinds.contains(&facts.change_kind)
        && facts.web_diff_lines <= u64::from(haiku.max_web_diff_lines)
        && (!haiku.require_one_to_one || facts.one_to_one)
        && !sensitive
        && (!haiku.require_clean_tarpit_baseline || facts.baseline_status == "clean")
        && haiku_fails < config.escalation.haiku_fails_to_sonnet
        && sonnet_fails == 0
        && facts.fails[3] == 0
    {
        hit(
            &mut matched,
            "haiku.small",
            Tier::Haiku,
            format!(
                "Verdict {}, {} authorized file, change kind {}, {} web diff lines (limit {}), no sensitive area, clean baseline: Haiku.",
                facts.verdict_said(),
                facts.authorized_files,
                facts.change_kind,
                facts.web_diff_lines,
                haiku.max_web_diff_lines
            ),
        );
    }
    // The fallback: the contract fixtures list `sonnet.default` only when no other rule held.
    // A diverged verdict or a person's mapping reaches it only when the config turns that Opus
    // rule off: the config then asks for the default tier, not for no tier. With the rule on, it
    // matched above.
    if matched.is_empty() {
        let areas = if sensitive {
            format!(
                "sensitive areas {} (not routed to Opus)",
                facts.sensitive_areas.join(", ")
            )
        } else {
            "no sensitive area".to_string()
        };
        hit(
            &mut matched,
            "sonnet.default",
            Tier::Sonnet,
            format!(
                "Verdict {}, mapping confirmed by {}, {} authorized files (under the Opus threshold of {}), {areas}: Sonnet.",
                facts.verdict_said(),
                facts.mapping_confirmed_by,
                facts.authorized_files,
                config.opus.min_authorized_files
            ),
        );
    }

    // A pin never lowers the route of a change in a sensitive area (owner decision 2026-12-21):
    // when a later rule chooses a higher tier for a sensitive change, the first such rule is
    // chosen; `rules_matched` keeps every rule in order, the pin included.
    let mut chosen = 0;
    if sensitive
        && let Some((_, pinned_tier, _)) = matched.first().filter(|(rule, _, _)| *rule == "pinned")
        && let Some(higher) = matched
            .iter()
            .position(|(_, tier, _)| rank(*tier) > rank(*pinned_tier))
    {
        chosen = higher;
        let pin_reason = matched[0].2.clone();
        matched[higher].2 = format!(
            "{} A pin does not lower a change in a sensitive area ({pin_reason})",
            matched[higher].2
        );
    }

    // 16. refuse.no_rule: no fact leaves `matched` empty since the fallback takes every change
    // that no other rule took. The refusal stays, so a new rule that breaks this asks a person.
    let Some((rule, tier, reason)) = matched.get(chosen).cloned() else {
        let reason = "No routing rule matched; a config that turns an Opus rule off leaves this change without a tier.";
        return refused(
            "refuse.no_rule",
            "no_rule_matched",
            Vec::new(),
            reason.into(),
        );
    };
    let Some(model) = config.model(tier) else {
        let reason = format!(
            "Rule {rule} chose {} but routing config models.{} is not set.",
            tier.as_str(),
            tier.as_str()
        );
        return refused(
            "refuse.missing_field",
            "missing_field",
            vec![format!("routing.models.{}", tier.as_str())],
            reason,
        );
    };

    let rules_matched: Vec<&str> = matched.iter().map(|(rule, _, _)| *rule).collect();
    let others: Vec<&str> = rules_matched
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != chosen)
        .map(|(_, rule)| *rule)
        .collect();
    let reason = if others.is_empty() {
        reason
    } else {
        format!("{reason} Also matched: {}.", others.join(", "))
    };
    json!({
        "status": "routed",
        "tier": tier.as_str(),
        "provider": config.provider(tier),
        "model": model,
        "rule": rule,
        "rules_matched": rules_matched,
        "reason": reason,
    })
}

type Matched = Vec<(&'static str, Tier, String)>;

fn hit(matched: &mut Matched, rule: &'static str, tier: Tier, reason: String) {
    matched.push((rule, tier, reason));
}

fn refused(rule: &str, code: &str, missing: Vec<String>, reason: String) -> Value {
    json!({"status": "refused", "rule": rule, "code": code, "missing": missing, "reason": reason})
}

fn capitalized(tier: Tier) -> String {
    let name = tier.as_str();
    let mut chars = name.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}
