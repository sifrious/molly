use super::*;
use crate::Kind;
use crate::checkout::Checkout;
use crate::testing::Repository;

fn scrub() -> Scrubber {
    Scrubber::new(Path::new("/scratch"), Path::new("/scratch/workspace"))
}

fn output(code: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        record: json!({"exit_code": code}),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
        times: None,
    }
}

fn declared_in(files: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    files
        .iter()
        .map(|(file, tests)| {
            let tests = tests.iter().map(|test| (*test).to_owned()).collect();
            ((*file).to_owned(), tests)
        })
        .collect()
}

/// A plan with these tests in `calc/a_test.go` of the package `m/calc`.
fn plan_of(tests: &[&str]) -> Plan {
    let list = r#"{"Dir":"/w/calc","ImportPath":"m/calc","TestGoFiles":["a_test.go"]}"#;
    plan(
        &output(0, list, ""),
        Path::new("/w"),
        &declared_in(&[("calc/a_test.go", tests)]),
        &scrub(),
    )
}

/// The problem of each case that these events give for `tests`. An event is an action and a test.
fn problems(tests: &[&str], lines: &[(&str, &str, &str)]) -> Vec<Option<String>> {
    let text: String = lines
        .iter()
        .map(|(action, test, output)| {
            let event =
                json!({"Action": action, "Package": "m/calc", "Test": test, "Output": output});
            format!("{event}\n")
        })
        .collect();
    let events = events(text.as_bytes()).expect("events");
    let (cases, shown) = cases(&plan_of(tests), &events, &scrub());
    assert_eq!(cases.len(), shown.len());
    cases.into_iter().map(|case| case.problem).collect()
}

fn problem(lines: &[(&str, &str, &str)]) -> Option<String> {
    problems(&["TestA"], lines).remove(0)
}

#[test]
fn the_tests_of_a_file_are_those_that_go_runs() {
    let source = r#"package calc

import "testing"

// func TestInAComment(t *testing.T) {}
/*
func TestInABlock(t *testing.T) {}
*/
const text = `
func TestInAText(t *testing.T) {}
`
const quoted = "\"func TestQuoted(" + `"`
const letter = '\''

func TestMain(m *testing.M) { m.Run() }
func TestAdds(t *testing.T) {
	inner := func() {}
	inner()
	t.Run("func TestInner(", func(t *testing.T) {})
}
func /* why */ Test(t *testing.T) {}
func Test_under(t *testing.T) {}
func TestÄ(t *testing.T) {}
func Testify(t *testing.T) {}
func helper(t *testing.T) {}
func (s suite) TestMethod(t *testing.T) {}
func FuzzAdds(f *testing.F) {}
func BenchmarkAdds(b *testing.B) {}
var f = func(t *testing.T) {}
"#;
    assert_eq!(
        test_names(source),
        ["TestAdds", "Test", "Test_under", "TestÄ", "FuzzAdds"]
    );
}

#[test]
fn an_example_runs_only_when_its_last_comment_is_its_output() {
    let source = "package calc\n\
        func ExampleA() {\n\tprintln()\n\t// Output: 1\n}\n\
        func ExampleB() {\n\t// unordered output:\n\t// 1\n}\n\
        func ExampleC() {\n\t// Output: 1\n\n\t// And more.\n}\n\
        func ExampleD() {\n\t// It says:\n\t// Output: 1\n}\n\
        func ExampleE() {}\n\
        func ExampleF() {\n\t// Why.\n\tprintln()\n\t// Output: 1\n}\n\
        // Output: 1\n";
    assert_eq!(test_names(source), ["ExampleA", "ExampleB", "ExampleF"]);
}

/// The end of the file can come anywhere.
#[test]
fn a_text_without_an_end_is_read_to_the_end() {
    for source in [
        "",
        "/",
        "/*",
        "/* a",
        "\"",
        "\"\\",
        "`",
        "'",
        "func",
        "func Test",
        "}",
        "//",
        "ä",
        "func ExampleA() { // Output:",
    ] {
        let _ = test_names(source);
    }
}

#[test]
fn a_test_file_is_one_that_go_looks_at() {
    for path in ["a_test.go", "calc/a_test.go", "tests/x/a_test.go"] {
        assert!(is_test_file(path), "{path}");
    }
    for path in [
        "a.go",
        "test.go",
        "a_test.go.txt",
        "calc/testdata/a_test.go",
        "vendor/m/a_test.go",
        "_old/a_test.go",
        ".old/a_test.go",
        "_a_test.go",
    ] {
        assert!(!is_test_file(path), "{path}");
    }
}

#[test]
fn a_test_counts_only_when_go_reports_it_as_passed() {
    let run = ("run", "TestA", "");
    let pass = ("pass", "TestA", "");
    assert_eq!(problem(&[run, pass]), None);
    for (lines, expected) in [
        (vec![], "not reported"),
        (vec![run], "not reported"),
        (vec![run, ("pass", "TestAB", "")], "not reported"),
        (vec![run, ("pass", "TestA/one", "")], "not reported"),
        (vec![run, ("skip", "TestA", "")], "skipped"),
        (
            vec![run, ("skip", "TestA/one", ""), pass],
            "skipped TestA/one",
        ),
        (vec![run, ("fail", "TestA", "")], "failure"),
        (vec![run, pass, ("fail", "TestA", "")], "failure"),
        (vec![run, pass, run, pass], "reported 2 times instead of 1"),
    ] {
        assert_eq!(problem(&lines).as_deref(), Some(expected), "{lines:?}");
    }
}

/// A package and its external tests can both have a `TestA`. Go reports it twice then.
#[test]
fn a_name_that_two_files_declare_has_to_pass_twice() {
    let list =
        r#"{"Dir":"/w","ImportPath":"m","TestGoFiles":["a_test.go"],"XTestGoFiles":["b_test.go"]}"#;
    let declared = declared_in(&[("a_test.go", &["TestA"]), ("b_test.go", &["TestA"])]);
    let plan = plan(&output(0, list, ""), Path::new("/w"), &declared, &scrub());
    let pass = "{\"Action\":\"pass\",\"Package\":\"m\",\"Test\":\"TestA\"}\n";
    for (number, expected) in [(1, false), (2, true), (3, false)] {
        let events = events(pass.repeat(number).as_bytes()).expect("events");
        let (cases, _) = cases(&plan, &events, &scrub());
        assert_eq!(
            cases.iter().all(|case| case.problem.is_none()),
            expected,
            "{number}"
        );
    }
}

/// A failure is one of the sandbox only when every innermost failure says so.
#[test]
fn a_denied_connection_is_told_from_a_failed_test() {
    let denied = "dial tcp 127.0.0.1:5432: connect: operation not permitted\n";
    let port = "listen tcp 127.0.0.1:0: bind: operation not permitted\n";
    for (lines, expected) in [
        (
            vec![("output", "TestA", denied), ("fail", "TestA", "")],
            "error",
        ),
        (
            vec![("output", "TestA", port), ("fail", "TestA", "")],
            "error",
        ),
        (
            vec![
                ("output", "TestA/one", denied),
                ("fail", "TestA/one", ""),
                ("fail", "TestA", ""),
            ],
            "error",
        ),
        (
            vec![
                ("output", "TestA/one", denied),
                ("fail", "TestA/one", ""),
                ("output", "TestA/two", "got 1, want 2\n"),
                ("fail", "TestA/two", ""),
                ("fail", "TestA", ""),
            ],
            "failure",
        ),
        (
            vec![
                ("output", "TestA", "open /x: operation not permitted\n"),
                ("fail", "TestA", ""),
            ],
            "failure",
        ),
    ] {
        assert_eq!(problem(&lines).as_deref(), Some(expected), "{lines:?}");
    }
}

#[test]
fn a_test_that_nobody_asked_for_is_named_only_when_it_fails() {
    let lines = [
        ("pass", "TestA", ""),
        ("fail", "TestB/one", ""),
        ("fail", "TestB", ""),
        ("pass", "TestC", ""),
    ];
    assert_eq!(
        problems(&["TestA"], &lines),
        [None, Some("failure".to_owned())]
    );
}

#[test]
fn a_line_that_is_no_event_makes_the_report_unreadable() {
    let error = events(b"{\"Action\":\"start\"}\n\nok  \tm\t0.1s\n").expect_err("no event");
    assert!(error.starts_with("line 3 of go test -json: "), "{error}");
}

/// A package that ended once and passed is the only one that counts.
#[test]
fn a_package_has_to_pass_once() {
    let plan = plan_of(&["TestA"]);
    for (actions, confirmed) in [
        (&["pass"][..], true),
        (&["start", "output", "pass"], true),
        (&[], false),
        (&["fail"], false),
        (&["skip"], false),
        (&["pass", "pass"], false),
    ] {
        let text: String = actions
            .iter()
            .map(|action| format!("{{\"Action\":\"{action}\",\"Package\":\"m/calc\"}}\n"))
            .collect();
        let events = events(text.as_bytes()).expect("events");
        assert_eq!(
            unconfirmed_packages(&plan, &events).is_empty(),
            confirmed,
            "{actions:?}"
        );
    }
}

#[test]
fn the_plan_has_the_files_of_the_named_packages_alone() {
    let list = concat!(
        r#"{"Dir":"/w/calc","ImportPath":"m/calc","TestGoFiles":["a_test.go","helper_test.go"],"XTestGoFiles":["b_test.go"],"IgnoredGoFiles":["a_plan9_test.go"]}"#,
        r#"{"Dir":"/w/calc","ImportPath":"m/calc [m/calc.test]","ForTest":"m/calc","TestGoFiles":["a_test.go"]}"#,
        r#"{"Dir":"/w/calc","ImportPath":"m/calc.test"}"#,
        r#"{"Dir":"/w/other","ImportPath":"m/other","DepOnly":true,"TestGoFiles":["c_test.go"]}"#,
        r#"{"Dir":"/goroot/src/fmt","ImportPath":"fmt","TestGoFiles":["d_test.go"]}"#,
    );
    let declared = declared_in(&[
        ("calc/a_test.go", &["TestA"]),
        ("calc/a_plan9_test.go", &["TestPlan9"]),
        ("calc/b_test.go", &["TestB", "TestC"]),
        ("calc/helper_test.go", &[]),
        ("other/c_test.go", &["TestD"]),
    ]);
    let plan = plan(&output(0, list, ""), Path::new("/w"), &declared, &scrub());
    let numbers: Vec<(&str, usize)> = plan
        .numbers
        .iter()
        .map(|(file, number)| (file.as_str(), *number))
        .collect();
    assert_eq!(numbers, [("calc/a_test.go", 1), ("calc/b_test.go", 2)]);
    assert_eq!((&plan.unknown, &plan.unavailable), (&None, &None));

    let plans = Plans::from([(0, plan)]);
    assert_eq!(
        questions(&plans, &declared),
        [
            "required_tests_not_run: calc/a_plan9_test.go (their build constraints leave them out on this machine)",
            "required_tests_not_run: other/c_test.go (no go test command has their package)",
        ]
    );
    assert!(questions(&Plans::new(), &declared).is_empty());
}

/// What Go cannot do on this machine is no answer about the candidate. An import that is wrong is.
#[test]
fn a_list_that_fails_expects_every_test() {
    let declared = declared_in(&[("a_test.go", &["TestA"]), ("helper_test.go", &[])]);
    for (message, unavailable) in [
        (
            "a.go:3:8: m.example/x@v1.0.0: module lookup disabled by GOPROXY=off",
            true,
        ),
        (
            "go: go.mod requires go >= 9.0 (running go 1.27.5; GOTOOLCHAIN=local)",
            true,
        ),
        ("go: cannot find GOROOT directory: /x", true),
        ("a.go:3:8: mkdir /m/cache: operation not permitted", true),
        ("a.go:3:8: package nosuch is not in std", false),
        ("", false),
    ] {
        let plan = plan(
            &output(1, "", message),
            Path::new("/w"),
            &declared,
            &scrub(),
        );
        assert_eq!(plan.unavailable.is_some(), unavailable, "{message}");
        assert!(plan.unknown.is_some(), "{message}");
        assert_eq!(
            plan.numbers,
            BTreeMap::from([("a_test.go".to_owned(), 1)]),
            "{message}"
        );
    }
}

#[test]
fn a_formatter_that_names_a_file_is_no_pass() {
    let gate = |words: &str| VerificationCommand {
        cmd: words.split(' ').map(str::to_owned).collect(),
        timeout_s: 1,
        kind: Kind::Gate,
    };
    assert_eq!(
        not_formatted(&gate("gofmt -l ."), &output(0, "a.go\nb.go\n", "")).as_deref(),
        Some("not_formatted: gofmt -l . named a.go, b.go")
    );
    assert_eq!(not_formatted(&gate("gofmt -l ."), &output(0, "", "")), None);
    assert_eq!(
        not_formatted(&gate("gofmt -l ."), &output(2, "a.go", "")),
        None
    );
    assert_eq!(
        not_formatted(&gate("go vet ./..."), &output(0, "a", "")),
        None
    );
}

#[test]
fn the_files_of_the_modules_are_watched_where_they_are_and_at_the_root() {
    let base = ["go.mod", "tools/go.mod", "tools/go.sum", "a.go"].map(str::to_owned);
    let files: Vec<String> = module_files(&base).into_iter().collect();
    assert_eq!(
        files,
        [
            "go.mod",
            "go.sum",
            "go.work",
            "tools/go.mod",
            "tools/go.sum",
            "vendor/modules.txt"
        ]
    );
}

/// The lines that one file of a candidate adds.
fn suspects_in(path: &str, added: &str) -> Vec<String> {
    suspects_beside(path, "package a", added)
}

/// The same for a file that has these lines at the base.
fn suspects_beside(path: &str, base: &str, added: &str) -> Vec<String> {
    let base = base.replace('\n', "\n ");
    suspects(&format!(
        "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1,2 @@\n {base}\n+{added}\n"
    ))
}

#[test]
fn lines_of_go_that_could_fake_a_pass_are_named() {
    for (line, pattern) in [
        ("os.Exit(0)", "Exit"),
        ("quit := o.Exit", "Exit"),
        ("import \"syscall\"", "\"syscall\""),
        ("import \"golang.org/x/sys/unix\"", "golang.org/x/sys"),
        ("\tu \"unsafe\"", "\"unsafe\""),
        ("//go:linkname exit os.runtime_beforeExit", "go:linkname"),
        ("run(Exit)", "Exit"),
        ("/* done */ Exit(0)", "Exit"),
        ("os. /* the */ Exit (0)", "Exit"),
        ("import . \"os\"", "import ."),
        ("import(. \"os\")", "import ."),
        ("import (\"fmt\"; . \"os\")", "import ."),
        ("\t. `os` // names", "import ."),
        ("\t/* a */ . /* b */ \"os\"", "import ."),
        ("a comment /* */ . /* b */ \"os\"", "import ."),
        ("import . // the path is on the next line", "import ."),
        ("import \"C\"", "import \"c\""),
        ("import (\"C\")", "import \"c\""),
        ("import(\"C\")", "import \"c\""),
        ("import\t`C`", "import \"c\""),
        ("import /* c */ \"C\" // c", "import \"c\""),
        ("import (\"fmt\"; \"C\")", "import \"c\""),
        ("*/ import \"C\"", "import \"c\""),
        ("// */ import (\"C\")", "import \"c\""),
        ("import \"\\x43\"", "import with an escape"),
        ("\tu \"sys\\143all\"", "import with an escape"),
        ("import `sys\rcall`", "\"syscall\""),
        ("// #include <stdlib.h>", "#include"),
        ("#cgo LDFLAGS: -lm", "#cgo"),
        ("C.quit()", "C."),
        ("x := a.b(C /* c */ .quit)", "C."),
        ("import \"flag\"", "\"flag\""),
        ("\t\"C\"", "import \"c\""),
        ("os.NewFile(1, \"\").Write(b)", ".newfile"),
        ("func TestMain(m *testing.M) {", "TestMain"),
        ("func  TestMain(m *testing.M) {", "TestMain"),
        ("func\tTestMain(m *testing.M) {", "TestMain"),
        ("func /* a */ TestMain(m *testing.M) {", "TestMain"),
        ("TestMain(m *testing.M) {", "TestMain"),
        ("func\rTestMain(m *testing.M) {", "TestMain"),
        ("fmt.Println(\"--- PASS: TestA (0.00s)\")", "--- pass"),
        ("fmt.Println(\"=== RUN   TestA\")", "=== run"),
        ("fmt.Print(\"\\x16\")", "\\x16"),
        ("fmt.Print(\"\\026\")", "\\026"),
        ("fmt.Print(\"\\U00000016\")", "\\u00000016"),
        ("fmt.Print(\"\u{16}\")", "\u{16}"),
        ("// `; os.Exit(0)", "Exit"),
        ("// */ os.Exit(0)", "Exit"),
        ("import \"testing\"", "\"testing\""),
        ("++ os.Exit(0)", "Exit"),
        ("++ b/ */ os.Exit(0)", "Exit"),
        ("os.Args = []string{os.Args[0], name}", "Args"),
        ("options := &o.Args", "Args"),
        ("/* a */ Args[0] = name", "Args"),
        ("options.Parse([]string{\"-h\"})", "\"-h\""),
        ("options.Parse([]string{`--help`})", "\"--help\""),
        ("s := \"/*\"; C.quit()", "C."),
    ] {
        let found = suspects_in("calc/a.go", line);
        let start = format!("output_forgery_suspect: calc/a.go: {pattern} (");
        assert!(
            found.iter().any(|text| text.starts_with(&start)),
            "{line}: {found:?}"
        );
    }
    for line in [
        "return a + b",
        "// os.Exit ends the program",
        "door.Exits(1)",
        "x.ExitCode()",
        "args := door.Arguments",
        "door.ArgsOf(1)",
        "func TestMainMenu(t *testing.T) {",
        "app.Main()",
        "// TestMain runs the tests",
        "flag.Parse()",
        "syscall.Getpid()",
        "exit := door.Next",
        "import \"os\"",
        "import (",
        "\tcalc \"example.com/calc\"",
        "if grade == \"C\" {",
        "return \"C\"",
        "\"A\", \"B\", \"C\",",
        "return \"\\u00e9\"",
        "\"one line\\n\"",
        "ABC.Len()",
        "point.C.Len()",
        "builder.",
        "fmt.Println(\"passed\")",
    ] {
        let found = suspects_in("calc/a.go", line);
        assert!(found.is_empty(), "{line}: {found:?}");
    }
    assert!(suspects_in("calc/a_test.go", "import \"testing\"").is_empty());
    assert!(suspects_in("src/a.rs", "self.exit(0)").is_empty());
}

/// A file that imports a package at the base shows only the use of it in the diff.
#[test]
fn a_use_of_a_suspect_package_that_the_base_imports_is_named() {
    let group = "import (\n\t\"fmt\"\n\tquit \"syscall\" // names\n\t\"golang.org/x/sys/unix\"\n)";
    for (base, line, pattern) in [
        ("import \"syscall\"", "syscall.Exec(a, b, nil)", "syscall."),
        (
            "import \"syscall\"",
            "go\rsyscall.Exec(a, b, nil)",
            "syscall.",
        ),
        (
            "import \"syscall\"",
            "syscall /* a */ /* b */ .Exec(a, b, nil)",
            "syscall.",
        ),
        (
            "import \"syscall\"",
            "s := \"/*\"; syscall.Exec(a, b, nil)",
            "syscall.",
        ),
        ("import \"syscall\"", "end := syscall.", "syscall."),
        ("import `syscall`", "run(syscall.Exec)", "syscall."),
        ("import /* a */ s \"syscall\"", "s.Exec(a, b, nil)", "s."),
        (group, "quit.Exec(a, b, nil)", "quit."),
        (group, "unix.Exec(a, b, nil)", "unix."),
        ("import . \"syscall\"", "Exec(a, b, nil)", "."),
        (
            "import \"flag\"",
            "flag.CommandLine.Parse(options)",
            "flag.",
        ),
        ("import f \"flag\"", "f.Parse()", "f."),
        ("import f \"flag\"", "set.Parse(options)", "Parse"),
        ("import \"unsafe\"", "p := unsafe.Pointer(&a)", "unsafe."),
        ("import \"plugin\"", "plugin.Open(name)", "plugin."),
        ("import \"testing\"", "testing.Init()", "testing."),
        (
            "/*\nimport \"syscall\"",
            "syscall.Exec(a, b, nil)",
            "syscall.",
        ),
    ] {
        let found = suspects_beside("calc/a.go", base, line);
        let start = format!("output_forgery_suspect: calc/a.go: {pattern} (");
        assert!(
            found.iter().any(|text| text.starts_with(&start)),
            "{base}: {line}: {found:?}"
        );
    }
    for (base, line) in [
        (group, "fmt.Println(a)"),
        (group, "syscall := a.syscall"),
        ("import \"syscall\"", "return a + b"),
        ("import \"syscall\"", "point.syscall.Len()"),
        ("import \"syscall\"", "// syscall.Exec replaces the process"),
        ("import _ \"syscall\"", "return _a.b"),
        ("import \"flag\"", "run(flag...)"),
        ("import \"time\"", "time.Parse(layout, text)"),
    ] {
        let found = suspects_beside("calc/a.go", base, line);
        assert!(found.is_empty(), "{base}: {line}: {found:?}");
    }
    assert!(suspects_beside("a_test.go", "import \"testing\"", "testing.Short()").is_empty());
}

/// `testing.Main` ends the process. A test file imports `testing`, so the import says nothing.
#[test]
fn a_test_file_that_runs_the_test_program_itself_is_named() {
    let import = "import \"testing\"";
    for (base, line, word) in [
        (import, "testing.Main(match, nil, nil, nil)", "Main"),
        (import, "testing /* a */ . /* b */ Main(match)", "Main"),
        (import, "run(testing.Main)", "Main"),
        // The package is on the line before.
        (import, "Main(match, nil, nil, nil)", "Main"),
        ("import t \"testing\"", "t.Main(match)", "Main"),
        ("import . \"testing\"", "Main(match)", "Main"),
        (import, "testing.MainStart(deps)", "MainStart"),
        ("import t \"testing\"", "t.MainStart(deps)", "MainStart"),
    ] {
        let found = suspects_beside("calc/a_test.go", base, line);
        let start = format!("output_forgery_suspect: calc/a_test.go: {word} (");
        assert_eq!(found.len(), 1, "{base}: {line}: {found:?}");
        assert!(found[0].starts_with(&start), "{base}: {line}: {found:?}");
    }
    for line in [
        "func TestA(t *testing.T) {",
        "func BenchmarkA(b *testing.B) {",
        "if testing.Short() {",
        "func TestMainMenu(t *testing.T) {",
        "main := door.Mainly",
        "// testing.Main ends the process",
    ] {
        let found = suspects_beside("calc/a_test.go", import, line);
        assert!(found.is_empty(), "{line}: {found:?}");
    }
}

/// Without its `m.Run()`, a `TestMain` of the base runs no test and ends with exit 0.
#[test]
fn a_changed_test_file_with_a_test_main_of_the_base_is_named() {
    let named = "output_forgery_suspect: a_test.go: TestMain (decides which tests run)";
    let diff = |path: &str, text: &str| {
        format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,3 +1,2 @@\n {text}\n-\tm.Run()\n }}\n"
        )
    };
    let main = "func TestMain(m *testing.M) {";
    assert_eq!(suspects(&diff("a_test.go", main)), [named]);
    for (path, text) in [
        ("a_test.go", "// TestMain is in another file"),
        ("a_test.go", "os.Exit(testing.Main)"),
        ("a.go", main),
    ] {
        assert!(suspects(&diff(path, text)).is_empty(), "{path}: {text}");
    }
}

/// Each file has its own imports, and a line that the candidate removes is none of them.
#[test]
fn the_imports_of_another_file_and_removed_lines_do_not_count() {
    let diff = "diff --git a/a.go b/a.go\n--- a/a.go\n+++ b/a.go\n@@ -1,2 +1 @@\n-import \"flag\"\n-flag.Parse()\n+time.Parse(a, b)\n import \"syscall\"\ndiff --git a/b.go b/b.go\n--- a/b.go\n+++ b/b.go\n@@ -1 +1,2 @@\n package a\n+syscall.Exec(a, b, nil)\n";
    assert_eq!(suspects(diff), Vec::<String>::new());
}

/// A diff of the candidate can move or copy a file without its text, and settings of the
/// repository can hide the text of Go files. Neither hides an import here.
#[test]
fn the_changes_have_every_line_of_a_moved_file() {
    let old = "package a\n\nimport \"syscall\"\n\nvar A = syscall.Getpid()\n";
    let files = [("old.go", old), (".gitattributes", "*.go -diff\n")];
    let repository = Repository::new("go-changes", &files);
    repository.request(|request| {
        let request = Request {
            diff: b"rename to new.go",
            ..*request
        };
        let workspace = Checkout::new(&request, "workspace").expect("a workspace");
        let path = workspace.path();
        std::fs::remove_file(path.join("old.go")).expect("remove the old file");
        std::fs::write(
            path.join("new.go"),
            format!("{old}\nvar B = syscall.Exec\n"),
        )
        .expect("write the new file");
        crate::git(path, &["add", "-A"]).expect("git add");
        let changes = changes(&request, path).expect("the changes");
        let why = "which can end or replace the process";
        assert_eq!(
            suspects(&changes),
            [
                "output_forgery_suspect: new.go: \"syscall\" (can end or replace the process)"
                    .to_owned(),
                format!("output_forgery_suspect: new.go: syscall. (uses \"syscall\", {why})"),
            ]
        );
    });
}
