//! What a verdict means: the status a run ends with and the process exit code.

use molly_verify::Outcome;

/// Each outcome, the text a verdict carries, the run status and the exit code.
const MEANINGS: [(Outcome, &str, &str, u8); 4] = [
    (Outcome::Pass, "PASS", "succeeded", 0),
    (Outcome::Fail, "FAIL", "failed", 1),
    (Outcome::ReviewRequired, "REVIEW_REQUIRED", "needs_input", 3),
    (Outcome::NotRun, "NOT_RUN", "failed", 3),
];

#[test]
fn every_outcome_has_one_run_status_and_one_exit_code() {
    for (outcome, text, status, code) in MEANINGS {
        assert_eq!(outcome.as_str(), text);
        assert_eq!(outcome.run_status(), status, "{text}");
        assert_eq!(outcome.exit_code(), code, "{text}");
    }
}

#[test]
fn a_verdict_is_read_back_from_its_text() {
    for (outcome, text, _, _) in MEANINGS {
        assert_eq!(Outcome::parse(text), outcome, "{text}");
    }
}

#[test]
fn text_that_names_no_outcome_means_nothing_was_verified() {
    for text in ["", "pass", "PASSED", "running"] {
        assert_eq!(Outcome::parse(text), Outcome::NotRun, "{text:?}");
    }
}
