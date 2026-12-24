//! `Sifrious\Molly\Seams\SeamProgress::of`: where a seam plan stands, worked out from its
//! attempts and from what people did. Nothing of it is saved.

use molly_phpjson::{Array, Key, Value, key_from_str};

use crate::seam_run_value::{Failure, add_if_absent, at, get, string};

/// One saved attempt: a run of the revision's task whose report has a `seam` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub id: String,
    pub status: String,
    /// The saved report as it is, without redaction.
    pub report: Value,
}

/// `SeamProgress`.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub status: &'static str,
    pub cursor: usize,
    /// The latest result of each step, in the order the steps first ran.
    pub results: Array,
    pub active_run_id: Option<String>,
}

/// What `SeamProgress::of` reads besides the attempts.
pub struct Standing<'a> {
    /// The ids of the steps of the plan, in order.
    pub steps: &'a [String],
    /// The tests were written, so the plan has a task.
    pub written: bool,
    pub cancel_requested: bool,
    pub superseded: bool,
    /// What the receiving agent acknowledged.
    pub acknowledgement: Option<&'a Value>,
}

fn malformed(what: &str) -> Failure {
    Failure::closed(format!(
        "a saved attempt report has no usable {what}, where PHP raises an exception."
    ))
}

/// `SeamProgress::of`.
pub fn of(standing: &Standing, attempts: &[Attempt]) -> Result<Progress, Failure> {
    let mut results = Array::new();
    let mut active_run_id = None;
    let mut last_state = Value::Str("PASS".to_owned());
    for attempt in attempts {
        if attempt.status == "queued" || attempt.status == "running" {
            active_run_id = Some(attempt.id.clone());
            continue;
        }
        let Some(result) = at(&attempt.report, &["step_result"]) else {
            // The task ended this attempt before its step had a result.
            continue;
        };
        let Value::Array(result_array) = result else {
            return Err(malformed("step_result array"));
        };
        if result_array
            .iter()
            .any(|(key, _)| matches!(key, Key::Int(_)))
        {
            return Err(malformed("step_result with string keys"));
        }
        let Some(Value::Str(step)) = at(&attempt.report, &["seam", "step_id"]) else {
            return Err(malformed("seam.step_id string"));
        };
        let Some(artifacts) = get(&attempt.report, "seam").and_then(|seam| get(seam, "artifacts"))
        else {
            return Err(malformed("seam.artifacts"));
        };
        let Some(state) = get(result, "state") else {
            return Err(malformed("step_result.state"));
        };
        if step == "handoff" && at(result, &["observed", "acknowledgement"]).is_some() {
            // The acknowledgement was there before this attempt read it, so it is listed first.
            add_if_absent(
                &mut results,
                "handoff_acknowledgement",
                standing.acknowledgement.cloned().unwrap_or(Value::Null),
            );
        }
        let mut entry = result_array.clone();
        entry.set(key_from_str("attempt_id"), string(&attempt.id));
        entry.set(key_from_str("artifacts"), artifacts.clone());
        results.set(key_from_str(step), Value::Array(entry));
        last_state = state.clone();
    }
    if let Some(acknowledgement) = standing.acknowledgement {
        add_if_absent(
            &mut results,
            "handoff_acknowledgement",
            acknowledgement.clone(),
        );
    }
    let results_value = Value::Array(results.clone());
    let cursor = standing
        .steps
        .iter()
        .take_while(|id| {
            crate::seam_run_value::is_text(&results_value, &[id.as_str(), "state"], "PASS")
        })
        .count();
    let status = if standing.cancel_requested && active_run_id.is_none() {
        "cancelled"
    } else if standing.cancel_requested {
        "cancelling"
    } else if standing.superseded {
        "superseded"
    } else if !standing.written {
        "preview"
    } else if !standing.steps.is_empty() && cursor == standing.steps.len() {
        "completed"
    } else if last_state != Value::Str("PASS".to_owned()) {
        "blocked"
    } else {
        "ready"
    };

    Ok(Progress {
        status,
        cursor,
        results,
        active_run_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use molly_phpjson::decode;

    fn steps(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn attempt(id: &str, status: &str, report: &str) -> Attempt {
        Attempt {
            id: id.to_owned(),
            status: status.to_owned(),
            report: decode(report, 512).unwrap(),
        }
    }

    fn passed(step: &str) -> String {
        format!(
            r#"{{"seam":{{"step_id":"{step}","artifacts":[]}},"step_result":{{"state":"PASS","observed":{{}}}}}}"#
        )
    }

    fn standing<'a>(steps: &'a [String], written: bool) -> Standing<'a> {
        Standing {
            steps,
            written,
            cancel_requested: false,
            superseded: false,
            acknowledgement: None,
        }
    }

    #[test]
    fn an_unwritten_plan_is_in_preview() {
        let steps = steps(&["pre", "post"]);
        let progress = of(&standing(&steps, false), &[]).unwrap();
        assert_eq!((progress.status, progress.cursor), ("preview", 0));
        assert!(progress.results.is_empty());
    }

    #[test]
    fn passed_steps_move_the_cursor_and_finish_the_plan() {
        let steps = steps(&["pre", "post"]);
        let one = [attempt("a1", "completed", &passed("pre"))];
        let progress = of(&standing(&steps, true), &one).unwrap();
        assert_eq!((progress.status, progress.cursor), ("ready", 1));
        let two = [one[0].clone(), attempt("a2", "completed", &passed("post"))];
        let progress = of(&standing(&steps, true), &two).unwrap();
        assert_eq!((progress.status, progress.cursor), ("completed", 2));
        let first = get(&Value::Array(progress.results.clone()), "pre")
            .cloned()
            .unwrap();
        assert_eq!(
            crate::seam_run_value::to_json(&first).unwrap().to_string(),
            r#"{"state":"PASS","observed":[],"attempt_id":"a1","artifacts":[]}"#
        );
    }

    #[test]
    fn a_failed_latest_attempt_blocks_and_a_running_one_is_active() {
        let steps = steps(&["pre", "post"]);
        let failed = r#"{"seam":{"step_id":"pre","artifacts":[]},"step_result":{"state":"FAIL"}}"#;
        let progress = of(&standing(&steps, true), &[attempt("a1", "failed", failed)]).unwrap();
        assert_eq!((progress.status, progress.cursor), ("blocked", 0));
        let running = [
            attempt("a1", "completed", &passed("pre")),
            attempt("a2", "running", "{}"),
        ];
        let progress = of(&standing(&steps, true), &running).unwrap();
        assert_eq!(progress.active_run_id.as_deref(), Some("a2"));
        assert_eq!(progress.status, "ready");
    }

    #[test]
    fn an_attempt_without_a_result_is_skipped() {
        let steps = steps(&["pre"]);
        let ended = attempt(
            "a1",
            "failed",
            r#"{"seam":{"step_id":"pre","artifacts":[]}}"#,
        );
        let progress = of(&standing(&steps, true), &[ended]).unwrap();
        assert_eq!((progress.status, progress.cursor), ("ready", 0));
        assert!(progress.results.is_empty());
    }

    #[test]
    fn cancel_and_superseded_come_before_the_other_states() {
        let steps = steps(&["pre"]);
        let mut standing_now = standing(&steps, true);
        standing_now.cancel_requested = true;
        assert_eq!(of(&standing_now, &[]).unwrap().status, "cancelled");
        let active = [attempt("a1", "queued", "{}")];
        assert_eq!(of(&standing_now, &active).unwrap().status, "cancelling");
        standing_now.cancel_requested = false;
        standing_now.superseded = true;
        assert_eq!(of(&standing_now, &[]).unwrap().status, "superseded");
    }

    #[test]
    fn the_acknowledgement_is_listed_before_the_handoff_result_that_read_it() {
        let steps = steps(&["handoff"]);
        let report = r#"{"seam":{"step_id":"handoff","artifacts":[]},"step_result":{"state":"PASS","observed":{"acknowledgement":{"recipient":"x"}}}}"#;
        let ack = decode(r#"{"recipient":"x"}"#, 512).unwrap();
        let mut now = standing(&steps, true);
        now.acknowledgement = Some(&ack);
        let progress = of(&now, &[attempt("a1", "completed", report)]).unwrap();
        let keys: Vec<String> = progress
            .results
            .iter()
            .map(|(key, _)| key.to_text())
            .collect();
        assert_eq!(keys, ["handoff_acknowledgement", "handoff"]);
    }

    #[test]
    fn an_attempt_report_without_a_step_id_fails_closed() {
        let steps = steps(&["pre"]);
        let broken = attempt(
            "a1",
            "completed",
            r#"{"seam":{"artifacts":[]},"step_result":{"state":"PASS"}}"#,
        );
        assert!(matches!(
            of(&standing(&steps, true), &[broken]),
            Err(Failure::Closed(_))
        ));
    }
}
