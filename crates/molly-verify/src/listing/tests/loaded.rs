//! What a program says about the test classes that it has loaded, next to its list.

use std::path::Path;

use super::*;
use crate::testing::{PHP, Repository};

/// PHPUnit in small: it loads each file and lists the first class in it. A class has one case.
const PHPUNIT: &str = r#"
namespace PHPUnit\Framework {
    abstract class TestCase {}
}
namespace {
    $at = array_search('--list-tests-xml', $argv);
    $list = '<testSuite><tests>';
    foreach (array_slice($argv, $at + 2) as $file) {
        $before = get_declared_classes();
        require getcwd()."/$file";
        $classes = array_values(array_diff(get_declared_classes(), $before));
        if ($classes !== []) {
            $list .= "<testClass name=\"$classes[0]\"><testMethod name=\"a\"/></testClass>";
        }
    }
    file_put_contents($argv[$at + 1], "$list</tests></testSuite>");
}
"#;

const ONE: &str = "tests/OneTest.php";
const TWO: &str = "tests/TwoTest.php";
const HELPER: &str = "tests/Helper.php";

/// A class below the test case without a test. The program does not run it, and nobody misses it.
const NO_TEST: &str = "class HelpTest extends PHPUnit\\Framework\\TestCase {}\n";

/// A file with these test classes.
fn file(classes: &[&str]) -> String {
    let class = |name: &&str| {
        format!("class {name} extends PHPUnit\\Framework\\TestCase {{ function test_a() {{}} }}\n")
    };
    format!("<?php\n{}", classes.iter().map(class).collect::<String>())
}

fn repository(label: &str) -> Repository {
    let repository = Repository::new(
        label,
        &[
            (ONE, &file(&["OneTest"])),
            (TWO, &format!("{}{NO_TEST}", file(&["TwoTest", "MoreTest"]))),
            (HELPER, "<?php\nfunction helper() {}\n"),
        ],
    );
    repository.program("vendor/bin/phpunit", &format!("{PHP}{PHPUNIT}"));
    repository
}

/// The answer of PHPUnit about these files of the checkout `base`.
fn listing(base: &Path, scratch: &Path, files: &[&str]) -> Result<Listing, String> {
    listing_of(Php::PhpUnit, base, scratch, files)
}

/// The answer of `program` about these files of the checkout `base`.
fn listing_of(
    program: Php,
    base: &Path,
    scratch: &Path,
    files: &[&str],
) -> Result<Listing, String> {
    let word = match program {
        Php::Pest => "vendor/bin/pest",
        Php::PhpUnit => "vendor/bin/phpunit",
    };
    let command = VerificationCommand {
        cmd: vec![word.to_owned()],
        timeout_s: 60,
        kind: Kind::Test,
    };
    let files: Vec<String> = files.iter().map(|file| (*file).to_owned()).collect();
    let scrub = Scrubber::new(scratch, base);
    let contain = crate::contain::Containment::none();
    list_cases(base, scratch, &command, program, &files, &scrub, &contain)
}

/// What the answer about all files of the repository has to be.
fn expected() -> Listing {
    let set = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();
    Listing {
        numbers: BTreeMap::from([("OneTest".to_owned(), 1), ("TwoTest".to_owned(), 1)]),
        found: Ok(Found {
            files: set(&[ONE, TWO]),
            left_out: set(&["MoreTest in tests/TwoTest.php"]),
            classes: BTreeMap::from([
                ("OneTest".to_owned(), ONE.to_owned()),
                ("TwoTest".to_owned(), TWO.to_owned()),
            ]),
        }),
    }
}

#[test]
fn the_class_that_the_program_leaves_out_is_found_with_its_file() {
    let repository = repository("loaded-right");
    let listing = listing(
        &repository.path(),
        &repository.scratch(),
        &[ONE, TWO, HELPER],
    );
    assert_eq!(listing, Ok(expected()));
}

/// Pest puts `P\` before the name of a class that it makes, and leaves it out in its report. The
/// numbers have the names of the report, and the classes are compared with the names of the list.
#[test]
fn a_class_that_pest_makes_is_compared_with_the_name_in_the_list() {
    let repository = repository("loaded-pest");
    let pest = "tests/PestTest.php";
    let class = "class PestTest extends \\PHPUnit\\Framework\\TestCase { function test_a() {} }";
    repository.write(&[(pest, &format!("<?php\nnamespace P\\Tests;\n{class}\n"))]);
    repository.program("vendor/bin/pest", &format!("{PHP}{PHPUNIT}"));
    let set = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();
    let listing = listing_of(
        Php::Pest,
        &repository.path(),
        &repository.scratch(),
        &[ONE, pest],
    );
    assert_eq!(
        listing,
        Ok(Listing {
            numbers: BTreeMap::from([("OneTest".to_owned(), 1), ("Tests\\PestTest".to_owned(), 1)]),
            found: Ok(Found {
                files: set(&[ONE, pest]),
                left_out: set(&[]),
                classes: BTreeMap::from([
                    ("OneTest".to_owned(), ONE.to_owned()),
                    ("Tests\\PestTest".to_owned(), pest.to_owned()),
                ]),
            }),
        })
    );
}

/// PHP reads the setting like a line of an ini file, where these characters mean something.
#[test]
fn the_directory_of_the_verifier_can_have_any_name() {
    for name in [
        "a b;c",
        "a\"b'c",
        "a$b${HOME}",
        "a\\b#c=d",
        "a\\\\b\\\"c",
        "[ä]",
    ] {
        let repository = repository(&format!("loaded {name}"));
        let listing = listing(
            &repository.path(),
            &repository.scratch(),
            &[ONE, TWO, HELPER],
        );
        assert_eq!(listing, Ok(expected()), "{name}");
    }
}

/// Pest and PHPUnit read settings from the home directory. Those of this machine are not for a
/// task.
#[test]
fn the_program_does_not_see_the_home_of_this_machine() {
    let repository = repository("loaded-home");
    let says = "namespace { file_put_contents(dirname($argv[$at + 1]).'/says', getenv('HOME')); }";
    repository.program("vendor/bin/phpunit", &format!("{PHP}{PHPUNIT}{says}"));
    let listing = listing(&repository.path(), &repository.scratch(), &[ONE]);
    assert!(listing.is_ok(), "{listing:?}");
    let home = std::fs::read_to_string(repository.scratch().join("says")).expect("a home");
    assert_eq!(Path::new(&home), repository.scratch().join("home"));
}

/// PHP says the real path of a file, and the verifier knows it by the way that it came.
#[test]
fn a_file_is_known_by_its_real_path() {
    let repository = repository("loaded-link");
    let link = repository.scratch().join("link");
    std::os::unix::fs::symlink(repository.path(), &link).expect("a link");
    let (composed, parts) = ("tests/\u{e4}Test.php", "tests/a\u{308}Test.php");
    repository.write(&[(composed, &file(&["UmlautTest"]))]);
    let same = repository.path().join(parts).exists();

    let listing = listing(&link, &repository.scratch(), &[composed]).expect("a list");
    let files = |found: Result<Found, String>| found.map(|found| found.files);
    assert_eq!(
        files(listing.found),
        Ok([composed.to_owned()].into_iter().collect())
    );
    if same {
        let listing = super::loaded::listing(&link, &repository.scratch(), &[parts]);
        assert_eq!(
            files(listing.expect("a list").found),
            Ok([parts.to_owned()].into_iter().collect()),
            "this disk takes both ways to write the letter"
        );
    }
}

/// Each of these programs gives its list and spoils the answer about the classes.
#[test]
fn an_answer_about_the_classes_that_cannot_be_used_is_no_answer() {
    let repository = repository("loaded-spoiled");
    for (spoils, says) in [
        ("unlink($answer)", "it is empty"),
        ("file_put_contents($answer, '')", "it is empty"),
        (
            "file_put_contents($answer, substr(file_get_contents($answer), 0, -1))",
            "it cannot be read: EOF",
        ),
        (
            "file_put_contents($answer, 'Fatal error')",
            "it cannot be read: ",
        ),
        (
            "file_put_contents($answer, '[]')",
            "it does not say which file OneTest, TwoTest is in. Molly does not know this version of PHPUnit",
        ),
    ] {
        let end = format!(
            "namespace {{ register_shutdown_function(function () use ($argv, $at) {{ [$answer] = glob(dirname($argv[$at + 1]).'/*.json'); {spoils}; }}); }}"
        );
        repository.program("vendor/bin/phpunit", &format!("{PHP}{PHPUNIT}{end}"));
        let listing = listing(
            &repository.path(),
            &repository.scratch(),
            &[ONE, TWO, HELPER],
        )
        .expect("a list");
        assert_eq!(listing.numbers, expected().numbers, "{spoils}");
        let error = listing.found.expect_err(spoils);
        assert!(error.starts_with(says), "{spoils}: {error}");
    }
}

/// A file that the verifier cannot find by its real path keeps the text that PHP gave it, here
/// one relative to the checkout.
#[test]
fn a_file_that_cannot_be_found_keeps_its_text() {
    let repository = repository("loaded-relative");
    let end = "namespace { register_shutdown_function(function () use ($argv, $at) { [$answer] = glob(dirname($argv[$at + 1]).'/*.json'); $classes = json_decode(file_get_contents($answer), true); foreach ($classes as &$class) { $class['file'] = str_replace(getcwd().'/', '', $class['file']); } file_put_contents($answer, json_encode($classes)); }); }";
    repository.program("vendor/bin/phpunit", &format!("{PHP}{PHPUNIT}{end}"));
    let listing = listing(
        &repository.path(),
        &repository.scratch(),
        &[ONE, TWO, HELPER],
    );
    assert_eq!(listing, Ok(expected()));
}

/// PHP on the command line reads none of these files, and the setting of the verifier is
/// stronger than any of them.
#[test]
fn a_setting_in_the_repository_does_not_replace_the_script() {
    let repository = repository("loaded-ini");
    let other = repository.path().join("other.php");
    let ini = format!("auto_prepend_file=\"{}\"\n", other.display());
    repository.write(&[
        ("other.php", "<?php touch(__DIR__.'/started');\n"),
        ("php.ini", &ini),
        (".user.ini", &ini),
        ("vendor/bin/php.ini", &ini),
    ]);
    let listing = listing(
        &repository.path(),
        &repository.scratch(),
        &[ONE, TWO, HELPER],
    );
    assert_eq!(listing, Ok(expected()));
    assert!(!repository.path().join("started").exists());
}

/// The verifier starts the program with `php` and a setting. That is the same program only when
/// its first line is exactly the one that Composer writes, with nothing after `php`.
#[test]
fn a_program_that_php_cannot_start_is_named() {
    let repository = repository("loaded-shell");
    for first_line in [
        "#!/bin/sh",
        "#!/usr/bin/env -S php -n",
        "#!/usr/bin/env php -n",
        "#!/usr/bin/env php8.4",
        "<?php",
        "",
    ] {
        let program = format!("{first_line}\ntouch started\n");
        repository.program("vendor/bin/phpunit", &program);
        let blocker = listing(&repository.path(), &repository.scratch(), &[ONE])
            .expect_err("it is not started");
        let says = "tests_not_listed: command_unavailable: vendor/bin/phpunit tests/OneTest.php (its first line is not `#!/usr/bin/env php`). ";
        assert!(blocker.starts_with(says), "{first_line}: {blocker}");
        assert!(!repository.path().join("started").exists());
    }
}
