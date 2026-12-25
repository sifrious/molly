//! A gate never confirms a test, and fails as a test command does.

use super::*;

fn gate(text: &str) -> VerificationCommand {
    VerificationCommand {
        kind: Kind::Gate,
        ..command(text)
    }
}

/// Also when a gate prints what `cargo test` prints, or has the word `test` in it.
#[test]
fn a_gate_that_exits_0_never_confirms_a_test() {
    for text in ["cargo fmt --check", "cargo clippy -p test", "cargo test"] {
        for expected in [
            all_passed(),
            Expected::Files(Ok(BTreeMap::new())),
            Expected::Files(Err("why".to_owned())),
            Expected::Cases(&classes(&[("A", 1)]), passed(&["A"])),
            Expected::Unreadable,
        ] {
            assert_eq!(
                classify(
                    &gate(text),
                    &ended(Some(0), BOTH_OK),
                    BOTH_OK.as_bytes(),
                    &expected
                ),
                Finding::GatePassed,
                "{text}"
            );
        }
    }
}

#[test]
fn a_gate_that_does_not_exit_0_says_the_same_as_a_test_command() {
    let mut stopped = ended(Some(0), "");
    stopped["timed_out"] = json!(true);
    let mut escaped = ended(Some(0), "");
    escaped["escaped_group"] = json!(true);
    for record in [
        ended(Some(1), "Diff in src/lib.rs:8:"),
        ended(Some(101), ""),
        ended(None, ""),
        stopped,
        escaped,
        json!({"exit_code": null, "timed_out": false, "error": "not found"}),
    ] {
        let text = "cargo fmt --check";
        let found = classify(&gate(text), &record, b"", &all_passed());
        assert_eq!(
            found,
            classify(&command(text), &record, b"", &all_passed()),
            "{record}"
        );
        assert!(
            matches!(found, Finding::Blocked(_) | Finding::Unavailable(_)),
            "{found:?}"
        );
    }
}
