use super::*;
use crate::Kind;
use crate::contain::Containment;
use crate::testing::{PHP, Repository};

const FILES: [&str; 2] = ["tests/ATest.php", "tests/Unit/BTest.php"];

/// A program that answers `--list-tests-xml <file> <paths>` like Pest and PHPUnit. The class of
/// a test is `P\` and the path of its file, and the file says how many cases it has. `call` in
/// the working directory says how the program was called.
const LISTS: &str = r#"#!/usr/bin/env php
<?php
file_put_contents('call', implode(' ', array_slice($argv, 1)));
$at = array_search('--list-tests-xml', $argv);
$list = "<testSuite><tests>\n";
foreach (array_slice($argv, $at + 2) as $file) {
    $list .= "<testClass name=\"P\\$file\">\n";
    foreach (explode(' ', file_get_contents($file)) as $case) {
        $list .= "<testMethod name=\"$case\"/>\n";
    }
    $list .= "</testClass>\n";
}
file_put_contents($argv[$at + 1], "$list</tests></testSuite>\n");
"#;

fn repository(label: &str) -> Repository {
    Repository::new(label, &[(FILES[0], "one two"), (FILES[1], "one")])
}

/// The numbers that `list_cases` gives for a command that runs `program`.
fn cases(
    repository: &Repository,
    program: Php,
    words: &[&str],
    timeout_s: u64,
) -> Result<BTreeMap<String, usize>, String> {
    let command = VerificationCommand {
        cmd: words.iter().map(|word| (*word).to_owned()).collect(),
        timeout_s,
        kind: Kind::Test,
    };
    let (base, scratch) = (repository.path(), repository.scratch());
    let scrub = Scrubber::new(&scratch, &base);
    let files = FILES.map(str::to_owned);
    let contain = Containment::none();
    list_cases(&base, &scratch, &command, program, &files, &scrub, &contain)
        .map(|listing| listing.numbers)
}

#[test]
fn a_program_lists_the_cases_of_the_files_and_not_of_its_command() {
    let repository = repository("listing-right");
    for (word, program, options, mark) in [
        (
            "vendor/bin/pest",
            Php::Pest,
            "--all --ci --colors=never",
            "",
        ),
        (
            "vendor/bin/phpunit",
            Php::PhpUnit,
            "--all --colors=never",
            "P\\",
        ),
    ] {
        repository.program(word, LISTS);
        let listed = cases(&repository, program, &[word, "src", "other"], 60);
        let class = |file: &str| format!("{mark}{file}");
        let expected = BTreeMap::from([(class(FILES[0]), 2), (class(FILES[1]), 1)]);
        assert_eq!(listed, Ok(expected), "only Pest puts a mark before a class");
        let call = std::fs::read_to_string(repository.path().join("call")).expect("a call");
        let file = repository
            .scratch()
            .join(format!("{}.xml", word.replace('/', "-")));
        assert_eq!(
            call.trim(),
            format!(
                "{options} --list-tests-xml {} {} {}",
                file.display(),
                FILES[0],
                FILES[1]
            )
        );
    }
}

/// The blocker about a program with this code, which does not give a list.
fn blocker(label: &str, program: &str, timeout_s: u64) -> String {
    let repository = repository(label);
    repository.program("vendor/bin/pest", &format!("{PHP}{program}"));
    cases(&repository, Php::Pest, &["vendor/bin/pest"], timeout_s).expect_err("no list")
}

const NEEDS: &str = "To count the protected tests, vendor/bin/pest has to know --list-tests-xml and --all: PHPUnit 12.5 or later, or Pest 4 or later. The end of its output:";

#[test]
fn a_program_that_fails_is_named_with_the_end_of_its_output() {
    let call = "vendor/bin/pest tests/ATest.php tests/Unit/BTest.php";
    let old =
        r#"echo "PHPUnit 11.5\n\n"; fwrite(STDERR, "Unknown option in ".getcwd()."\n"); exit(2);"#;
    assert_eq!(
        blocker("listing-old", old, 60),
        format!(
            "tests_not_listed: command_failed: {call} (exit 2). {NEEDS}\nPHPUnit 11.5\nUnknown option in <workspace>"
        )
    );
    assert_eq!(
        blocker("listing-slow", "sleep(20);", 0),
        format!("tests_not_listed: timeout: {call}. {NEEDS}\n")
    );
}

#[test]
fn a_program_that_exits_0_without_a_whole_list_is_named_too() {
    assert_eq!(
        blocker("listing-silent", "", 60),
        format!("tests_not_listed: its list cannot be used: it is empty. {NEEDS}\n")
    );
    let cut = "file_put_contents($argv[array_search('--list-tests-xml', $argv) + 1], '<testSuite><tests>');";
    assert_eq!(
        blocker("listing-cut", cut, 60),
        format!("tests_not_listed: its list cannot be used: it ends inside of <tests>. {NEEDS}\n")
    );
}

#[test]
fn a_program_that_is_not_there_is_named_too() {
    let missing = cases(
        &repository("listing-missing"),
        Php::Pest,
        &["vendor/bin/pest"],
        60,
    );
    let blocker = missing.expect_err("no program");
    assert!(
        blocker.starts_with("tests_not_listed: command_unavailable: vendor/bin/pest "),
        "{blocker}"
    );
    assert!(blocker.contains(NEEDS), "{blocker}");
}

/// The blocker stays short, also when the program prints a lot.
#[test]
fn only_the_end_of_a_long_output_is_in_the_blocker() {
    let program = r#"for ($i = 1; $i <= 50; $i++) { echo "line $i\n"; } exit(1);"#;
    let blocker = blocker("listing-long", program, 60);
    let lines: Vec<&str> = blocker.lines().skip(1).collect();
    assert_eq!(lines.len(), 12, "{blocker}");
    assert_eq!((lines[0], lines[11]), ("line 39", "line 50"));
}

mod loaded;
mod script;
