//! The script that tells which test classes a program has loaded. The programs here are small
//! ones in PHP. Those of a project are in `tests/php_projects.rs`.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

use crate::testing::{PHP, Repository};

const SCRIPT: &str = include_str!("../classes.php");

/// What the script writes when `program` runs with it, and the output of the program. The
/// script is `loaded.php`, and it writes into `loaded.php.json`.
fn answer(label: &str, program: &str) -> (Option<Value>, Output, String) {
    let repository = Repository::new(label, &[("README.md", "")]);
    repository.program("program.php", &format!("{PHP}{program}"));
    repository.write(&[("loaded.php", SCRIPT)]);
    let at = |file: &str| repository.path().join(file);
    let output = Command::new("php")
        .arg("-d")
        .arg(format!("auto_prepend_file={}", at("loaded.php").display()))
        .arg(at("program.php"))
        .output()
        .expect("php");
    let written = std::fs::read(at("loaded.php.json")).ok();
    let answer = written.map(|bytes| serde_json::from_slice(&bytes).expect("JSON"));
    (answer, output, real(&at("program.php")))
}

fn real(path: &Path) -> String {
    let path = path.canonicalize().expect("a file");
    path.to_string_lossy().into_owned()
}

/// A program that has PHPUnit's `TestCase`, and this code after it.
fn with_test_case(code: &str) -> String {
    format!("namespace PHPUnit\\Framework {{ abstract class TestCase {{}} }}\n{code}")
}

/// An alias is another name for a class that is told already.
#[test]
fn each_class_below_the_test_case_is_told_with_its_file_and_whether_it_has_a_test() {
    let (answer, output, file) = answer(
        "script-classes",
        &with_test_case(
            r"namespace App\Tests {
                use PHPUnit\Framework\Attributes\Test;
                use PHPUnit\Framework\TestCase;
                class NameTest extends TestCase { public function test_adds() {} }
                class AttributeTest extends TestCase { #[Test] public function adds() {} }
                abstract class Base extends TestCase { public function testInherited() {} }
                class ChildTest extends Base {}
                class HelperCase extends TestCase {
                    public function adds() {}
                    public function latest_one() {}
                    protected function test_hidden() {}
                    private function testHidden() {}
                }
                class Helper { public function test_nothing() {} }
                trait Adds { public function test_trait() {} }
                class TraitTest extends TestCase { use Adds; }
                enum Suit { case Hearts; public function test_enum() {} }
                class_alias(NameTest::class, 'App\Tests\OldTest');
            }",
        ),
    );
    let class = |name: &str, tests: bool| json!({"class": format!("App\\Tests\\{name}"), "file": file, "tests": tests});
    let mut answer = answer.expect("an answer");
    let classes = answer.as_array_mut().expect("a list");
    classes.sort_by_key(|class| class["class"].to_string());
    classes.dedup();
    assert_eq!(
        classes,
        &[
            class("AttributeTest", true),
            class("ChildTest", true),
            class("HelperCase", false),
            class("NameTest", true),
            class("TraitTest", true),
        ]
    );
    assert!(output.status.success());
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

/// PHP writes a zero byte and the place into the name of a class without one. The list has only
/// the beginning.
#[test]
fn a_class_without_a_name_is_told_as_the_list_has_it() {
    let (answer, _, file) = answer(
        "script-anonymous",
        &with_test_case(
            "namespace { $case = new class extends PHPUnit\\Framework\\TestCase { public function test_a() {} }; }",
        ),
    );
    let name = "PHPUnit\\Framework\\TestCase@anonymous";
    assert_eq!(
        answer,
        Some(json!([{"class": name, "file": file, "tests": true}]))
    );
}

/// Pest makes a class with `eval` and keeps the file of the tests in it. Without that the file
/// is the one with the `eval`, and it is told as it is.
#[test]
fn the_file_of_a_class_that_pest_makes_is_the_one_that_the_class_keeps() {
    let (answer, _, file) = answer(
        "script-made",
        &with_test_case(
            r#"namespace {
                eval('namespace P\Tests; class ATest extends \PHPUnit\Framework\TestCase { public static $__filename = "/base/tests/ATest.php"; public function __pest_evaluable_it_adds() {} }');
                eval('namespace P\Tests; class BTest extends \PHPUnit\Framework\TestCase {}');
            }"#,
        ),
    );
    let answer = answer.expect("an answer");
    assert_eq!(
        answer[0],
        json!({"class": "P\\Tests\\ATest", "file": "/base/tests/ATest.php", "tests": false})
    );
    assert_eq!(answer[1]["class"], "P\\Tests\\BTest");
    let made = answer[1]["file"].as_str().expect("a file");
    assert!(
        made.starts_with(&file) && made.ends_with("eval()'d code"),
        "{made}"
    );
}

/// Both programs end with `exit`, and one of them can end before it has loaded a test.
#[test]
fn the_end_of_the_program_stays_as_it_is() {
    let code = "namespace { echo 'out'; fwrite(STDERR, 'err'); exit(3); }";
    let (told, output, _) = answer("script-exit", &with_test_case(code));
    assert_eq!(told, Some(json!([])));
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(
        (&output.stdout[..], &output.stderr[..]),
        (&b"out"[..], &b"err"[..])
    );

    let (told, output, _) = answer("script-none", "class Alone { public function test_a() {} }");
    assert_eq!(told, Some(json!([])), "there is no TestCase at all");
    assert!(output.status.success() && output.stderr.is_empty());
}
