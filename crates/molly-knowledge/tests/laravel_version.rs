// Generated from the PHP classes at 514749cd3726 by the molly-queue MME-9513 catalog builder.
// Expected values are PHP outputs; do not edit them by hand.

use molly_knowledge::laravel_version::{check_requested, major_from_version};

const MAJORS: &[(&str, Option<&str>)] = &[
    ("11.9.2", Some("11")),
    ("v11.9.2", Some("11")),
    ("dev-master", None),
    ("11.x-dev", Some("11")),
    ("x", None),
    ("", None),
    ("٣", None),
    ("release 10 build 2", Some("10")),
    ("00012", Some("00012")),
    ("v", None),
    ("é11", Some("11")),
    ("café 11.2", Some("11")),
    ("日本語7x", Some("7")),
    ("٣٤ 12", Some("12")),
    ("ß1", Some("1")),
    ("🚀🚀🚀9", Some("9")),
];

const CHECKS: &[(&str, Option<&str>, bool, &str)] = &[
    ("11", None, true, "11"),
    ("11", Some(""), true, "11"),
    ("11", Some("11"), true, "11"),
    (
        "11",
        Some("10"),
        false,
        "KNOWLEDGE_VERSION_MISMATCH: Laravel 11 is installed, not Laravel 10.",
    ),
    (
        "11",
        Some("v11"),
        false,
        "KNOWLEDGE_VERSION_MISMATCH: Laravel 11 is installed, not Laravel v11.",
    ),
    (
        "11",
        Some(" 11"),
        false,
        "KNOWLEDGE_VERSION_MISMATCH: Laravel 11 is installed, not Laravel  11.",
    ),
    (
        "9",
        Some("11.0"),
        false,
        "KNOWLEDGE_VERSION_MISMATCH: Laravel 9 is installed, not Laravel 11.0.",
    ),
];

#[test]
fn major_matches_php() {
    for (input, want) in MAJORS {
        assert_eq!(major_from_version(input).as_deref(), *want, "{input:?}");
    }
}

#[test]
fn requested_check_matches_php() {
    for (installed, requested, ok, want) in CHECKS {
        let got = check_requested(installed, *requested);
        if *ok {
            assert_eq!(got, Ok(want.to_string()), "{installed:?} {requested:?}");
        } else {
            assert_eq!(got, Err(want.to_string()), "{installed:?} {requested:?}");
        }
    }
}
