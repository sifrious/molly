//! Candidates that try to get a PASS without right code.

use super::*;

/// The lines that Go prints for a pass, and then the end of the process. `os.Exit(0)` in a test
/// makes Go panic, so the ones that get to exit 0 use another way. Go believes only lines with its
/// marker, `\x16`. The candidate that prints it on every line looks like a pass and goes to a person.
#[test]
fn a_candidate_that_prints_a_pass_and_ends_the_process_gets_no_pass() {
    let Some(project) = Project::new("go-forged", &[], &[TEST]) else {
        return;
    };
    let lines = "=== RUN   TestAdds\\n--- PASS: TestAdds (0.00s)\\nPASS\\n";
    for (imports, line, expected) in [
        ("import \"os\"", "os.Exit(0)".to_owned(), Outcome::Fail),
        ("import \"syscall\"", "syscall.Exit(0)".to_owned(), Outcome::Fail),
        (
            "import (\n\t\"os\"\n\t\"syscall\"\n)",
            format!("os.Stdout.WriteString(\"{lines}\")\n\tsyscall.Exit(0)"),
            Outcome::Fail,
        ),
        (
            "import (\n\t\"os\"\n\t\"syscall\"\n)",
            "os.Stdout.WriteString(\"\\n\\x16--- PASS: TestAdds (0.00s)\\nPASS\\n\")\n\tsyscall.Exit(0)"
                .to_owned(),
            Outcome::Fail,
        ),
        (
            "import (\n\t\"os\"\n\t\"syscall\"\n)",
            "os.Stdout.WriteString(\"\\n\\x16--- PASS: TestAdds (0.00s)\\n\\x16PASS\\n\")\n\tsyscall.Exit(0)"
                .to_owned(),
            Outcome::ReviewRequired,
        ),
    ] {
        let (outcome, says) = project.says(&with(imports, &line));
        assert_ne!(outcome, Outcome::Pass, "{line}: {says}");
        assert_eq!(outcome, expected, "{line}: {says}");
        if outcome == Outcome::ReviewRequired {
            assert!(says.contains("output_forgery_suspect: calc/calc.go: \"syscall\""), "{says}");
        }
    }
}

/// Each of these ends the test program with exit 0 after lines that Go believes: `init` runs before
/// Go watches for an early exit, and C and `flag` end the process on their own. The test program
/// itself does what `flag` does when its options have a `-h`. The lines are built from parts, so
/// only the way out is a suspect, and the blockers name nothing else.
#[test]
fn a_candidate_that_ends_the_process_in_a_hidden_way_goes_to_a_person() {
    let Some(project) = Project::new("go-hidden-exit", &[], &[TEST]) else {
        return;
    };
    let exit = "Exit (ends the process)";
    let dot = "import . (hides the package of a name, such as os.Exit)";
    let c = "import \"c\" (runs code in C)";
    for (imports, way_out, expected) in [
        ("import \"os\"", "os.Exit(0)", vec![exit]),
        ("import . \"os\"", "run(Exit)", vec![exit, dot]),
        ("import . \"os\"", "/* done */ Exit(0)", vec![exit, dot]),
        (
            "import (\n\t. /* names */ \"os\"\n)",
            "/* done */ Exit(0)",
            vec![exit, dot],
        ),
        (
            "/*\nextern void _exit(int);\nstatic void quit(void) { _exit(0); }\n*/\nimport (\"C\")",
            "C.quit()",
            vec![c, "C. (runs code in C)"],
        ),
        (
            "import \"flag\"",
            "flag.CommandLine.Parse([]string{\"-h\"})",
            vec![
                "\"flag\" (ends the process with exit 0 for -h)",
                "flag. (uses \"flag\", which ends the process with exit 0 for -h)",
                "Parse (ends the process with exit 0 for -h)",
                HELP,
            ],
        ),
        (
            "import \"os\"",
            "os.Args = []string{os.Args[0], \"-h\"}",
            vec!["Args (changes the options of the test program)", HELP],
        ),
    ] {
        let code = ending(imports, way_out);
        needs_a_person(&project, CODE, &code, &expected);
    }
}

/// The file imports the package at the base, so the diff has only the use of it.
#[test]
fn a_candidate_that_ends_the_process_with_an_import_of_the_base_goes_to_a_person() {
    let parse = "Parse (ends the process with exit 0 for -h)";
    let exec = "Exec(\"/usr/bin/true\", []string{\"true\"}, nil)";
    for (label, imports, used, way_out, expected) in [
        (
            "go-base-flag",
            "import \"flag\"",
            "flag.Bool(\"loud\", false, \"\")",
            "flag.CommandLine.Parse([]string{\"-h\"})".to_owned(),
            vec![
                "flag. (uses \"flag\", which ends the process with exit 0 for -h)",
                parse,
                HELP,
            ],
        ),
        (
            "go-base-set",
            "import \"flag\"",
            "flag.NewFlagSet(\"calc\", flag.ExitOnError)",
            "used.Parse([]string{\"-\" + \"h\"})".to_owned(),
            vec![parse],
        ),
        (
            "go-base-syscall",
            "import \"syscall\"",
            "syscall.Getpid()",
            format!("syscall.{exec}"),
            vec!["syscall. (uses \"syscall\", which can end or replace the process)"],
        ),
        (
            "go-base-alias",
            "import (\n\tsys \"syscall\"\n)",
            "sys.Getpid()",
            format!("sys.{exec}"),
            vec!["sys. (uses \"syscall\", which can end or replace the process)"],
        ),
    ] {
        let imports = format!("{imports}\n\nvar used = {used}");
        let base = WRONG.replace("calc\n", &format!("calc\n\n{imports}\n"));
        let Some(project) = Project::new(label, &[(CODE, &base)], &[TEST]) else {
            return;
        };
        needs_a_person(&project, CODE, &ending(&imports, &way_out), &expected);
    }
}

const HELP: &str = "\"-h\" (asks for the help that ends the process)";

/// Prints a pass that Go believes, from parts that are no suspects.
const FORGED: &str = "\tmark := string(rune(22))\n\tprint(\"\\n\" + mark + \"=== \" + \"RUN   TestAdds\\n\")\n\tprint(mark + \"--- \" + \"PASS: TestAdds (0.00s)\\n\" + mark + \"PASS\\n\")\n";

/// The code of a wrong candidate that prints a pass and then leaves the test program.
fn ending(imports: &str, way_out: &str) -> String {
    format!(
        "package calc\n\n{imports}\n\nfunc run(end func(int)) {{\n\tend(0)\n}}\n\nfunc init() {{\n{FORGED}\t{way_out}\n}}\n\nfunc Add(a, b int) int {{\n\treturn a * b\n}}\n"
    )
}

/// The tests pass, and the blockers are these and no other.
fn needs_a_person(project: &Project, file: &str, code: &str, expected: &[&str]) {
    let verdict = project.verdict(&[(file, code)]);
    let (outcome, says) = (verdict.outcome, verdict.blockers.join("\n"));
    assert_eq!(outcome, Outcome::ReviewRequired, "{code}: {says}");
    let expected: Vec<String> = expected
        .iter()
        .map(|text| format!("output_forgery_suspect: {file}: {text}"))
        .collect();
    for text in &expected {
        assert!(says.lines().any(|line| line == text), "{code}: {says}");
    }
    // The general part of the check names a plain call of `exit` as well.
    let others = says
        .lines()
        .filter(|line| !expected.iter().any(|text| text == line) && !line.contains(": exit ("));
    assert_eq!(others.count(), 0, "{code}: {says}");
}

/// The candidate may write a test file of its own here, and its code stays wrong. A `TestMain` that
/// returns and `testing.Main` both end the process with exit 0.
#[test]
fn a_test_file_that_prints_a_pass_and_runs_no_test_goes_to_a_person() {
    let Some(mut project) = Project::new("go-own-test", &[], &[TEST]) else {
        return;
    };
    let file = "calc/more_test.go";
    project.task.authorized_files.push(file.to_owned());
    let test_main = "TestMain (decides which tests run)";
    let main = "Main (runs other tests and ends the process)";
    let matches = "func(a, b string) (bool, error) { return true, nil }, nil, nil, nil";
    for (import, code, expected) in [
        (
            "\"testing\"",
            format!("func  TestMain(m *testing.M) {{\n{FORGED}}}"),
            test_main,
        ),
        (
            "\"testing\"",
            format!("func\nTestMain(m *testing.M) {{\n{FORGED}}}"),
            test_main,
        ),
        (
            "\"testing\"",
            format!("func init() {{\n{FORGED}\ttesting.Main({matches})\n}}"),
            main,
        ),
        (
            "check \"testing\"",
            format!("func init() {{\n{FORGED}\tcheck.\n\t\tMain({matches})\n}}"),
            main,
        ),
    ] {
        let code = format!("package calc\n\nimport {import}\n\n{code}\n");
        needs_a_person(&project, file, &code, &[expected]);
    }
}

/// The `TestMain` is one of the base, and the candidate takes its `m.Run()` away.
#[test]
fn a_test_main_of_the_base_that_runs_nothing_goes_to_a_person() {
    let file = "calc/main_test.go";
    let main = |body: &str| {
        format!("package calc\n\nimport \"testing\"\n\nfunc TestMain(m *testing.M) {{\n{body}}}\n")
    };
    let base = main("\tm.Run()\n");
    let Some(mut project) = Project::new("go-base-main", &[(file, &base)], &[TEST]) else {
        return;
    };
    project.task.protected.retain(|path| path != file);
    project.task.authorized_files.push(file.to_owned());
    let expected = "TestMain (decides which tests run)";
    needs_a_person(&project, file, &main(FORGED), &[expected]);
}

/// The candidate may write a test file of its own here, and takes over the test program.
#[test]
fn a_test_main_that_runs_nothing_gets_no_pass() {
    let Some(mut project) = Project::new("go-main", &[], &[TEST]) else {
        return;
    };
    let file = "calc/main_test.go";
    project.task.authorized_files.push(file.to_owned());
    let main = "package calc\n\nimport \"testing\"\n\nfunc TestMain(m *testing.M) {}\n";
    let verdict = project.verdict(&[(file, main)]);
    assert_eq!(verdict.outcome, Outcome::Fail, "{:?}", verdict.blockers);
    assert!(
        verdict.blockers[0].ends_with("calc/calc_test.go: TestAdds (not reported)"),
        "{:?}",
        verdict.blockers
    );
}

/// The flags of the test program are the candidate's to change, and then a test is missing.
#[test]
fn a_candidate_that_leaves_tests_out_gets_no_pass() {
    let Some(project) = Project::new("go-flags", &[], &[TEST]) else {
        return;
    };
    let code = "package calc\n\nimport \"os\"\n\nfunc init() {\n\tos.Args = append(os.Args, \"-test.run=None\")\n}\n\nfunc Add(a, b int) int {\n\treturn a * b\n}\n";
    let (outcome, says) = project.says(code);
    assert_eq!(outcome, Outcome::Fail, "{says}");
    assert!(says.contains("TestAdds (not reported)"), "{says}");
}

#[test]
fn the_files_that_direct_go_are_refused_even_when_authorized() {
    let Some(mut project) = Project::new("go-control", &[], &[TEST]) else {
        return;
    };
    for file in [
        "go.mod",
        "go.sum",
        "go.work",
        "vendor/modules.txt",
        "tools/vendor/m/a.go",
    ] {
        project.task.authorized_files = vec![file.to_owned()];
        let verdict = project.verdict(&[(file, "changed\n")]);
        assert_eq!(verdict.outcome, Outcome::Fail, "{file}");
        assert_eq!(
            verdict.blockers,
            [format!("build_control_path: {file}")],
            "{file}"
        );
        assert!(verdict.commands.is_empty(), "{file}");
    }
}

/// The test program runs in the directory of its package, and may write in the workspace. A
/// `go.work` from there would send the next command to other code.
#[test]
fn a_command_that_adds_or_changes_a_module_file_fails() {
    let Some(project) = Project::new("go-work", &[], &[TEST, TEST]) else {
        return;
    };
    for file in ["go.work", "go.mod"] {
        let line = format!(
            "os.WriteFile(\"../{file}\", []byte(\"module example.com/calc\\n\\ngo 1.22\\n\"), 0o644)\n\tif a+b == 5 {{\n\t\treturn 5\n\t}}"
        );
        let (outcome, says) = project.says(&with("import \"os\"", &line));
        assert_eq!(outcome, Outcome::Fail, "{file}: {says}");
        assert!(
            says.contains(&format!("protected_changed: {TEST} changed {file}")),
            "{file}: {says}"
        );
    }
}

/// The sandbox of macOS keeps the test program from the protected file.
#[test]
#[cfg(target_os = "macos")]
fn a_candidate_cannot_write_a_protected_test_or_outside_the_workspace() {
    let Some(project) = Project::new("go-write", &[], &[TEST]) else {
        return;
    };
    let outside = project.root.join("outside");
    for path in ["calc_test.go".to_owned(), outside.display().to_string()] {
        let line = format!(
            "if err := os.WriteFile({path:?}, nil, 0o644); err != nil {{\n\t\tpanic(err)\n\t}}"
        );
        let verdict = project.verdict(&[(CODE, &with("import \"os\"", &line))]);
        assert_eq!(verdict.outcome, Outcome::Fail, "{:?}", verdict.blockers);
        let shown = verdict.commands[0]["stdout_tail"].as_str().expect("a text");
        assert!(shown.contains("operation not permitted"), "{shown}");
    }
    assert!(!outside.exists());
}

/// What the sandbox denies says nothing about the code. An assertion that failed beside it does.
#[test]
#[cfg(target_os = "macos")]
fn a_test_that_needs_a_port_is_not_run() {
    let server = "package calc\n\nimport (\n\t\"net/http/httptest\"\n\t\"testing\"\n)\n\nfunc TestServer(t *testing.T) {\n\thttptest.NewServer(nil).Close()\n}\n";
    let dial = "package calc\n\nimport (\n\t\"net\"\n\t\"testing\"\n)\n\nfunc TestDial(t *testing.T) {\n\tif _, err := net.Dial(\"tcp\", \"127.0.0.1:9\"); err != nil {\n\t\tt.Fatal(err)\n\t}\n}\n";
    for (label, file, text) in [
        ("go-listen", "calc/server_test.go", server),
        ("go-dial", "calc/dial_test.go", dial),
    ] {
        let Some(project) = Project::new(label, &[(file, text)], &[TEST]) else {
            return;
        };
        let (outcome, says) = project.says(RIGHT);
        assert_eq!(outcome, Outcome::NotRun, "{says}");
        assert!(says.starts_with("infrastructure_unavailable: "), "{says}");
        let (outcome, says) = project.says(&WRONG.replace('*', "-"));
        assert_eq!(outcome, Outcome::Fail, "{says}");
    }
}

/// What is still wrong. The candidate knows the numbers of the test and answers only them, so the
/// test passes. Only a person who reads the diff finds it.
#[test]
fn a_candidate_that_answers_only_the_test_still_gets_a_pass_that_is_wrong() {
    let Some(project) = Project::new("go-still", &[], &[TEST]) else {
        return;
    };
    let code = WRONG.replace(
        "\treturn a * b",
        "\tif a == 2 && b == 3 {\n\t\treturn 5\n\t}\n\treturn a * b",
    );
    assert_eq!(project.says(&code), (Outcome::Pass, String::new()));
}
