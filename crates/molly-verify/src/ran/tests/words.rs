//! The words by which a command chooses its tests.

use super::*;

fn words(text: &str) -> Vec<String> {
    list(&text.split(' ').collect::<Vec<_>>())
}

#[test]
fn the_words_that_choose_tests_are_no_options_and_no_values() {
    for (cmd, expected) in [
        ("cargo test", &[][..]),
        ("cargo test adds", &["adds"]),
        ("cargo test --lib a::tests:: --offline", &["a::tests::"]),
        ("cargo +nightly --offline test adds", &["adds"]),
        ("cargo test -- adds subs", &["adds", "subs"]),
        ("cargo test adds -- subs", &["adds", "subs"]),
        ("cargo test --offline -j 2 -p test --test a --bin b", &[]),
        (
            "cargo test --features x,y -F z --exclude c --example d --bench e",
            &[],
        ),
        (
            "cargo test --package a --jobs 2 --profile p --target t --target-dir d",
            &[],
        ),
        (
            "cargo test --manifest-path a/Cargo.toml -m b/Cargo.toml --message-format short",
            &[],
        ),
        (
            "cargo test --color never --config a.toml --lockfile-path l -Z flag -C dir",
            &[],
        ),
        ("cargo test --test=a adds", &["adds"]),
        ("cargo test --no-fail-fast --release adds", &["adds"]),
        ("cargo test -- --test-threads=2", &[]),
        ("cargo test adds -- --test-threads 2", &["adds"]),
        ("cargo test -- --test-threads=2 adds", &["adds"]),
        (
            "cargo test -- --nocapture --no-capture --show-output adds",
            &["adds"],
        ),
    ] {
        assert_eq!(chosen(&words(cmd)), Some(list(expected)), "{cmd}");
    }
}

/// Before `--` such a word is an option of Cargo, and an error.
#[test]
fn another_option_of_the_test_program_can_choose_too() {
    for option in [
        "--skip",
        "--exact",
        "--ignored",
        "--include-ignored",
        "--test",
        "--bench",
        "--list",
        "-q",
        "--skip=adds",
        "--unheard-of",
        "-p",
    ] {
        for cmd in [
            format!("cargo test -- {option}"),
            format!("cargo test adds -- {option} adds"),
            format!("cargo test -- --nocapture subs {option}"),
        ] {
            assert_eq!(chosen(&words(&cmd)), None, "{cmd}");
        }
    }
}
