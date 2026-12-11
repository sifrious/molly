// Generated from the PHP classes at e66a8ca62e2d by the molly-queue catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_bloom::display_status::DisplayStatus;

const ALL: &[&str] = &[
    "pending",
    "preparing",
    "running",
    "awaiting_approval",
    "approved",
    "failed",
    "stopped",
    "handed_off",
    "merged",
];
const FROM: &[(&str, Option<&str>)] = &[
    ("pending", Some("pending")),
    ("preparing", Some("preparing")),
    ("running", Some("running")),
    ("awaiting_approval", Some("awaiting_approval")),
    ("approved", Some("approved")),
    ("failed", Some("failed")),
    ("stopped", Some("stopped")),
    ("handed_off", Some("handed_off")),
    ("merged", Some("merged")),
    ("", None),
    ("Pending", None),
    (" pending", None),
    ("pending ", None),
    ("awaiting-approval", None),
    ("handedoff", None),
    ("done", None),
    ("pending\n", None),
];

#[test]
fn all_lists_the_cases_in_php_order() {
    let names: Vec<&str> = DisplayStatus::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(names, ALL);
}

#[test]
fn from_value_matches_php_try_from() {
    for (input, want) in FROM {
        assert_eq!(
            DisplayStatus::from_value(input).map(|s| s.as_str()),
            *want,
            "{input:?}"
        );
    }
}

#[test]
fn from_value_inverts_as_str() {
    for s in DisplayStatus::ALL {
        assert_eq!(DisplayStatus::from_value(s.as_str()), Some(s));
    }
}
