//! Why the facilitator does not let a run start, in words for the caller.

use molly_loop::facilitator::{Action, Reason, next};
use molly_loop::gaps::Missing;
use molly_loop::step::Step;
use molly_loop::steps::Fix;

use super::LoopGate;

/// The code, whether only a person can go on, and each thing that is open.
type Why = (&'static str, bool, Vec<String>);

/// `None` when the next step is a fix that Molly can make.
pub(super) fn of(gate: &LoopGate) -> Option<Why> {
    let next = next(&gate.input.run, &gate.input.texts);
    match &next {
        Action::Run {
            step: Step::Fix,
            reason: Reason::Refused { missing, .. },
        } => {
            let fix = gate.earlier_fix()?;
            let left = missing.iter().all(|gap| is_for_the_caller(gap, fix));
            left.then(|| ("fix_needs_evidence", false, listed(Step::Fix, missing)))
        }
        Action::Run {
            step: Step::Fix, ..
        } => None,
        other => Some(explain(other)),
    }
}

/// Whether the gap closes with captures and runs of the change that is there already. A run that
/// failed is no such gap: the change itself is wrong.
fn is_for_the_caller(gap: &Missing, fix: &Fix) -> bool {
    let failed = |item: &molly_loop::steps::FixedItem| item.runs.failed > 0;
    let field = gap.field.as_str();
    match field {
        "control" => fix.control.failed == 0,
        _ if field.ends_with(".runs") => !fix.items.iter().any(failed),
        _ => field.contains("].after["),
    }
}

fn explain(next: &Action) -> Why {
    match next {
        Action::AskPerson {
            step,
            questions,
            missing,
        } => {
            let asked = questions.iter().map(|question| question.text.clone());
            let problems = asked.chain(listed(*step, missing)).collect();
            ("needs_person", true, problems)
        }
        Action::Stopped { step, known, .. } => {
            let problem = format!("{step} stopped: {known}");
            ("step_stopped", true, vec![problem])
        }
        Action::Finished { .. } => {
            let problem = "the loop has finished".to_owned();
            ("loop_finished", false, vec![problem])
        }
        Action::Run {
            reason: Reason::NothingToFix { .. },
            step,
        } => {
            let problem = format!("the loop ended without a change. Only {step} is left");
            ("loop_finished", false, vec![problem])
        }
        Action::Run { step, .. } if *step > Step::Fix => {
            let problem = format!("the fix is done. {step} comes next");
            ("fix_done", false, vec![problem])
        }
        Action::Run { step, reason } => {
            let problems = match reason {
                Reason::Refused { missing, .. } => listed(*step, missing),
                _ => vec![format!("{step} comes first")],
            };
            ("step_unfinished", false, problems)
        }
    }
}

fn listed(step: Step, missing: &[Missing]) -> Vec<String> {
    let line = |gap: &Missing| format!("{step}: {}: {}", gap.field, gap.why);
    missing.iter().map(line).collect()
}
