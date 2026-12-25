use super::*;

/// A list as both programs write it. Pest puts `P\` in front of the classes that it makes.
const LIST: &str = r##"<?xml version="1.0"?>
<testSuite xmlns="https://xml.phpunit.de/testSuite">
 <tests>
  <testClass name="Tests\Unit\CalcTest" file="/repo/tests/Unit/CalcTest.php">
   <testMethod id="Tests\Unit\CalcTest::test_adds" name="test_adds"/>
   <testMethod id="Tests\Unit\CalcTest::test_rows#one" name="test_rows"/>
   <testMethod id="Tests\Unit\CalcTest::test_rows#0" name="test_rows"/>
  </testClass>
  <testClass name="P\Tests\Unit\PestTest" file="TestCaseFactory.php(179) : eval()'d code">
   <testMethod id="P\Tests\Unit\PestTest::__pest_evaluable__a_group__&#x2192;_it_adds" name="__pest_evaluable_it_adds"/>
  </testClass>
  <testClass name="App\PHP\Tests\DeepTest" file="/repo/tests/DeepTest.php">
   <testMethod id="App\PHP\Tests\DeepTest::test_a" name="test_a"/>
  </testClass>
  <testClass name="P\Tests\Unit\PestTest" file="TestCaseFactory.php(179) : eval()'d code">
   <testMethod id="P\Tests\Unit\PestTest::__pest_evaluable_it_is_second" name="__pest_evaluable_it_is_second"/>
  </testClass>
  <testClass name="P\Tests\MVP\CartTest" file="TestCaseFactory.php(179) : eval()'d code">
   <testMethod id="P\Tests\MVP\CartTest::__pest_evaluable_it_sums" name="__pest_evaluable_it_sums"/>
  </testClass>
 </tests>
 <groups>
  <group name="default">
   <test id="Tests\Unit\CalcTest::test_adds"/>
  </group>
 </groups>
</testSuite>
"##;

const REPORT: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="CLI Arguments" tests="6" assertions="3" errors="1" failures="1" skipped="1" time="0.69">
    <testsuite name="Tests\Unit\CalcTest" file="Calc (Tests\Unit\Calc)" tests="3" assertions="3" errors="0" failures="1" skipped="0" time="0.01">
      <testcase name="Adds" file="Calc (Tests\Unit\Calc)::Adds" class="Tests\Unit\CalcTest" classname="Tests.Unit.CalcTest" assertions="1" time="0.01"/>
      <testsuite name="Rows" tests="2" assertions="2" errors="0" failures="1" skipped="0" time="0.01">
        <testcase name="Rows with data set &quot;one&quot;" class="Tests\Unit\CalcTest" assertions="1" time="0.01">
          <system-out>FAILED &lt;x&gt;
</system-out>
        </testcase>
        <testcase name="Rows with data set #0" class="Tests\Unit\CalcTest" assertions="1" time="0.01">
          <failure type="PHPUnit\Framework\ExpectationFailedException">Failed asserting that 1 is &lt;2&gt; ]]&gt;.
at tests/Unit/CalcTest.php:9</failure>
        </testcase>
      </testsuite>
    </testsuite>
    <testcase name="`a group` → it adds" class="Tests\Unit\PestTest" assertions="0" time="0.01">
      <skipped/>
    </testcase>
    <testcase name="it throws" class="Tests\Unit\PestTest" assertions="0" time="0.01">
      <error type="Error">Class "App\Nothing" not found</error>
      <failure type="Error">after that</failure>
    </testcase>
  </testsuite>
</testsuites>
"##;

fn case(class: &str, name: &str, problem: Option<&str>) -> Case {
    Case {
        class: class.to_owned(),
        name: name.to_owned(),
        problem: problem.map(str::to_owned),
        ..Case::default()
    }
}

fn numbers(classes: &[(&str, usize)]) -> BTreeMap<String, usize> {
    classes
        .iter()
        .map(|(class, number)| ((*class).to_owned(), *number))
        .collect()
}

/// Pest puts `P\` before the name of a class that it makes. Here that is part of the name.
#[test]
fn a_list_gives_the_number_of_cases_of_each_class_with_its_own_name() {
    assert_eq!(
        listed_classes(LIST.as_bytes()),
        Ok(numbers(&[
            ("Tests\\Unit\\CalcTest", 3),
            ("P\\Tests\\Unit\\PestTest", 2),
            ("App\\PHP\\Tests\\DeepTest", 1),
            ("P\\Tests\\MVP\\CartTest", 1),
        ]))
    );
}

#[test]
fn a_list_that_names_no_test_cannot_be_used() {
    let empty = "<testSuite><tests/><groups/></testSuite>";
    for (list, why) in [
        ("", "it is empty"),
        (empty, "it names no test"),
        (
            "<testSuite><tests><testClass name=\"A\"/></tests></testSuite>",
            "it names no test",
        ),
        ("<testSuite><tests>", "it ends inside of <tests>"),
        (
            "<testSuite><tests><phpt file=\"a\"/></tests></testSuite>",
            "unknown element <phpt>",
        ),
        (
            "<testSuite><tests><testMethod name=\"a\"/></tests></testSuite>",
            "a <testMethod> is not in a <testClass>",
        ),
        (
            "<testSuite><testMethod name=\"a\"/></testSuite>",
            "a <testMethod> is not in a <testClass>",
        ),
        (
            "<testMethod name=\"a\"/>",
            "a <testMethod> is not in a <testClass>",
        ),
        (
            "<testSuite><testClass><testMethod name=\"a\"/></testClass></testSuite>",
            "a <testClass> has no name",
        ),
        ("<testsuites/>", "unknown element <testsuites>"),
    ] {
        assert_eq!(listed_classes(list.as_bytes()), Err(why.to_owned()));
    }
}

#[test]
fn a_report_gives_every_case_and_why_it_did_not_pass() {
    let timed = |case: Case, thrown: Option<&str>| Case {
        thrown: thrown.map(str::to_owned),
        time: Some("0.01".to_owned()),
        ..case
    };
    assert_eq!(
        reported(REPORT.as_bytes()),
        Ok(vec![
            timed(case("Tests\\Unit\\CalcTest", "Adds", None), None),
            timed(
                case("Tests\\Unit\\CalcTest", "Rows with data set \"one\"", None),
                None
            ),
            timed(
                case(
                    "Tests\\Unit\\CalcTest",
                    "Rows with data set #0",
                    Some("failure")
                ),
                Some("PHPUnit\\Framework\\ExpectationFailedException")
            ),
            timed(
                case(
                    "Tests\\Unit\\PestTest",
                    "`a group` → it adds",
                    Some("skipped")
                ),
                None
            ),
            timed(
                case("Tests\\Unit\\PestTest", "it throws", Some("error")),
                Some("Error")
            ),
        ])
    );
    assert_eq!(reported(b"<testsuites/>"), Ok(Vec::new()));
}

#[test]
fn a_case_says_what_became_of_it_in_the_words_of_a_red_record() {
    let failed = Case {
        thrown: Some("PHPUnit\\Framework\\ExpectationFailedException".to_owned()),
        time: Some("0.0034".to_owned()),
        ..case("Tests\\Unit\\EmailTest", "it validates", Some("failure"))
    };
    assert_eq!(
        failed.to_json(),
        serde_json::json!({
            "class": "Tests\\Unit\\EmailTest",
            "name": "it validates",
            "status": "failed",
            "failure_class": "PHPUnit\\Framework\\ExpectationFailedException",
            "message": null,
            "duration_ms": 3,
        })
    );
    let status = |problem: Option<&str>| case("A", "a", problem).to_json()["status"].clone();
    assert_eq!(status(None), "passed");
    assert_eq!(status(Some("error")), "errored");
    assert_eq!(status(Some("skipped")), "skipped");
    assert_eq!(milliseconds("2"), Some(2_000));
    assert_eq!(milliseconds("0.5"), Some(500));
    for refused in ["", ".5", "1e3", "-1", "0.x"] {
        assert_eq!(milliseconds(refused), None, "{refused}");
    }
}

#[test]
fn a_report_that_is_not_understood_cannot_be_read() {
    for (report, why) in [
        ("", "it is empty"),
        ("<testsuites>", "it ends inside of <testsuites>"),
        (
            "<testsuites><testcase class=\"A\" name=\"a\"><warning/></testcase></testsuites>",
            "unknown element <warning>",
        ),
        (
            "<testsuites><testcase name=\"a\"/></testsuites>",
            "a <testcase> has no class",
        ),
        (
            "<testsuites><testcase class=\"A\"/></testsuites>",
            "a <testcase> has no name",
        ),
        (
            "<testsuites><testsuite><failure/></testsuite></testsuites>",
            "a <failure> is not in a <testcase>",
        ),
        (
            "<testsuites><testcase class=\"A\" name=\"a\"/><error/></testsuites>",
            "a <error> is not in a <testcase>",
        ),
        ("<skipped/>", "a <skipped> is not in a <testcase>"),
        ("<testSuite/>", "unknown element <testSuite>"),
    ] {
        assert_eq!(reported(report.as_bytes()), Err(why.to_owned()), "{report}");
    }
}

const COMMAND: &str = "vendor/bin/pest tests/Unit";

/// The finding about these cases, when the frozen base has 2 cases of `A` and 1 of `B`.
fn finding(stdout: &str, cases: &[Case]) -> Finding {
    confirm_cases(
        COMMAND,
        stdout,
        &Ok(cases.to_vec()),
        &numbers(&[("A", 2), ("B", 1)]),
    )
}

fn passed() -> Vec<Case> {
    vec![
        case("A", "one", None),
        case("B", "only", None),
        case("A", "two", None),
    ]
}

#[test]
fn a_run_that_reports_every_expected_test_as_passed_is_confirmed() {
    let stdout = "\n   PASS  A\n  ✓ one\n\n  Tests:    4 passed (4 assertions)\n";
    assert_eq!(finding(stdout, &passed()), Finding::Confirmed);
    assert_eq!(
        finding("OK (4 tests, 4 assertions)", &passed()),
        Finding::Confirmed
    );
}

/// As with `cargo test`: the exit code speaks for the tests that nobody protects.
#[test]
fn a_class_that_is_not_expected_does_not_count() {
    let mut cases = passed();
    cases.push(case("C", "skipped", Some("skipped")));
    cases.push(case("a", "other", Some("failure")));
    assert_eq!(finding("", &cases), Finding::Confirmed);
}

fn blocked(text: &str) -> Finding {
    Finding::Blocked(text.to_owned())
}

#[test]
fn a_report_that_cannot_be_read_fails_the_command() {
    assert_eq!(
        confirm_cases(
            COMMAND,
            "",
            &Err("it is empty".to_owned()),
            &numbers(&[("A", 2)])
        ),
        blocked(
            "report_unreadable: vendor/bin/pest tests/Unit exited 0, and its report cannot be read: it is empty"
        )
    );
}

#[test]
fn a_class_without_a_case_fails_the_command() {
    let mut cases = passed();
    cases.remove(1);
    assert_eq!(
        finding("", &cases),
        blocked(
            "test_classes_missing: vendor/bin/pest tests/Unit exited 0, and its report has no test of B"
        )
    );
    assert_eq!(
        finding("", &[case("C", "a", None)]),
        blocked(
            "test_classes_missing: vendor/bin/pest tests/Unit exited 0, and its report has no test of A, B"
        )
    );
}

#[test]
fn fewer_cases_than_listed_fail_the_command() {
    let cases = [case("A", "one", None), case("B", "only", None)];
    assert_eq!(
        finding("", &cases),
        blocked(
            "tests_missing: vendor/bin/pest tests/Unit exited 0, and its report has fewer tests than the frozen base: A (1 of 2)"
        )
    );
}

#[test]
fn a_case_that_did_not_pass_fails_the_command() {
    for problem in ["failure", "error", "skipped"] {
        let mut cases = passed();
        cases[2].problem = Some(problem.to_owned());
        assert_eq!(
            finding("", &cases),
            blocked(&format!(
                "tests_not_passed: vendor/bin/pest tests/Unit exited 0, and these protected tests did not pass: A: two ({problem})"
            ))
        );
    }
    let mut cases = passed();
    cases[0].problem = Some("skipped".to_owned());
    cases[1].problem = Some("failure".to_owned());
    assert_eq!(
        finding("", &cases),
        blocked(
            "tests_not_passed: vendor/bin/pest tests/Unit exited 0, and these protected tests did not pass: A: one (skipped), B: only (failure)"
        )
    );
}

/// Thousands of tests can fail at once, and a person and a model read this text.
#[test]
fn ten_cases_are_named_and_the_others_counted() {
    let skipped = |number: usize| -> Vec<Case> {
        (0..number)
            .map(|n| case("A", &format!("t{n}"), Some("skipped")))
            .collect()
    };
    let says = |number: usize| match confirm_cases(
        COMMAND,
        "",
        &Ok(skipped(number)),
        &numbers(&[("A", number)]),
    ) {
        Finding::Blocked(text) => text,
        other => panic!("{other:?}"),
    };
    let ten = says(10);
    assert!(ten.ends_with(", A: t8 (skipped), A: t9 (skipped)"), "{ten}");
    assert_eq!(says(11), format!("{ten} and 1 more"));
    assert_eq!(says(250), format!("{ten} and 240 more"));
}

/// Also a test that is not protected can make a command fail. A skipped test cannot.
#[test]
fn the_cases_that_made_a_command_fail_are_named() {
    let cases = [
        case("A", "one", Some("failure")),
        case("A", "two", Some("skipped")),
        case("A", "three", None),
        case("Other", "four", Some("error")),
    ];
    assert_eq!(failing(&cases), "A: one (failure), Other: four (error)");
    assert_eq!(failing(&cases[1..3]), "");
    let many: Vec<Case> = (0..12).map(|_| cases[0].clone()).collect();
    assert!(failing(&many).ends_with("A: one (failure) and 2 more"));
}

#[test]
fn a_long_list_of_names_is_cut() {
    let files = |number: usize| first_ten((1..=number).map(|file| format!("{file}.rs")));
    let ten = "1.rs, 2.rs, 3.rs, 4.rs, 5.rs, 6.rs, 7.rs, 8.rs, 9.rs, 10.rs";
    assert_eq!(files(0), "");
    assert_eq!(files(1), "1.rs");
    assert_eq!(files(10), ten);
    assert_eq!(files(11), format!("{ten} and 1 more"));
    assert_eq!(files(300), format!("{ten} and 290 more"));
}

/// A dataset can come from code that the candidate changed. Then more tests ran than anybody
/// wrote down, and a person has to look.
#[test]
fn more_cases_than_listed_need_a_review() {
    let mut cases = passed();
    cases.push(case("A", "three", None));
    assert_eq!(
        finding("", &cases),
        Finding::Review(
            "more_tests_than_listed: vendor/bin/pest tests/Unit exited 0, and its report has more tests than the frozen base: A (3 instead of 2)".to_owned()
        )
    );
}

/// The program can write what it likes into its report, and the code under test runs in it.
#[test]
fn an_output_that_says_failed_contradicts_the_report() {
    for stdout in [
        "\n   FAIL  Tests\\Unit\\CalcTest\n  ⨯ it adds\n",
        "  ─────\n   FAILED  Tests\\Unit\\CalcTest > it adds\n",
        "  Tests:    1 failed, 3 passed (4 assertions)\n",
        "  Tests:    1 deprecated, 12 failed, 1 skipped (4 assertions)\n",
        "\nFAILURES!\nTests: 8, Assertions: 4, Failures: 1.\n",
        "\nERRORS!\nTests: 8, Assertions: 4, Errors: 1.\n",
        "a\r\nFAILURES!\r\n",
    ] {
        assert_eq!(
            finding(stdout, &passed()),
            blocked(
                "output_says_failed: vendor/bin/pest tests/Unit exited 0, and its report has no failure, but its output says that a test failed"
            ),
            "{stdout}"
        );
    }
    for stdout in [
        "",
        "  Tests:    3 passed (4 assertions)\n",
        "  Tests:    1 skipped, 3 passed (4 assertions)\n",
        "  ✓ it says FAILED when a job failed\n",
        "FAIL  at the start of a line that a test printed\n",
        "   FAIL\n",
        "  FAILURES! are printed\n",
        "  Tests: none failed\n",
        "  Tests:    2 errors, 3 passed (4 assertions)\n",
        "  1 failed\n",
        "NO FAILURES!\n",
    ] {
        assert_eq!(finding(stdout, &passed()), Finding::Confirmed, "{stdout}");
    }
}

/// One text for each run: the reason that says the most.
#[test]
fn the_worst_reason_is_named() {
    let failed = "   FAILED  A > one\n";
    let name = |finding: Finding| match finding {
        Finding::Blocked(text) | Finding::Review(text) => {
            text.split(':').next().unwrap_or_default().to_owned()
        }
        other => format!("{other:?}"),
    };
    let skipped = |class| case(class, "x", Some("skipped"));
    let more = [
        case("A", "1", None),
        case("A", "2", None),
        case("A", "3", None),
    ];
    let with = |cases: &[Case]| [&more[..], cases].concat();
    assert_eq!(name(finding(failed, &with(&[]))), "test_classes_missing");
    assert_eq!(
        name(finding(failed, &[skipped("A"), skipped("B")])),
        "tests_missing"
    );
    assert_eq!(
        name(finding(failed, &with(&[skipped("B")]))),
        "tests_not_passed"
    );
    assert_eq!(
        name(finding(failed, &with(&[case("B", "1", None)]))),
        "output_says_failed"
    );
    assert_eq!(
        name(finding("", &with(&[case("B", "1", None)]))),
        "more_tests_than_listed"
    );
}
