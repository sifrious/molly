use super::*;

fn words(text: &str) -> Vec<String> {
    text.split(' ').map(str::to_owned).collect()
}

fn command(text: &str, kind: Kind) -> VerificationCommand {
    VerificationCommand {
        cmd: words(text),
        timeout_s: 60,
        kind,
    }
}

/// What is wrong with a list that has only this gate.
fn refused(text: &str) -> Vec<String> {
    verification_problems(&[command(text, Kind::Gate)])
}

#[test]
fn the_known_gates_are_accepted() {
    for gate in [
        "cargo fmt --check",
        "cargo fmt --all --check",
        "cargo fmt --check --all",
        "cargo fmt -- --check",
        "cargo fmt --all -- --check",
        "cargo fmt -p molly-verify --check",
        "cargo fmt --package molly-verify -p molly-run -- --check",
        "cargo fmt --check --",
        "cargo fmt --check -- --check",
        "cargo clippy",
        "cargo clippy --",
        "cargo clippy -- -D warnings",
        "cargo clippy --workspace --all-targets -- -D warnings",
        "cargo clippy --offline --locked -j 2 --workspace --all-targets -- -D warnings",
        "cargo clippy -p molly-run --package molly-verify --no-deps -- -D warnings",
        "cargo clippy --all-features -- -D warnings",
        "cargo clippy --no-default-features --features a_b,dep/c -- -D warnings",
    ] {
        assert_eq!(refused(gate), Vec::<String>::new(), "{gate}");
    }
}

/// `cargo fmt --check -- -- --check` writes the files: rustfmt takes every word after the
/// second `--` for a file.
#[test]
fn a_gate_that_writes_files_is_refused() {
    for gate in ["cargo fmt", "cargo fmt --all", "cargo fmt -p a --all --"] {
        assert_eq!(
            refused(gate),
            [format!(
                "gate_refused: {gate} (cargo fmt without --check writes files)"
            )]
        );
    }
    for gate in [
        "cargo fmt --check -- -- --check",
        "cargo fmt -- -- --check",
        "cargo fmt --check -- --emit files",
        "cargo fmt --check -- --backup",
        "cargo clippy --fix",
        "cargo clippy --fix --allow-dirty --allow-no-vcs -- -D warnings",
        "cargo clippy --workspace --fix -- -D warnings",
        "cargo clippy --target-dir src",
    ] {
        assert_eq!(refused(gate).len(), 1, "{gate}");
    }
}

/// Each of these exits 0 for code that it did not look at, or that has the lint.
#[test]
fn a_gate_that_checks_nothing_is_refused() {
    for gate in [
        "cargo fmt --check --version",
        "cargo fmt --check --help",
        "cargo fmt --check -h",
        "cargo fmt --check -- --version",
        "cargo fmt --check -- --help",
        "cargo fmt --check -- --print-config default -",
        "cargo fmt --check -- --config disable_all_formatting=true",
        "cargo fmt --check -- --config-path src",
        "cargo fmt --check --manifest-path other/Cargo.toml",
        "cargo clippy --version",
        "cargo clippy -V",
        "cargo clippy --help",
        "cargo clippy --explain absurd_extreme_comparisons",
        "cargo clippy --bins -- -D warnings",
        "cargo clippy --examples -- -D warnings",
        "cargo clippy --manifest-path other/Cargo.toml -- -D warnings",
        "cargo clippy --config build.rustflags=[\"--cap-lints=allow\"] -- -D warnings",
        "cargo clippy -- -D warnings --cap-lints allow",
        "cargo clippy -- -D warnings -A warnings",
        "cargo clippy -- -D warnings -W warnings",
        "cargo clippy --workspace -- -D warning",
        "cargo clippy -- -D nosuchlint",
        "cargo clippy -- -D clippy::nosuch",
        "cargo clippy -- -D /",
    ] {
        assert_eq!(refused(gate).len(), 1, "{gate}");
    }
}

#[test]
fn any_other_command_is_no_gate() {
    for gate in [
        "",
        "cargo",
        "cargo test",
        "cargo test --offline",
        "cargo check",
        "cargo +nightly fmt --check",
        "cargo +stable clippy -- -D warnings",
        "cargo --offline clippy",
        "cargo --config x.toml fmt --check",
        "cargo fmt2 --check",
        "Cargo fmt --check",
        "./cargo fmt --check",
        "tools/cargo fmt --check",
        "/usr/local/bin/cargo fmt --check",
        "cargo-fmt fmt --check",
        "cargo-clippy clippy",
        "rustfmt --check src/lib.rs",
        "env cargo fmt --check",
        "sh -c cargo fmt --check",
        "true",
        "vendor/bin/pint --test",
        "vendor/bin/pest",
    ] {
        assert_eq!(
            refused(gate),
            [format!(
                "gate_refused: {gate} (a gate begins with the words cargo fmt or cargo clippy)"
            )]
        );
    }
    let mut empty = command("", Kind::Gate);
    empty.cmd.clear();
    assert_eq!(verification_problems(&[empty]).len(), 1);
}

#[test]
fn a_refused_word_is_named_with_the_words_that_are_accepted() {
    for (gate, why) in [
        (
            "cargo fmt --check -q",
            "-q is not one of --all, --check, -p <package>, --package <package>",
        ),
        (
            "cargo clippy --fix",
            "--fix is not one of --workspace, --all-targets, --all-features, --no-default-features, --features <list>, --no-deps, --offline, --locked, -p <package>, --package <package>, -j <number>",
        ),
        (
            "cargo clippy --workspace -D warnings",
            "-D is not one of --workspace, --all-targets, --all-features, --no-default-features, --features <list>, --no-deps, --offline, --locked, -p <package>, --package <package>, -j <number>",
        ),
    ] {
        assert_eq!(refused(gate), [format!("gate_refused: {gate} ({why})")]);
    }
}

/// Clippy only warns about a lint that it does not know, so `-D warning` checks nothing and
/// exits 0. No name of a lint is accepted: the words after `--` are these, or there are none.
#[test]
fn the_words_after_the_two_dashes_are_fixed() {
    for after in [
        "-D warning",
        "-D clippy::nosuch",
        "-D clippy::all",
        "-D",
        "warnings",
        "warnings -D",
        "-Dwarnings",
        "-D @lints",
        "-D Warnings",
        "-D warnings -D warnings",
        "-D warnings -D clippy::all",
        "-D warnings -A warnings",
        "-D warnings --",
        "-D warnings -- -D warnings",
        "-- -D warnings",
        "-A warnings",
        "--check",
        "",
    ] {
        assert_eq!(
            refused(&format!("cargo clippy -- {after}")),
            [format!(
                "gate_refused: cargo clippy -- {after} (after -- only -D warnings is accepted)"
            )]
        );
    }
    for after in [
        "--all --check",
        "--check --check",
        "--check --",
        "-- --check",
        "--checks",
        "-D warnings",
    ] {
        assert_eq!(
            refused(&format!("cargo fmt --check -- {after}")),
            [format!(
                "gate_refused: cargo fmt --check -- {after} (after -- only --check is accepted)"
            )]
        );
    }
}

/// `"-D warnings"` as one word names the lint ` warnings`, which no one knows either.
#[test]
fn two_words_in_one_are_refused() {
    for (cmd, why) in [
        (
            ["cargo", "clippy", "--", "-D warnings"],
            "after -- only -D warnings is accepted",
        ),
        (
            ["cargo", "fmt", "--check", "-p a"],
            "-p a is not one of --all, --check, -p <package>, --package <package>",
        ),
    ] {
        let mut gate = command("", Kind::Gate);
        gate.cmd = cmd.map(str::to_owned).to_vec();
        assert_eq!(
            verification_problems(&[gate]),
            [format!("gate_refused: {} ({why})", cmd.join(" "))]
        );
    }
}

/// An option cannot take the next option for its value, and only these characters are known.
#[test]
fn an_option_with_a_value_needs_one() {
    for (gate, option) in [
        ("cargo fmt --check -p", "-p <package>"),
        ("cargo fmt -p --check", "-p <package>"),
        ("cargo fmt --package -- --check", "--package <package>"),
        ("cargo fmt --check -p ", "-p <package>"),
        ("cargo fmt --check -p ../other", "-p <package>"),
        ("cargo clippy -p --fix", "-p <package>"),
        ("cargo clippy --features", "--features <list>"),
        ("cargo clippy -j -- -D warnings", "-j <number>"),
        ("cargo clippy -p @file", "-p <package>"),
        ("cargo clippy -p name@1.0", "-p <package>"),
        ("cargo clippy -p a:b", "-p <package>"),
        ("cargo clippy --features a=b", "--features <list>"),
    ] {
        assert_eq!(
            refused(gate),
            [format!(
                "gate_refused: {gate} ({option} needs a value of letters, digits and _-,/)"
            )]
        );
    }
}

#[test]
fn only_the_gates_of_a_list_are_looked_at_and_each_is_named() {
    let list = [
        command("cargo fmt", Kind::Test),
        command("cargo clippy --fix", Kind::Test),
        command("", Kind::Test),
        command("cargo fmt --check", Kind::Gate),
        command("cargo fmt", Kind::Gate),
        command("cargo test", Kind::Test),
        command("cargo test", Kind::Gate),
    ];
    let problems = verification_problems(&list);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("gate_refused: cargo fmt (cargo fmt without"));
    assert!(problems[1].starts_with("gate_refused: cargo test (a gate begins"));
    assert!(verification_problems(&[]).is_empty());
}

/// The last part of the program decides, as it did before gates existed. This says only how
/// the output is read: `tests_not_confirmed` still has to find every protected test in it.
#[test]
fn cargo_test_is_known_by_its_program_and_the_word_test() {
    for text in [
        "cargo test",
        "cargo test --offline",
        "/usr/local/bin/cargo test",
        "cargo +nightly test",
        "cargo --offline test -p a",
    ] {
        assert!(is_cargo_test(&words(text)), "{text}");
    }
    for text in [
        "",
        "cargo",
        "test",
        "cargo fmt --check",
        "cargo nextest run",
        "cargo-test test",
        "vendor/bin/pest test",
        "sh -c cargo test",
    ] {
        assert!(!is_cargo_test(&words(text)), "{text}");
    }
    assert!(!is_cargo_test(&[]));
}
