//! The two effects that only an atomic task has: the RED verification of the base, and the
//! apply of one attempt's code to the candidate.
//!
//! They are written to the journal like a [`Command`](crate::command::Command): an `intent`
//! before the effect, a `result` after it, and `interrupted` when a later process finds an
//! intent of a process that died before its result. The `command` field names them, so
//! `Command::parse` reads none of them and the decisions of a run without RED never see them.

use molly_verify::sha256_hex;
use serde_json::{Value, json};

/// One atomic-task effect, identified by its inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Run the task's commands on the unpatched base.
    Red { base: String },
    /// Write the code of one attempt into the candidate. `code_sha256` pins the exact bytes.
    Apply { attempt: usize, code_sha256: String },
}

impl Effect {
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Effect::Red { .. } => "red",
            Effect::Apply { .. } => "apply",
        }
    }

    /// The typed inputs; they are what the effect id is made from.
    #[must_use]
    pub fn inputs(&self) -> Value {
        match self {
            Effect::Red { base } => json!({"base": base}),
            Effect::Apply {
                attempt,
                code_sha256,
            } => json!({"attempt": attempt, "code_sha256": code_sha256}),
        }
    }

    /// Read the effect back from a journal entry. `None` when the entry names another command
    /// or its inputs are not complete.
    #[must_use]
    pub fn parse(entry: &Value) -> Option<Self> {
        let inputs = &entry["inputs"];
        match entry["command"].as_str()? {
            "red" => Some(Effect::Red {
                base: inputs["base"].as_str()?.to_owned(),
            }),
            "apply" => Some(Effect::Apply {
                attempt: usize::try_from(inputs["attempt"].as_u64()?).ok()?,
                code_sha256: inputs["code_sha256"].as_str()?.to_owned(),
            }),
            _ => None,
        }
    }

    /// The same effect in the same run always has the same id, in every process.
    #[must_use]
    pub fn id(&self, run_id: &str) -> String {
        let inputs = sha256_hex(self.inputs().to_string().as_bytes());
        sha256_hex(format!("{run_id}|{}|{inputs}", self.kind()).as_bytes())
    }

    /// The name of the receipt that holds this effect's result.
    #[must_use]
    pub fn receipt_name(&self) -> String {
        match self {
            Effect::Red { .. } => "red".to_owned(),
            Effect::Apply { attempt, .. } => format!("apply-{attempt:03}"),
        }
    }
}

fn body(phase: &str, effect: &Effect) -> Value {
    json!({
        "phase": phase,
        "command": effect.kind(),
        "inputs": effect.inputs(),
    })
}

/// Written before the effect runs.
#[must_use]
pub fn intent(effect: &Effect) -> Value {
    body("intent", effect)
}

/// The effect finished, with its result and the digest of the result.
#[must_use]
pub fn result(effect: &Effect, result: &Value) -> Value {
    let mut value = body("result", effect);
    value["result"] = result.clone();
    value["result_sha256"] = Value::from(sha256_hex(result.to_string().as_bytes()));
    value
}

/// The process of `lost_epoch` began the effect and died before its result.
#[must_use]
pub fn interrupted(effect: &Effect, lost_epoch: u64) -> Value {
    let mut value = body("interrupted", effect);
    value["lost_epoch"] = Value::from(lost_epoch);
    value
}

/// The last `result` entry of exactly this effect, if there is one.
#[must_use]
pub fn receipt<'a>(entries: &'a [Value], effect: &Effect) -> Option<&'a Value> {
    entries.iter().rev().find(|entry| {
        entry["phase"].as_str() == Some("result") && Effect::parse(entry).as_ref() == Some(effect)
    })
}

/// Every `result` entry of an effect of this kind, in journal order.
pub fn results<'a>(entries: &'a [Value], kind: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    entries.iter().filter(move |entry| {
        entry["phase"].as_str() == Some("result")
            && Effect::parse(entry).is_some_and(|effect| effect.kind() == kind)
    })
}

/// Check the digest of an effect's `result` entry, the only part of the entry that the hash
/// chain does not cover once it is the last line.
///
/// # Errors
///
/// Returns why the entry is damaged.
pub(crate) fn check(entry: &Value) -> Result<(), String> {
    if entry["phase"].as_str() == Some("result") {
        let expected = sha256_hex(entry["result"].to_string().as_bytes());
        if entry["result_sha256"].as_str() != Some(expected.as_str()) {
            return Err("result digest does not match".to_owned());
        }
    }
    if entry["phase"].as_str() == Some("interrupted") && !entry["lost_epoch"].is_u64() {
        return Err("interrupted entry is missing lost_epoch".to_owned());
    }
    Ok(())
}
