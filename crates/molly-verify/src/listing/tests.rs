use super::*;
use crate::Kind;
use crate::testing::Repository;

const FILES: [&str; 2] = ["tests/ATest.php", "tests/Unit/BTest.php"];

/// A program that answers `--list-tests-xml <file> <paths>` like Pest and PHPUnit. The class of
/// a test is `P\` and the path of its file, and the file says how many cases it has. `call` in
/// the working directory says how the program was called.
const LISTS: &str = r#"#!/bin/sh
echo "$*" > call
while [ "$1" != --list-tests-xml ]; do shift; done
out=$2; shift 2
echo '<testSuite><tests>' > "$out"
for file in "$@"; do
  printf '<testClass name="P\\%s">\n' "$file" >> "$out"
  for case in $(cat "$file"); do echo "<testMethod name=\"$case\"/>" >> "$out"; done
  echo "</testClass>" >> "$out"
done
echo '</tests></testSuite>' >> "$out"
"#;

fn repository(label: &str) -> Repository {
    Repository::new(label, &[(FILES[0], "one two"), (FILES[1], "one")])
}

/// What `list_cases` gives for a command that runs `program`.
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
    list_cases(&base, &scratch, &command, program, &files, &scrub)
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

/// The blocker about a program that does not give a list.
fn blocker(label: &str, program: &str, timeout_s: u64) -> String {
    let repository = repository(label);
    repository.program("vendor/bin/pest", program);
    cases(&repository, Php::Pest, &["vendor/bin/pest"], timeout_s).expect_err("no list")
}

const NEEDS: &str = "To count the protected tests, vendor/bin/pest has to know --list-tests-xml and --all: PHPUnit 12.5 or later, or Pest 4 or later. The end of its output:";

#[test]
fn a_program_that_fails_is_named_with_the_end_of_its_output() {
    let call = "vendor/bin/pest tests/ATest.php tests/Unit/BTest.php";
    let old =
        "#!/bin/sh\necho 'PHPUnit 11.5'\necho\necho \"Unknown option in $(pwd)\" >&2\nexit 2\n";
    assert_eq!(
        blocker("listing-old", old, 60),
        format!(
            "tests_not_listed: command_failed: {call} (exit 2). {NEEDS}\nPHPUnit 11.5\nUnknown option in <workspace>"
        )
    );
    assert_eq!(
        blocker("listing-slow", "#!/bin/sh\nexec sleep 20\n", 0),
        format!("tests_not_listed: timeout: {call}. {NEEDS}\n")
    );
}

#[test]
fn a_program_that_exits_0_without_a_whole_list_is_named_too() {
    assert_eq!(
        blocker("listing-silent", "#!/bin/sh\n", 60),
        format!("tests_not_listed: its list cannot be used: it is empty. {NEEDS}\n")
    );
    let cut = "#!/bin/sh\nwhile [ \"$1\" != --list-tests-xml ]; do shift; done\necho '<testSuite><tests>' > \"$2\"\n";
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
    let program =
        "#!/bin/sh\ni=0\nwhile [ $i -lt 50 ]; do i=$((i+1)); echo \"line $i\"; done\nexit 1\n";
    let blocker = blocker("listing-long", program, 60);
    let lines: Vec<&str> = blocker.lines().skip(1).collect();
    assert_eq!(lines.len(), 12, "{blocker}");
    assert_eq!((lines[0], lines[11]), ("line 39", "line 50"));
}
