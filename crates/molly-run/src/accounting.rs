//! What became of a run's model requests and what they cost, worked out from its journal.
//!
//! [`attempts`] writes the records Molly has always written and stays byte for byte as it was,
//! so the recorded runs still compare equal. [`attempts_with_usage`] turns them into
//! `attempt.v1` records (`contracts/wave0/schemas/attempt.schema.json`): it adds
//! `schema_version`, `tier`, `provider`, `usage` and `route_sha256` and keeps every old field.

use molly_verify::sha256_hex;
use serde_json::{Map, Value, json};

use crate::command::Command;
use crate::next::Conclusion;
use crate::plan::Plan;
use crate::reply::Reply;
use crate::view;

/// Every model request of a concluded run in the order it was sent, with its outcome.
#[must_use]
pub fn attempts(plan: &Plan, entries: &[Value], conclusion: &Conclusion) -> Vec<Value> {
    let model = plan.inputs.workflow.model();
    let outcome = conclusion.verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let mut out = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(Command::ModelRequest { attempt, .. }) = Command::parse(entry) else {
            continue;
        };
        match entry["phase"].as_str() {
            Some("interrupted") => {
                let mut lost = view::lost_request(entry);
                if let Value::Object(map) = &mut lost {
                    map.insert("model".to_string(), json!(model));
                }
                out.push(lost);
            }
            Some("result") => {
                let next = entries[index + 1..]
                    .iter()
                    .position(|e| view::is_reply(e, attempt));
                let unchanged = outcome == "FAIL" && next.is_none();
                let slice = match next {
                    Some(n) => &entries[..index + 1 + n],
                    None => entries,
                };
                let verified = view::judged(slice, attempt);
                out.push(answered(model, entry, verified, unchanged));
            }
            _ => {}
        }
    }
    out
}

/// What the journal's last entry says about the run.
#[must_use]
pub fn summary(requests: &[Value], conclusion: &Conclusion, wall_ms: u64) -> Value {
    let verdict = conclusion.verdict["outcome"].as_str().unwrap_or("NOT_RUN");
    let attempts = requests
        .iter()
        .filter_map(|request| request["attempt"].as_u64())
        .max()
        .unwrap_or(0);
    let failed_attempts = requests
        .iter()
        .filter(|request| request["verdict"].as_str() != Some("PASS"))
        .count();
    let model_requests = requests.len();
    let prompt_tokens = sum(requests, "prompt_tokens");
    let completion_tokens = sum(requests, "completion_tokens");
    let mut summary = json!({
        "verdict": verdict,
        "attempts": attempts,
        "failed_attempts": failed_attempts,
        "model_requests": model_requests,
        "prompt_tokens": prompt_tokens,
        "completion_tokens": completion_tokens,
        "wall_ms": wall_ms,
    });
    // The codes of the checks that ended the run before the model was asked (MME-9774).
    let failed = &conclusion.verdict["preflight"]["failed"];
    if failed.as_array().is_some_and(|codes| !codes.is_empty()) {
        summary["preflight"] = failed.clone();
    }
    if let Some(stop) = crate::budget::stop_of(&conclusion.verdict) {
        summary["stop"] = stop.clone();
    }
    summary
}

/// What one result entry says about the request it belongs to.
fn answered(model: &str, entry: &Value, verified: Option<Value>, unchanged: bool) -> Value {
    let inputs = &entry["inputs"];
    let reply = &entry["result"];
    let (outcome, verdict) = match (Reply::of(reply), verified) {
        (Reply::Unavailable, _) if reply["error_kind"] == crate::budget::INTERRUPTED => {
            ("interrupted", json!("NOT_RUN"))
        }
        (Reply::Unavailable, _) => ("model_unavailable", json!("NOT_RUN")),
        (Reply::NoCode, _) => ("invalid_output", json!("NOT_RUN")),
        (Reply::Code(_), Some(verified)) if unreadable(&verified) => {
            ("invalid_output", json!("FAIL"))
        }
        (Reply::Code(_), Some(verified)) => {
            ("patch_proposed", verified["verdict"]["outcome"].clone())
        }
        (Reply::Code(_), None) if unchanged => ("no_progress", json!("FAIL")),
        (Reply::Code(_), None) => ("patch_proposed", json!("NOT_RUN")),
    };
    let mut record = json!({
        "attempt": inputs["attempt"],
        "stage": inputs["stage"],
        "model": model,
        "prompt_sha256": inputs["prompt_sha256"],
        "prompt_tokens": reply["prompt_tokens"],
        "completion_tokens": reply["completion_tokens"],
        "total_duration_ns": reply["total_duration_ns"],
        "request_ms": reply["request_ms"],
    });
    if reply["error"].is_string() {
        record["outcome"] = json!(outcome);
        record["error"] = reply["error"].clone();
    } else {
        let response = reply["response"].as_str().unwrap_or("");
        let response_sha256 = sha256_hex(response.as_bytes());
        record["response_sha256"] = json!(response_sha256);
        record["outcome"] = json!(outcome);
    }
    record["verdict"] = verdict;
    record
}

/// Whether molly-run itself refused the reply before any file was read out of it: the files
/// envelope cannot be read, it names no file, or a file is over the size limit. Such an
/// attempt proposed no patch. A reply refused for a path (`unauthorized_path`, ...) was a
/// patch the run refused to write, and stays `patch_proposed`.
fn unreadable(verified: &Value) -> bool {
    verified["verdict"]["refused_by"] == "molly-run"
        && verified["verdict"]["blockers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|blocker| {
                blocker.starts_with("reply_not_files_envelope: ")
                    || blocker == "reply_names_no_file"
                    || blocker.starts_with("file_too_large: ")
            })
}

/// The evidence bundle's `accounting.json`.
#[must_use]
pub fn accounting(requests: &[Value], summary: &Value, epoch: u64) -> Value {
    let invalid_outputs = count(requests, "invalid_output");
    let interrupted_requests = count(requests, "interrupted");
    let model_ns = sum(requests, "total_duration_ns");
    json!({
        "outcome": summary["verdict"],
        "attempts": requests,
        "totals": {
            "model_requests": summary["model_requests"],
            "failed_attempts": summary["failed_attempts"],
            "invalid_outputs": invalid_outputs,
            "interrupted_requests": interrupted_requests,
            "prompt_tokens": summary["prompt_tokens"],
            "completion_tokens": summary["completion_tokens"],
            "model_ns": model_ns,
            "wall_ms_this_epoch": summary["wall_ms"],
            "epochs": epoch,
        },
        "note": "Totals include every request sent, whether it passed, failed verification, returned invalid output, could not reach the model, or was interrupted by a crash (tokens for an interrupted request are unknown). A receipt reused after a restart is counted once.",
    })
}

fn sum(requests: &[Value], field: &str) -> u64 {
    requests
        .iter()
        .filter_map(|request| request[field].as_u64())
        .sum()
}

fn count(requests: &[Value], outcome: &str) -> usize {
    requests
        .iter()
        .filter(|request| request["outcome"].as_str() == Some(outcome))
        .count()
}

/// The version every record from [`attempts_with_usage`] carries.
pub const ATTEMPT_SCHEMA_VERSION: &str = "attempt.v1";

/// What one attempt cost and who answered it, as the provider reported it. Strings are the
/// contract's own words (`common.schema.json` `tier` and `provider`): `local`, `haiku`,
/// `sonnet`, `opus`; `ollama`, `claude-code`, `anthropic-api`. A count the provider did not
/// report is `None`, never 0.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptUsage {
    pub attempt: u64,
    pub tier: String,
    pub provider: String,
    /// The model the provider says answered. `None` keeps the model the workflow named.
    pub model: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    /// Metered only.
    pub cost_usd: Option<f64>,
    /// SHA-256 of the `route.json` that chose this attempt, or `None` without routing.
    pub route_sha256: Option<String>,
}

impl AttemptUsage {
    /// How a request is paid for: `local`, `subscription` or `metered`.
    #[must_use]
    pub fn cost_class(&self) -> &'static str {
        match self.provider.as_str() {
            "claude-code" => "subscription",
            "anthropic-api" => "metered",
            _ => "local",
        }
    }

    /// What the schema and the routing rules forbid: an unknown tier or provider, Ollama on a
    /// Claude tier or a Claude provider on `local`, a model id that is not a model id, a
    /// `route_sha256` that is not lower-case hex SHA-256, a negative or non-finite cost.
    ///
    /// # Errors
    ///
    /// A sentence naming the first problem.
    pub fn validate(&self) -> Result<(), String> {
        if !["local", "haiku", "sonnet", "opus"].contains(&self.tier.as_str()) {
            return Err(format!("unknown tier {:?}", self.tier));
        }
        if !["ollama", "claude-code", "anthropic-api"].contains(&self.provider.as_str()) {
            return Err(format!("unknown provider {:?}", self.provider));
        }
        if (self.provider == "ollama") != (self.tier == "local") {
            return Err(format!(
                "tier {} does not go with provider {}",
                self.tier, self.provider
            ));
        }
        if let Some(model) = &self.model {
            if !is_model_id(model) {
                return Err(format!("{model:?} is not a model id"));
            }
        }
        if let Some(hash) = &self.route_sha256 {
            if !is_sha256(hash) {
                return Err("route_sha256 is not a lower-case hex SHA-256".to_owned());
            }
        }
        if self
            .cost_usd
            .is_some_and(|cost| !cost.is_finite() || cost < 0.0)
        {
            return Err("cost_usd must be a number of at least 0".to_owned());
        }
        Ok(())
    }

    /// The attempt as it was written before Claude providers: Ollama, tier `local`, the tokens
    /// of the record itself, no route.
    fn legacy(attempt: u64) -> Self {
        Self {
            attempt,
            tier: "local".to_owned(),
            provider: "ollama".to_owned(),
            model: None,
            input_tokens: None,
            output_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            cost_usd: None,
            route_sha256: None,
        }
    }

    /// The usage a model-request result entry records under `result.attempt_usage`, if the
    /// provider layer wrote one (see docs/rust/wave1/requests/r7-to-r1.md).
    #[must_use]
    pub fn from_entry(entry: &Value) -> Option<Self> {
        let usage = entry["result"].get("attempt_usage")?;
        let text = |name: &str| usage[name].as_str().map(str::to_owned);
        let count = |name: &str| usage[name].as_u64();
        Some(Self {
            attempt: entry["inputs"]["attempt"].as_u64()?,
            tier: text("tier")?,
            provider: text("provider")?,
            model: text("model"),
            input_tokens: count("input_tokens"),
            output_tokens: count("output_tokens"),
            cache_read_tokens: count("cache_read_tokens"),
            cache_write_tokens: count("cache_write_tokens"),
            cost_usd: usage["cost_usd"].as_f64(),
            route_sha256: text("route_sha256"),
        })
    }
}

/// The usage each model-request result in the journal recorded, in journal order. A request
/// sent again after a restart replaces the earlier one for its attempt. An entry whose usage
/// fails [`AttemptUsage::validate`] is left out; [`usages_and_problems`] says why.
#[must_use]
pub fn usages_from_journal(entries: &[Value]) -> Vec<AttemptUsage> {
    usages_and_problems(entries).0
}

/// [`usages_from_journal`] and the problems found, one sentence each, for the journal.
#[must_use]
pub fn usages_and_problems(entries: &[Value]) -> (Vec<AttemptUsage>, Vec<String>) {
    let mut found: Vec<AttemptUsage> = Vec::new();
    let mut problems = Vec::new();
    for entry in entries {
        if entry["command"].as_str() != Some("model_request")
            || entry["phase"].as_str() != Some("result")
        {
            continue;
        }
        let Some(usage) = AttemptUsage::from_entry(entry) else {
            continue;
        };
        found.retain(|other| other.attempt != usage.attempt);
        match usage.validate() {
            Ok(()) => found.push(usage),
            Err(problem) => problems.push(format!("attempt {}: {problem}", usage.attempt)),
        }
    }
    (found, problems)
}

/// [`attempts`] as `attempt.v1` records. `usages` says who answered which attempt; an attempt
/// it does not name is read as the legacy Ollama attempt, whose `usage` is the record's own
/// `prompt_tokens` and `completion_tokens` (an interrupted record has none, so its counts are
/// null). `prompt_tokens` and `completion_tokens` stay, equal to `usage.input_tokens` and
/// `usage.output_tokens`, so the totals do not change. See [`with_usage`] for what a bad usage
/// does.
#[must_use]
pub fn attempts_with_usage(
    plan: &Plan,
    entries: &[Value],
    conclusion: &Conclusion,
    usages: &[AttemptUsage],
) -> Vec<Value> {
    attempts(plan, entries, conclusion)
        .into_iter()
        .map(|record| with_usage(record, usages))
        .collect()
}

/// One legacy record as an `attempt.v1` record, or the reason it cannot be one: the usage for
/// its attempt fails [`AttemptUsage::validate`], or no model is known for it (a routed attempt
/// whose provider reported none has an empty `model`).
///
/// # Errors
///
/// A sentence naming the problem.
pub fn try_with_usage(record: Value, usages: &[AttemptUsage]) -> Result<Value, String> {
    let attempt = record["attempt"].as_u64().unwrap_or(0);
    let usage = usages
        .iter()
        .find(|usage| usage.attempt == attempt)
        .cloned()
        .unwrap_or_else(|| AttemptUsage::legacy(attempt));
    usage.validate()?;
    let model = usage
        .model
        .clone()
        .filter(|model| !model.is_empty())
        .or_else(|| record["model"].as_str().map(str::to_owned))
        .unwrap_or_default();
    if !is_model_id(&model) {
        return Err(format!("no model is known for attempt {attempt}"));
    }
    Ok(build(record, &usage))
}

/// [`try_with_usage`], and when it refuses, the legacy record instead (tier `local`, provider
/// `ollama`, the record's own counts) with the reason in `note`, so a bad usage never writes a
/// wrong tier and never loses the attempt. A model that is unknown is written as `unknown`.
#[must_use]
pub fn with_usage(record: Value, usages: &[AttemptUsage]) -> Value {
    let Err(problem) = try_with_usage(record.clone(), usages) else {
        return try_with_usage(record, usages).unwrap_or(Value::Null);
    };
    let attempt = record["attempt"].as_u64().unwrap_or(0);
    let mut built = build(record, &AttemptUsage::legacy(attempt));
    if !built["model"].as_str().is_some_and(is_model_id) {
        built["model"] = json!("unknown");
    }
    let note = format!("usage not recorded: {problem}");
    built["note"] = match built["note"].as_str() {
        Some(old) => json!(format!("{old} {note}")),
        None => json!(note),
    };
    built
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `common.schema.json` `model_id`: 1 to 120 characters, `[A-Za-z0-9][A-Za-z0-9._:/@-]*`.
fn is_model_id(text: &str) -> bool {
    let mut bytes = text.bytes();
    text.len() <= 120
        && bytes.next().is_some_and(|b| b.is_ascii_alphanumeric())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b"._:/@-".contains(&b))
}

/// The legacy record plus `usage`'s fields.
fn build(record: Value, usage: &AttemptUsage) -> Value {
    let answered = record["outcome"].as_str() != Some("interrupted");
    // The record's own counts win when the provider layer wrote none, and are what
    // `usage` repeats, so the two never disagree.
    let input = usage
        .input_tokens
        .or_else(|| answered.then(|| record["prompt_tokens"].as_u64()).flatten());
    let output = usage.output_tokens.or_else(|| {
        answered
            .then(|| record["completion_tokens"].as_u64())
            .flatten()
    });

    let Value::Object(old) = record else {
        return record;
    };
    let mut out = Map::new();
    out.insert("schema_version".to_owned(), json!(ATTEMPT_SCHEMA_VERSION));
    for (key, value) in old {
        let value = match (key.as_str(), &usage.model) {
            ("model", Some(model)) if !model.is_empty() => json!(model),
            ("prompt_tokens", _) if answered && input.is_some() => json!(input),
            ("completion_tokens", _) if answered && output.is_some() => json!(output),
            _ => value,
        };
        out.insert(key, value);
    }
    out.insert("tier".to_owned(), json!(usage.tier));
    out.insert("provider".to_owned(), json!(usage.provider));
    out.insert(
        "usage".to_owned(),
        json!({
            "input_tokens": input,
            "output_tokens": output,
            "cache_read_tokens": usage.cache_read_tokens,
            "cache_write_tokens": usage.cache_write_tokens,
            "cost_class": usage.cost_class(),
            "cost_usd": if usage.cost_class() == "metered" { json!(usage.cost_usd) } else { Value::Null },
        }),
    );
    out.insert("route_sha256".to_owned(), json!(usage.route_sha256));
    Value::Object(out)
}

/// The record of a tier-zero attempt: a patch applied without a model (`pack::tier_zero`).
/// Tier `local`, provider `ollama` (the contract has no provider for "none"), usage all
/// null, model `tier-zero`.
#[must_use]
pub fn tier_zero_usage(attempt: u64, route_sha256: Option<String>) -> AttemptUsage {
    AttemptUsage {
        attempt,
        tier: "local".to_owned(),
        provider: "ollama".to_owned(),
        model: Some(TIER_ZERO_MODEL.to_owned()),
        input_tokens: None,
        output_tokens: None,
        cache_read_tokens: None,
        cache_write_tokens: None,
        cost_usd: None,
        route_sha256,
    }
}

/// The `model` of an attempt that no model answered.
pub const TIER_ZERO_MODEL: &str = "tier-zero";

/// True for an attempt that no model answered (a tier-zero patch). The record has to carry
/// provider `ollama` because the contract has no "none" provider, so it is told apart by its
/// model; see docs/rust/wave1/contract-issues/r7.md.
#[must_use]
pub fn is_tier_zero(request: &Value) -> bool {
    request["model"].as_str() == Some(TIER_ZERO_MODEL)
}

/// How many attempts were tier-zero patches. They are not model requests: keep them out of
/// `model_requests` and every total.
#[must_use]
pub fn tier_zero_attempts(requests: &[Value]) -> usize {
    requests
        .iter()
        .filter(|request| is_tier_zero(request))
        .count()
}

/// What the attempts spent, per tier: requests, input and output tokens, and the metered
/// dollars reported. `accounting.json` can carry it as `totals_by_tier`. Tier-zero patches
/// are not counted (see [`is_tier_zero`]).
#[must_use]
pub fn totals_by_tier(requests: &[Value]) -> Value {
    let requests: Vec<Value> = requests
        .iter()
        .filter(|request| !is_tier_zero(request))
        .cloned()
        .collect();
    let requests = requests.as_slice();
    let mut tiers: Vec<String> = Vec::new();
    for request in requests {
        if let Some(tier) = request["tier"].as_str() {
            if !tiers.iter().any(|seen| seen == tier) {
                tiers.push(tier.to_owned());
            }
        }
    }
    tiers.sort();
    let mut out = Map::new();
    for tier in tiers {
        let of_tier: Vec<&Value> = requests
            .iter()
            .filter(|request| request["tier"].as_str() == Some(tier.as_str()))
            .collect();
        let tokens = |side: &str| -> u64 {
            of_tier
                .iter()
                .filter_map(|request| request["usage"][side].as_u64())
                .sum()
        };
        let dollars: f64 = of_tier
            .iter()
            .filter_map(|request| request["usage"]["cost_usd"].as_f64())
            .fold(0.0, |total, cost| total + cost);
        out.insert(
            tier,
            json!({
                "requests": of_tier.len(),
                "input_tokens": tokens("input_tokens"),
                "output_tokens": tokens("output_tokens"),
                "cost_usd": dollars,
            }),
        );
    }
    Value::Object(out)
}

/// What a failed provider request becomes: the attempt's `outcome` and, where the run must
/// stop, the exit-5 stop reason (`contracts/wave0/exit-codes.md`). `kind` is the variant of
/// `molly_provider::ProviderError` in snake case: `unavailable`, `timeout`, `rate_limited`,
/// `token_cap`, `invalid`, `unsupported`, `interrupted`. `rate_limited` stops the run only
/// when `fallback_allowed` is false.
///
/// # Errors
///
/// A kind that is not listed: the caller has a new error variant to map, and a wrong outcome
/// here would be written into accounting.json.
pub fn provider_error_outcome(
    kind: &str,
    fallback_allowed: bool,
) -> Result<(&'static str, Option<&'static str>), String> {
    match kind {
        "unavailable" | "timeout" | "unsupported" => Ok(("model_unavailable", None)),
        "rate_limited" => Ok((
            "model_unavailable",
            (!fallback_allowed).then_some("usage_window_exhausted"),
        )),
        "token_cap" => Ok(("model_unavailable", Some("token_cap_reached"))),
        "interrupted" => Ok(("interrupted", None)),
        "invalid" => Ok(("invalid_output", None)),
        other => Err(format!("unknown provider error kind {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(blocker: &str) -> Value {
        json!({"diff": "", "verdict": {
            "outcome": "FAIL", "blockers": ["candidate_refused", blocker], "refused_by": "molly-run"}})
    }

    fn outcome(verified: Value) -> (String, Value) {
        let entry = json!({
            "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": "a"},
            "result": {"response": "```x\ncode\n```", "prompt_tokens": 1, "completion_tokens": 1},
        });
        let record = answered("m", &entry, Some(verified), false);
        (
            record["outcome"].as_str().unwrap_or("").to_owned(),
            record["verdict"].clone(),
        )
    }

    #[test]
    fn a_reply_molly_run_could_not_read_is_invalid_output() {
        for blocker in [
            "reply_not_files_envelope: no JSON",
            "reply_names_no_file",
            "file_too_large: a.rs",
        ] {
            assert_eq!(
                outcome(refused(blocker)),
                ("invalid_output".to_owned(), json!("FAIL")),
                "{blocker}"
            );
        }
    }

    #[test]
    fn a_request_whose_provider_was_interrupted_is_an_interrupted_attempt() {
        let entry = json!({
            "inputs": {"attempt": 1, "stage": "implement", "prompt_sha256": "a"},
            "result": {"error": "request interrupted", "error_kind": "interrupted", "request_ms": 0},
        });
        assert_eq!(answered("m", &entry, None, false)["outcome"], "interrupted");
    }

    #[test]
    fn a_reply_refused_for_a_path_was_still_a_patch() {
        assert_eq!(
            outcome(refused("unauthorized_path: x")),
            ("patch_proposed".to_owned(), json!("FAIL"))
        );
        let verifier = json!({"diff": "d", "verdict": {"outcome": "FAIL",
            "blockers": ["reply_names_no_file"], "refused_by": "molly-verify"}});
        assert_eq!(outcome(verifier).0, "patch_proposed");
    }
}
