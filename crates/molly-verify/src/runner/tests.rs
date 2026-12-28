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
        "vendor/bin/pint --test",
        "vendor/bin/pint --test src/Calc.php",
        "vendor/bin/pint --test src tests/Unit/a b.php",
        "vendor/bin/pint src/Calc.php --test",
        "gofmt -l .",
        "gofmt -l -s calc main.go",
        "go vet",
        "go vet .",
        "go vet ./...",
        "go vet ./calc ./tools/...",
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
    for gate in ["vendor/bin/pint", "vendor/bin/pint src/Calc.php"] {
        assert_eq!(
            refused(gate),
            [format!(
                "gate_refused: {gate} (vendor/bin/pint without --test writes files)"
            )]
        );
    }
    for gate in [
        "vendor/bin/pint --repair",
        "vendor/bin/pint --test --repair",
        "vendor/bin/pint --test --output-to-file=src/Calc.php",
        "vendor/bin/pint --test --cache-file src/Calc.php",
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
        "vendor/bin/pint --test --version",
        "vendor/bin/pint --test -V",
        "vendor/bin/pint --test --help",
        "vendor/bin/pint --test --dirty",
        "vendor/bin/pint --test --diff=main",
        "vendor/bin/pint --test --preset empty",
        "vendor/bin/pint --test --preset=empty",
        "vendor/bin/pint --test --config src/pint.json",
        "vendor/bin/pint --test --no-config",
        "vendor/bin/pint --test --silent",
        "vendor/bin/pint --test ../other",
        "vendor/bin/pint --test src/../../other",
        "vendor/bin/pint --test /tmp",
        "vendor/bin/pint --test ",
        "gofmt -l",
        "gofmt .",
        "gofmt -s .",
        "gofmt -l -w .",
        "gofmt -l -r a->b .",
        "gofmt -l ../other",
        "gofmt -l /tmp",
        "gofmt -l -- .",
        "go vet -vettool=./x ./...",
        "go vet -printf=false ./...",
        "go vet -n ./...",
        "go vet -C other ./...",
        "go vet -tags=x ./...",
        "go vet fmt",
        "go vet ../...",
        "go vet ./../other",
        "go vet ./a...",
        "go vet ./.../a",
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
        "pint --test",
        "./vendor/bin/pint --test",
        "/app/vendor/bin/pint --test",
        "tools/vendor/bin/pint --test",
        "php vendor/bin/pint --test",
        "vendor/bin/../bin/pint --test",
        "vendor/bin/pest",
        "vendor/bin/phpunit tests/Unit",
        "go",
        "go test ./...",
        "go build ./...",
        "go -C other vet ./...",
        "/usr/local/go/bin/gofmt -l .",
        "./go vet ./...",
    ] {
        assert_eq!(
            refused(gate),
            [format!(
                "gate_refused: {gate} (a gate begins with the words cargo fmt, cargo clippy, vendor/bin/pint, gofmt or go vet)"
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
            "vendor/bin/pint --bail src",
            "--bail is not one of --test, <path>",
        ),
        (
            "vendor/bin/pint --test ../other",
            "../other is not one of --test, <path>",
        ),
        (
            "cargo fmt --check src/lib.rs",
            "src/lib.rs is not one of --all, --check, -p <package>, --package <package>",
        ),
        (
            "vendor/bin/pint --test -- src",
            "nothing is accepted after --",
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
/// the output is read: the tests of every protected file still have to be in it.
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

const PEST: TestRunner = TestRunner::Php(Php::Pest);
const PHP_UNIT: TestRunner = TestRunner::Php(Php::PhpUnit);

#[test]
fn a_test_runner_is_known_by_its_program_with_nothing_but_paths() {
    for (text, runner) in [
        ("cargo test", TestRunner::Cargo),
        (
            "cargo test --offline -- --test-threads=1",
            TestRunner::Cargo,
        ),
        ("/usr/local/bin/cargo +nightly test", TestRunner::Cargo),
        ("vendor/bin/pest", PEST),
        ("vendor/bin/pest tests/Unit/CalcTest.php", PEST),
        ("vendor/bin/pest tests/Unit tests/Feature/A.php", PEST),
        ("vendor/bin/phpunit", PHP_UNIT),
        ("vendor/bin/phpunit tests/Unit/CalcTest.php", PHP_UNIT),
    ] {
        assert_eq!(test_runner(&words(text)), Some(runner), "{text}");
    }
}

/// With each of these words the program can run other tests, or say something else about them.
/// Nobody confirms such a run, so it needs a review as before.
#[test]
fn a_command_that_can_say_something_else_has_no_test_runner() {
    for program in ["vendor/bin/pest", "vendor/bin/phpunit"] {
        for word in [
            "--log-junit",
            "--log-junit=report.xml",
            "--parallel",
            "-p",
            "--filter",
            "--filter=adds",
            "--group=fast",
            "--exclude-group=slow",
            "--testsuite=Unit",
            "--configuration",
            "-c",
            "--no-configuration",
            "--bootstrap",
            "--list-tests",
            "--colors=never",
            "--ci",
            "--all",
            "--compact",
            "--bail",
            "--",
            "-",
            "",
            "/tmp/OtherTest.php",
            "../OtherTest.php",
            "tests/../../OtherTest.php",
            "./tests/Unit",
            ".",
        ] {
            let cmd = [program, "tests/Unit/CalcTest.php", word].map(str::to_owned);
            assert_eq!(test_runner(&cmd), None, "{cmd:?}");
            let cmd = [program, word, "tests/Unit/CalcTest.php"].map(str::to_owned);
            assert_eq!(test_runner(&cmd), None, "{cmd:?}");
        }
    }
    for text in [
        "pest",
        "phpunit",
        "./vendor/bin/pest",
        "/app/vendor/bin/pest",
        "vendor/pestphp/pest/bin/pest",
        "vendor/bin/paratest",
        "vendor/bin/pint --test",
        "php vendor/bin/pest",
        "php -d memory_limit=-1 vendor/bin/pest",
        "composer test",
        "composer exec pest",
        "php artisan test",
        "sh -c vendor/bin/pest",
        "env vendor/bin/pest",
        "vendor/bin/Pest",
        "cargo fmt --check",
        "cargo",
        "",
    ] {
        assert_eq!(test_runner(&words(text)), None, "{text}");
    }
    assert_eq!(test_runner(&[]), None);
}

#[test]
fn a_go_test_is_known_when_its_words_change_neither_the_tests_nor_the_build() {
    for text in [
        "go test",
        "go test .",
        "go test ./...",
        "go test ./calc ./tools/...",
        "go test -v -race -count=1 ./...",
    ] {
        assert_eq!(test_runner(&words(text)), Some(TestRunner::Go), "{text}");
    }
    for word in [
        "-run",
        "-run=TestA",
        "-skip=TestA",
        "-short",
        "-json",
        "-count=0",
        "-list=.",
        "-c",
        "-n",
        "-exec=true",
        "-toolexec=./x",
        "-overlay=x.json",
        "-modfile=x.mod",
        "-mod=mod",
        "-tags=x",
        "-ldflags=-X",
        "-vet=off",
        "-C",
        "-args",
        "--",
        "",
        "fmt",
        "example.com/calc",
        "calc_test.go",
        "./../other",
        "../...",
        "/tmp",
        "./a...",
    ] {
        let cmd = ["go", "test", word, "./..."].map(str::to_owned);
        assert_eq!(test_runner(&cmd), None, "{cmd:?}");
    }
    for text in [
        "go",
        "go vet ./...",
        "go -C x test ./...",
        "/usr/local/go/bin/go test ./...",
        "./go test ./...",
        "gotestsum ./...",
        "sh -c go test ./...",
    ] {
        assert_eq!(test_runner(&words(text)), None, "{text}");
    }
}

/// The folder has to be there for every program in it, also when nobody can confirm the run.
#[test]
fn a_program_from_vendor_needs_vendor() {
    for text in [
        "vendor/bin/pest",
        "vendor/bin/pest --parallel",
        "vendor/bin/phpunit tests",
        "vendor/bin/pint --test",
        "vendor/bin/phpstan",
    ] {
        assert!(needs_vendor(&words(text)), "{text}");
    }
    for text in [
        "",
        "cargo test",
        "php vendor/bin/pest",
        "composer test",
        "/app/vendor/bin/pest",
        "vendor/binary",
        "tools/vendor/bin/pest",
    ] {
        assert!(!needs_vendor(&words(text)), "{text}");
    }
    assert!(!needs_vendor(&[]));
}

/// The list has every test of the files: `--all` leaves the groups of `phpunit.xml` out of
/// account, and `--ci` does the same for `->only()`. The run gets neither, so a test that the
/// project leaves out is missing in its report.
#[test]
fn the_list_is_asked_for_every_test() {
    assert_eq!(
        list_options(Php::Pest, "/tmp/a b/list.xml"),
        [
            "--all",
            "--ci",
            "--colors=never",
            "--list-tests-xml",
            "/tmp/a b/list.xml"
        ]
    );
    assert_eq!(
        list_options(Php::PhpUnit, "list.xml"),
        ["--all", "--colors=never", "--list-tests-xml", "list.xml"]
    );
    assert_eq!(
        report_options("/tmp/a b/report.xml"),
        ["--colors=never", "--log-junit", "/tmp/a b/report.xml"]
    );
}
