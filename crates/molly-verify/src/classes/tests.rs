use super::*;

const ONE: &str = "tests/Unit/OneTest.php";
const TWO: &str = "tests/Unit/TwoTest.php";
const HELPER: &str = "tests/TestCase.php";

fn files() -> Vec<String> {
    [ONE, TWO, HELPER].map(str::to_owned).to_vec()
}

fn numbers(classes: &[(&str, usize)]) -> BTreeMap<String, usize> {
    classes
        .iter()
        .map(|(class, number)| ((*class).to_owned(), *number))
        .collect()
}

/// What `compare` says, without the file of each class, which only one test looks at.
fn compared(
    listed: &BTreeMap<String, usize>,
    loaded: &[Loaded],
    files: &[String],
    program: Php,
) -> Result<Found, String> {
    compare(listed, loaded, files, program).map(|found| Found {
        classes: BTreeMap::new(),
        ..found
    })
}

/// A list in which each of these classes has one case.
fn list(classes: &[&str]) -> BTreeMap<String, usize> {
    classes
        .iter()
        .map(|class| ((*class).to_owned(), 1))
        .collect()
}

/// Classes with a test.
fn loaded(classes: &[(&str, &str)]) -> Vec<Loaded> {
    classes
        .iter()
        .map(|(class, file)| Loaded {
            class: (*class).to_owned(),
            file: (*file).to_owned(),
            tests: true,
        })
        .collect()
}

fn found(files: &[&str], left_out: &[&str]) -> Result<Found, String> {
    let set = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();
    Ok(Found {
        files: set(files),
        left_out: set(left_out),
        classes: BTreeMap::new(),
    })
}

#[test]
fn one_test_class_in_each_file_leaves_nothing_out() {
    let classes = [
        ("Tests\\Unit\\OneTest", ONE),
        ("P\\Tests\\Unit\\TwoTest", TWO),
    ];
    assert_eq!(
        compared(
            &list(&classes.map(|(class, _)| class)),
            &loaded(&classes),
            &files(),
            Php::Pest
        ),
        found(&[ONE, TWO], &[]),
        "the helper has no class in the list, and that is all"
    );
}

#[test]
fn a_test_class_that_is_not_in_the_list_is_left_out() {
    let loaded = loaded(&[
        ("Tests\\Unit\\OneTest", ONE),
        ("Tests\\Unit\\ThirdTest", TWO),
        ("Tests\\Unit\\TwoTest", TWO),
        ("Tests\\Unit\\MoreTest", TWO),
    ]);
    let listed = list(&["Tests\\Unit\\OneTest", "Tests\\Unit\\TwoTest"]);
    assert_eq!(
        compared(&listed, &loaded, &files(), Php::PhpUnit),
        found(
            &[ONE, TWO],
            &[
                "Tests\\Unit\\MoreTest in tests/Unit/TwoTest.php",
                "Tests\\Unit\\ThirdTest in tests/Unit/TwoTest.php",
            ]
        )
    );
}

/// Pest makes a class for the tests with `it()`. In its report that class and the one that a
/// person wrote have the same name, and in its list they have not.
#[test]
fn a_class_that_differs_only_by_the_mark_of_pest_is_left_out_too() {
    let loaded = loaded(&[
        ("Tests\\Unit\\TwoTest", TWO),
        ("P\\Tests\\Unit\\TwoTest", TWO),
    ]);
    assert_eq!(
        compared(
            &list(&["P\\Tests\\Unit\\TwoTest"]),
            &loaded,
            &files(),
            Php::Pest
        ),
        found(&[TWO], &["Tests\\Unit\\TwoTest in tests/Unit/TwoTest.php"])
    );
}

/// The parent of a test can be in a file that nobody asked about.
#[test]
fn a_class_without_tests_or_of_another_file_is_not_left_out() {
    let mut loaded = loaded(&[
        ("Tests\\Unit\\OneTest", ONE),
        ("Tests\\Parent", "/base/tests/Parent.php"),
        ("Tests\\TestCase", HELPER),
    ]);
    loaded[2].tests = false;
    assert_eq!(
        compared(
            &list(&["Tests\\Unit\\OneTest"]),
            &loaded,
            &files(),
            Php::Pest
        ),
        found(&[ONE], &[])
    );
}

/// The program decides what a test is. So its list counts also when the class seems to have none.
#[test]
fn a_class_in_the_list_is_in_its_file_whatever_else_is_known() {
    let mut loaded = loaded(&[("Tests\\Unit\\OneTest", ONE)]);
    loaded[0].tests = false;
    assert_eq!(
        compared(
            &list(&["Tests\\Unit\\OneTest"]),
            &loaded,
            &files(),
            Php::PhpUnit
        ),
        found(&[ONE], &[])
    );
}

/// Pest keeps the file in a property of the class. Without it the file is the one of Pest that
/// made the class, and every answer about the files of the task would be a guess.
#[test]
fn a_class_in_the_list_without_a_known_file_stops_the_comparison() {
    let made = "/base/vendor/pestphp/pest/src/Factories/TestCaseFactory.php(179) : eval()'d code";
    let loaded = loaded(&[
        ("P\\Tests\\Unit\\OneTest", made),
        ("Tests\\Unit\\TwoTest", TWO),
        ("Tests\\Unit\\MoreTest", TWO),
    ]);
    let listed = ["P\\Tests\\Unit\\OneTest", "Tests\\Unit\\MoreTest"];
    assert_eq!(
        compared(&list(&listed), &loaded, &files(), Php::Pest),
        Err("it does not say which file P\\Tests\\Unit\\OneTest is in. Molly does not know this version of Pest".to_owned())
    );
    assert_eq!(
        compared(&list(&listed), &[], &files(), Php::PhpUnit),
        Err("it does not say which file P\\Tests\\Unit\\OneTest, Tests\\Unit\\MoreTest is in. Molly does not know this version of PHPUnit".to_owned())
    );
    let many: Vec<String> = (10..23).map(|number| format!("C{number}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let error = compared(&list(&many), &[], &files(), Php::Pest).expect_err("no file is known");
    assert!(error.contains("C18, C19 and 3 more is in"), "{error}");
}

/// Two classes without a name have the same name in the list. The file says which one it is.
#[test]
fn a_class_is_known_when_one_of_its_name_is_in_a_file_of_the_task() {
    let name = "PHPUnit\\Framework\\TestCase@anonymous";
    let loaded = loaded(&[
        (name, "/base/src/Fake.php"),
        (name, ONE),
        ("Tests\\Unit\\OneTest", ONE),
    ]);
    assert_eq!(
        compared(&list(&[name]), &loaded, &files(), Php::Pest),
        found(&[ONE], &["Tests\\Unit\\OneTest in tests/Unit/OneTest.php"])
    );
}

/// Pest leaves out everything up to the first `P\` when it writes a class into its report, also
/// in a name such as `App\PHP\Tests`. PHPUnit leaves out nothing.
#[test]
fn the_numbers_have_the_names_of_the_report() {
    let listed = numbers(&[
        ("App\\PHP\\Tests\\DeepTest", 1),
        ("P\\Tests\\MVP\\CartTest", 4),
        ("P\\Tests\\Unit\\OneTest", 2),
        ("Tests\\Unit\\OneTest", 3),
    ]);
    assert_eq!(
        report_numbers(&listed, Php::Pest),
        numbers(&[
            ("Tests\\DeepTest", 1),
            ("Tests\\MVP\\CartTest", 4),
            ("Tests\\Unit\\OneTest", 5),
        ])
    );
    assert_eq!(report_numbers(&listed, Php::PhpUnit), listed);
}

#[test]
fn the_answer_of_a_program_is_read() {
    let answer = r#"[{"class": "P\\Tests\\Unit\\OneTest", "file": "/base/tests/Unit/OneTest.php", "tests": true}]"#;
    let expected = loaded(&[("P\\Tests\\Unit\\OneTest", "/base/tests/Unit/OneTest.php")]);
    assert_eq!(read(answer.as_bytes()), Ok(expected));
    assert_eq!(read(b"[]"), Ok(Vec::new()), "it has loaded no test class");
}

#[test]
fn an_answer_that_is_missing_cut_or_something_else_is_refused() {
    assert_eq!(read(b""), Err("it is empty".to_owned()));
    for answer in [
        r#"[{"class": "A", "file": "a.php", "tests": true}"#,
        r#"[{"class": "A", "file": "a.php"}]"#,
        r#"[{"class": "A", "file": null, "tests": true}]"#,
        r#"{"A": "a.php"}"#,
        "Fatal error",
        "null",
        " ",
    ] {
        let error = read(answer.as_bytes()).expect_err(answer);
        assert!(
            error.starts_with("it cannot be read: "),
            "{answer}: {error}"
        );
        assert_ne!(error, "it cannot be read: ", "{answer}");
    }
}

/// A person has to look when a program leaves a class out, and when nobody knows whether it does.
#[test]
fn a_question_names_the_program_and_what_it_leaves_out() {
    let pest = "vendor/bin/pest";
    assert_eq!(question(pest, &found(&[], &[])), None);
    assert_eq!(question(pest, &found(&[ONE, TWO], &[])), None);

    assert_eq!(
        question(pest, &found(&[ONE], &["A in a.php"])).as_deref(),
        Some(
            "required_tests_not_run: A in a.php (vendor/bin/pest runs only one test class of a file)"
        )
    );
    let two = found(&[ONE], &["B in b.php", "A in a.php"]);
    assert_eq!(
        question("vendor/bin/phpunit", &two).as_deref(),
        Some(
            "required_tests_not_run: A in a.php, B in b.php (vendor/bin/phpunit runs only one test class of a file)"
        )
    );
    assert_eq!(
        question(pest, &Err("it is empty".to_owned())).as_deref(),
        Some(
            "test_classes_unknown: vendor/bin/pest did not say which test classes it has loaded: it is empty"
        )
    );
}

#[test]
fn a_question_stays_short() {
    let classes: Vec<String> = (10..22).map(|n| format!("C{n} in c.php")).collect();
    let classes: Vec<&str> = classes.iter().map(String::as_str).collect();
    let question = question("vendor/bin/pest", &found(&[], &classes)).expect("a question");
    assert!(question.contains("C10 in c.php"), "{question}");
    assert!(
        question.contains("C19 in c.php and 2 more (vendor/bin/pest runs"),
        "{question}"
    );
}

#[test]
fn the_file_of_each_listed_class_is_kept_by_the_name_in_the_report() {
    let classes = [
        ("Tests\\Unit\\OneTest", ONE),
        ("P\\Tests\\Unit\\TwoTest", TWO),
    ];
    let found = compare(
        &list(&classes.map(|(class, _)| class)),
        &loaded(&classes),
        &files(),
        Php::Pest,
    )
    .expect("every file is known");
    assert_eq!(
        found.classes,
        BTreeMap::from([
            ("Tests\\Unit\\OneTest".to_owned(), ONE.to_owned()),
            ("Tests\\Unit\\TwoTest".to_owned(), TWO.to_owned()),
        ])
    );
}
