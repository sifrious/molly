//! Files with more than one test class, and files without a test.

use super::*;

const FIRST: &str = "<?php

namespace Tests\\{};

use App\\Calc;
use PHPUnit\\Framework\\TestCase;
";

/// A file in `tests/<directory>/` with these lines after the first ones. `TEST` in a line is a
/// test that the right code passes.
fn lines(directory: &str, lines: &str) -> String {
    let test = "public function test_adds(): void { $this->assertSame(5, Calc::add(2, 3)); }";
    FIRST.replace("{}", directory) + &lines.replace("TEST", test)
}

/// One test class in each file, next to something that looks like another one.
const FINE: [(&str, &str); 8] = [
    (
        "HelperBeforeTest",
        "class HelperBefore extends TestCase { public function adds(): void {} }
         class HelperBeforeTest extends TestCase { TEST }",
    ),
    (
        "HelperAfterTest",
        "class HelperAfterTest extends TestCase { TEST }
         class HelperAfter { public function test_nothing(): void {} }",
    ),
    (
        "AbstractTest",
        "abstract class Base extends TestCase { TEST }
         class AbstractTest extends Base {}",
    ),
    (
        "TraitTest",
        "trait Adds { TEST }
         class TraitTest extends TestCase { use Adds; }",
    ),
    (
        "EnumTest",
        "enum Suit { case Hearts; public function test_nothing(): void {} }
         class EnumTest extends TestCase { TEST }",
    ),
    (
        "InsideTest",
        "class InsideTest extends TestCase { public function test_inside(): void {
             $case = new class('a') extends TestCase { TEST };
             $this->assertNotNull($case); } }",
    ),
    (
        "TextTest",
        "class TextTest extends TestCase { public function test_text(): void {
             $this->assertNotEmpty(<<<'PHP'
             class OtherTest extends TestCase { TEST }
             PHP); } }",
    ),
    (
        "ChildTest",
        "class ChildTest extends \\Tests\\ParentTest {}",
    ),
];

/// Two test classes in each file: the class that only PHPUnit runs, and the one that only Pest
/// runs.
const DOUBLE: [(&str, &str, &str, &str); 4] = [
    (
        "TwoTest",
        "class TwoTest extends TestCase { TEST }
         class MoreTest extends TestCase { TEST }",
        "TwoTest",
        "MoreTest",
    ),
    // PHPUnit takes the first class whose name ends with the name of the file.
    (
        "EndTest",
        "class FrontEndTest extends TestCase { TEST }
         class EndTest extends TestCase { TEST }",
        "FrontEndTest",
        "EndTest",
    ),
    (
        "ParentAndChildTest",
        "class ParentAndChildTest extends TestCase { TEST }
         class Grown extends ParentAndChildTest {}",
        "ParentAndChildTest",
        "Grown",
    ),
    (
        "SpaceTest",
        "class SpaceTest extends TestCase { TEST }
         }
         namespace Tests\\Double\\Other {
         use App\\Calc; use PHPUnit\\Framework\\TestCase;
         class SpaceTest extends TestCase { TEST }",
        "SpaceTest",
        "Other\\SpaceTest",
    ),
];

/// Every test class that the program leaves out is named with its file. Classes that are no
/// test classes, or that other files have, are no question.
#[test]
fn a_test_class_that_the_program_leaves_out_needs_a_review() {
    if !super::has_php() {
        return;
    }
    let mut files = vec![
        (CALC.to_owned(), WRONG.to_owned()),
        ("tests/Pest.php".to_owned(), "<?php\n".to_owned()),
        (
            "tests/ParentTest.php".to_owned(),
            lines("{}", "class ParentTest extends TestCase { TEST }").replace("\\{}", ""),
        ),
    ];
    for (name, code) in FINE {
        files.push((format!("tests/Fine/{name}.php"), lines("Fine", code)));
    }
    for (name, code, _, _) in DOUBLE {
        let mut code = lines("Double", code);
        if name == "SpaceTest" {
            code = code.replacen("namespace Tests\\Double;", "namespace Tests\\Double {", 1) + " }";
        }
        files.push((format!("tests/Double/{name}.php"), code));
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (&**a, &**b)).collect();
    let project = Project::new("php-classes", &files);
    project.borrow_packages();
    let right = add(RIGHT_LINE);

    for program in ["vendor/bin/pest", "vendor/bin/phpunit"] {
        let fine = format!("{program} tests/Fine");
        confirmed(&project.verdict(&["tests/Fine/**"], &[(&fine, Kind::Test)], &right));

        let double = format!("{program} tests/Double");
        let double = [(double.as_str(), Kind::Test)];
        let verdict = project.verdict(&["tests/Double/**"], &double, &right);
        let mut left: Vec<String> = DOUBLE
            .iter()
            .map(|(name, _, phpunit, pest)| {
                let left = if program.ends_with("pest") {
                    phpunit
                } else {
                    pest
                };
                format!("Tests\\Double\\{left} in tests/Double/{name}.php")
            })
            .collect();
        left.sort();
        let says = format!(
            "required_tests_not_run: {} ({program} runs only one test class of a file)",
            left.join(", ")
        );
        assert_eq!(
            (verdict.outcome, verdict.blockers),
            (Outcome::ReviewRequired, vec![says])
        );

        let verdict = project.verdict(&["tests/Double/**"], &double, &add("return 0;"));
        assert_eq!(verdict.outcome, Outcome::Fail, "wrong code stays wrong");
    }
}

/// Pest makes one class of all `it()` in a file. A class next to them never runs, and in the
/// report it has the same name. Without `it()` the last class below `TestCase` counts, also
/// when it has no test.
#[test]
fn a_test_class_that_only_pest_leaves_out_needs_a_review() {
    if !super::has_php() {
        return;
    }
    let it = "it('adds', fn () => expect(\\App\\Calc::add(1, 1))->toBe(2));";
    let file = |code: &str| lines("Unit", &code.replace("IT", it));
    let project = Project::new(
        "php-it",
        &[
            (CALC, WRONG),
            ("tests/Pest.php", "<?php\n"),
            (
                "tests/Unit/SameTest.php",
                &file("IT\nclass SameTest extends TestCase { TEST }"),
            ),
            (
                "tests/Unit/BeforeTest.php",
                &file("class FirstTest extends TestCase { TEST }\nIT"),
            ),
            (
                "tests/Unit/HiddenTest.php",
                &file("class HiddenTest extends TestCase { TEST }\nclass Last extends TestCase {}"),
            ),
            (
                "tests/Unit/FineTest.php",
                &file("class Helper { public function test_a() {} }\nIT"),
            ),
        ],
    );
    project.borrow_packages();
    let verdict = project.verdict(&[UNIT], &[PEST], &add(RIGHT_LINE));
    assert_eq!(
        (verdict.outcome, verdict.blockers),
        (
            Outcome::ReviewRequired,
            vec!["required_tests_not_run: Tests\\Unit\\FirstTest in tests/Unit/BeforeTest.php, Tests\\Unit\\HiddenTest in tests/Unit/HiddenTest.php, Tests\\Unit\\SameTest in tests/Unit/SameTest.php (vendor/bin/pest runs only one test class of a file)".to_owned()]
        )
    );
}

/// An entry says that its tests have to run. Pest takes a file without a test and says nothing.
#[test]
fn an_entry_without_a_test_needs_a_review() {
    if !super::has_php() {
        return;
    }
    let project = Project::new(
        "php-entries",
        &[
            (CALC, WRONG),
            ("tests/Pest.php", "<?php\n"),
            (
                "tests/Datasets/Rows.php",
                "<?php\n\ndataset('rows', [1, 2]);\n",
            ),
            ("tests/Unit/AddTest.php", PEST_TEST),
            ("tests/Unit/CalcTest.php", CLASS_TEST),
            (
                "tests/Unit/EmptyTest.php",
                &lines(
                    "Unit",
                    "class EmptyTest extends TestCase { public function adds(): void {} }",
                ),
            ),
            // Pest gives both files the class `P\\Tests\\Unit\\sameTest`.
            ("tests/Unit/sa-meTest.php", PEST_TEST),
            ("tests/Unit/sameTest.php", PEST_TEST),
        ],
    );
    project.borrow_packages();
    let right = add(RIGHT_LINE);
    let all = [("vendor/bin/pest tests", Kind::Test)];
    let about =
        |required: &[&str]| project.verdict_about(&["tests/**"], Some(required), &all, &right);

    // A pattern can select helpers and the file that Pest mixes up. The verdict says which files
    // had a test.
    let verdict = about(&["tests/**"]);
    confirmed(&verdict);
    assert_eq!(
        verdict.checks.last().expect("a check")["detail"]["files"],
        serde_json::json!([
            "tests/Unit/AddTest.php",
            "tests/Unit/CalcTest.php",
            "tests/Unit/sa-meTest.php",
        ])
    );
    confirmed(&about(&[UNIT, CLASS]));
    for entry in [
        "tests/Pest.php",
        "tests/Datasets/**",
        "tests/Unit/EmptyTest.php",
        "tests/Unit/sameTest.php",
    ] {
        let verdict = about(&[UNIT, entry]);
        let says = format!("required_tests_not_run: {entry} (no command reported a test in it)");
        assert_eq!(
            (verdict.outcome, verdict.blockers),
            (Outcome::ReviewRequired, vec![says])
        );
    }
}

/// Pest keeps the file of its tests in a property of the class. Here it has another name. A
/// verifier that does not find the file knows nothing about the files of the task, and it says
/// whose fault that is.
#[test]
fn a_version_of_pest_that_molly_does_not_know_needs_a_review() {
    if !super::has_php() {
        return;
    }
    let project = project("php-unknown");
    let vendor = project.repo().join("vendor");
    let mut changed = String::new();
    for class in [
        "Concerns/Testable",
        "Factories/TestCaseFactory",
        "Factories/TestCaseMethodFactory",
        "PendingCalls/TestCall",
        "TestSuite",
    ] {
        let file = format!("pestphp/pest/src/{class}.php");
        let code = std::fs::read_to_string(vendor.join(&file)).expect("the code of Pest");
        assert!(code.contains("$__filename"), "{class}");
        write(&vendor, &[(&file, &code.replace("$__filename", "$__file"))]);
        let class = class.replace('/', "\\");
        changed += &format!("$loader->addClassMap(['Pest\\{class}' => __DIR__.'/{file}']);\n");
    }
    let autoload = std::fs::read_to_string(vendor.join("autoload.php")).expect("the autoloader");
    let autoload = autoload.replace("return $loader;", &format!("{changed}return $loader;"));
    write(&vendor, &[("autoload.php", &autoload)]);
    let verdict = project.verdict_about(&[UNIT], Some(&[UNIT]), &[PEST], &add(RIGHT_LINE));
    assert_eq!(
        (verdict.outcome, verdict.blockers),
        (
            Outcome::ReviewRequired,
            vec!["test_classes_unknown: vendor/bin/pest did not say which test classes it has loaded: it does not say which file P\\Tests\\Unit\\AddTest is in. Molly does not know this version of Pest".to_owned()]
        )
    );
}
