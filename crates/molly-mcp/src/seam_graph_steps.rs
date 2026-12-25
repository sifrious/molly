//! `Sifrious\Molly\Seams\SeamSteps::validate`: the check `ProjectSeamGraph` applies to the plan
//! steps of a pack before it counts the pack as runnable.
//!
//! The registered handlers are the eight required ones and each takes no arguments
//! (`SeamSteps::emptyArguments`). `config('molly-seams.handlers')` is empty in Molly's own
//! configuration, so every other handler name is `HANDLER_UNAVAILABLE`.

use serde_json::{Value, json};

use crate::seam_error::SeamFailure;
use crate::seam_graph_project::REQUIRED_STEPS;
use crate::seam_schema;

const HANDLER_INTERFACE: &str = "Sifrious\\Molly\\Seams\\StepHandler";

fn not_allowed(message: &str) -> SeamFailure {
    SeamFailure::new("PLAN_STEP_NOT_ALLOWED", message, "plan.json")
}

/// `SeamSteps::emptyArguments`.
fn empty_arguments() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "additionalProperties": false,
    })
}

/// `SeamSteps::validate`.
pub fn validate(steps: &[Value]) -> Result<(), SeamFailure> {
    // `array_values(array_filter(array_column($steps, 'id'), in REQUIRED))`.
    let core: Vec<&str> = steps
        .iter()
        .filter_map(|step| step.get("id").and_then(Value::as_str))
        .filter(|id| REQUIRED_STEPS.contains(id))
        .collect();
    if core != REQUIRED_STEPS {
        return Err(not_allowed(
            "Instruction edits cannot omit or reorder required verification steps.",
        )
        .expected(json!(REQUIRED_STEPS))
        .observed(json!(core)));
    }
    for step in steps {
        let id = step.get("id").and_then(Value::as_str).unwrap_or_default();
        let handler = step
            .get("handler")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let required = REQUIRED_STEPS.contains(&id);
        if required && handler != format!("seam.{id}") {
            return Err(not_allowed(
                "Required steps must use their registered verification handlers.",
            ));
        }
        if !required && handler.starts_with("seam.") {
            return Err(not_allowed(
                "Additional steps must use a registered extension handler.",
            ));
        }
        if !required {
            return Err(SeamFailure::new(
                "HANDLER_UNAVAILABLE",
                "Register this typed handler in the application before selecting it.",
                "plan.json",
            )
            .expected(json!(HANDLER_INTERFACE))
            .observed(json!(handler)));
        }
        let arguments = step.get("arguments").cloned().unwrap_or(Value::Null);
        let errors = seam_schema::handle(&arguments, &empty_arguments(), "plan.json")?;
        if !errors.is_empty() {
            return Err(SeamFailure::new(
                "INPUT_INVALID",
                "Step arguments do not match the registered handler schema.",
                "plan.json",
            )
            .observed(Value::Object(errors)));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, handler: &str, arguments: Value) -> Value {
        json!({"id": id, "handler": handler, "arguments": arguments, "after": []})
    }

    fn required() -> Vec<Value> {
        REQUIRED_STEPS
            .iter()
            .map(|id| step(id, &format!("seam.{id}"), json!({})))
            .collect()
    }

    #[test]
    fn the_required_steps_alone_are_valid() {
        assert!(validate(&required()).is_ok());
    }

    #[test]
    fn a_missing_or_reordered_required_step_names_what_was_found() {
        let mut steps = required();
        steps.remove(1);
        let error = validate(&steps).unwrap_err();
        assert_eq!(error.code, "PLAN_STEP_NOT_ALLOWED");
        assert_eq!(error.expected, json!(REQUIRED_STEPS));
        assert_eq!(error.observed[0], "harness");
        assert_eq!(error.observed.as_array().map(Vec::len), Some(7));
    }

    #[test]
    fn an_extra_step_before_a_required_one_is_an_unknown_handler() {
        let mut steps = required();
        steps.insert(0, step("extra", "app.extra", json!({})));
        assert_eq!(validate(&steps).unwrap_err().code, "HANDLER_UNAVAILABLE");
    }

    #[test]
    fn handlers_and_arguments_are_checked() {
        let mut wrong = required();
        wrong[2] = step("lock", "seam.pre", json!({}));
        assert_eq!(
            validate(&wrong).unwrap_err().message,
            "Required steps must use their registered verification handlers."
        );
        let mut extension = required();
        extension.push(step("extra", "seam.extra", json!({})));
        assert_eq!(
            validate(&extension).unwrap_err().message,
            "Additional steps must use a registered extension handler."
        );
        let mut unknown = required();
        unknown.push(step("extra", "app.extra", json!({})));
        assert_eq!(validate(&unknown).unwrap_err().code, "HANDLER_UNAVAILABLE");
        let mut arguments = required();
        arguments[0] = step("harness", "seam.harness", json!({"a": 1}));
        assert_eq!(validate(&arguments).unwrap_err().code, "INPUT_INVALID");
    }
}
