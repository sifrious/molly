//! `DecideRunCompletion::forSeam` and `CompletionGate::evaluate`: the outcome of every required
//! check of a seam plan, from the policies frozen in the snapshot and the results so far.

use molly_phpjson::{Array, Key, Value, key_from_str};

use crate::seam_run_value::{Failure, at, get, string, text};

const STATES: [&str; 4] = ["PASS", "FAIL", "REVIEW_REQUIRED", "NOT_RUN"];
const POLICIES: [&str; 2] = ["required", "advisory"];
const ACTIONS: [&str; 3] = ["retry", "fail", "warn"];

/// `CompletionGate::evaluate` plus the failure action `DecideRunCompletion::decide` adds.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub completed: bool,
    pub blockers: Vec<String>,
    /// Each check: `state`, `policy`, `failure_action`.
    pub outcomes: Array,
}

fn refused(what: &str) -> Failure {
    Failure::closed(format!("{what}, where PHP raises a ValueError."))
}

/// `DecideRunCompletion::forSeam($policies, $results)`.
pub fn for_seam(policies: &Array, results: &Array) -> Result<Decision, Failure> {
    let results = Value::Array(results.clone());
    let mut blockers = Vec::new();
    let mut outcomes = Array::new();
    for (key, policy) in policies.iter() {
        let Key::Str(id) = key else {
            return Err(refused("a policy has a numeric step id"));
        };
        let state = match at(&results, &[id.as_str(), "state"]) {
            None => "NOT_RUN",
            Some(Value::Str(state)) if STATES.contains(&state.as_str()) => state.as_str(),
            Some(_) => {
                return Err(refused(
                    "a saved result has a state that is not a verification state",
                ));
            }
        };
        let policy_name = text(get(policy, "policy")).filter(|name| POLICIES.contains(name));
        let action = text(get(policy, "failure_action")).filter(|name| ACTIONS.contains(name));
        let (Some(policy_name), Some(action)) = (policy_name, action) else {
            return Err(refused(
                "a frozen policy is not required or advisory with a failure action",
            ));
        };
        if policy_name == "required" && state != "PASS" {
            blockers.push(id.clone());
        }
        let mut outcome = Array::new();
        outcome.set(key_from_str("state"), string(state));
        outcome.set(key_from_str("policy"), string(policy_name));
        outcome.set(key_from_str("failure_action"), string(action));
        outcomes.set(key.clone(), Value::Array(outcome));
    }

    Ok(Decision {
        completed: blockers.is_empty(),
        blockers,
        outcomes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use molly_phpjson::decode;

    fn array(text: &str) -> Array {
        match decode(text, 512).unwrap() {
            Value::Array(array) => array,
            other => panic!("not an array: {other:?}"),
        }
    }

    const POLICIES_JSON: &str = r#"{"pre":{"policy":"required","failure_action":"retry"},"note":{"policy":"advisory","failure_action":"warn"},"post":{"policy":"required","failure_action":"fail"}}"#;

    #[test]
    fn required_checks_without_a_pass_block() {
        let results = array(r#"{"pre":{"state":"PASS"},"note":{"state":"FAIL"}}"#);
        let decision = for_seam(&array(POLICIES_JSON), &results).unwrap();
        assert_eq!(decision.blockers, ["post"]);
        assert!(!decision.completed);
        let outcome = crate::seam_run_value::to_json(&Value::Array(decision.outcomes)).unwrap();
        assert_eq!(
            outcome.to_string(),
            r#"{"pre":{"state":"PASS","policy":"required","failure_action":"retry"},"note":{"state":"FAIL","policy":"advisory","failure_action":"warn"},"post":{"state":"NOT_RUN","policy":"required","failure_action":"fail"}}"#
        );
    }

    #[test]
    fn all_passes_complete() {
        let results = array(r#"{"pre":{"state":"PASS"},"post":{"state":"PASS"}}"#);
        let decision = for_seam(&array(POLICIES_JSON), &results).unwrap();
        assert!(decision.completed);
        assert!(decision.blockers.is_empty());
    }

    #[test]
    fn an_unknown_state_or_policy_fails_closed() {
        let results = array(r#"{"pre":{"state":"MAYBE"}}"#);
        assert!(for_seam(&array(POLICIES_JSON), &results).is_err());
        let policies = array(r#"{"pre":{"policy":"sometimes","failure_action":"retry"}}"#);
        assert!(for_seam(&policies, &Array::new()).is_err());
    }
}
