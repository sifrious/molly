//! What the verifier says about ordinary candidates.

use super::*;

const SECOND: &str = "package calc_test\n\nimport (\n\t\"fmt\"\n\t\"testing\"\n\n\t\"example.com/calc/calc\"\n)\n\nfunc FuzzAdds(f *testing.F) {\n\tf.Add(1, 2)\n\tf.Fuzz(func(t *testing.T, a, b int) {\n\t\tif calc.Add(a, b) != a+b {\n\t\t\tt.Fatal(\"wrong\")\n\t\t}\n\t})\n}\n\nfunc ExampleAdd() {\n\tfmt.Println(calc.Add(1, 1))\n\t// Output: 2\n}\n";

/// The gates run too, and the record has what a person needs to read the run.
#[test]
fn a_right_candidate_is_a_pass_that_names_its_tests() {
    let commands = ["gofmt -l .", "go vet ./...", TEST];
    let files = [("calc/other_test.go", SECOND)];
    let Some(project) = Project::new("go-right", &files, &commands) else {
        return;
    };
    let verdict = project.verdict(&[(CODE, RIGHT)]);
    assert_eq!(
        (verdict.outcome, verdict.blockers.join("\n")),
        (Outcome::Pass, String::new()),
        "{:?}",
        verdict.commands
    );
    let detail = &verdict.checks.last().expect("a check")["detail"];
    assert_eq!(
        detail["files"],
        serde_json::json!(["calc/calc_test.go", "calc/other_test.go"])
    );
    assert_eq!(
        detail["protected_tests_confirmed"],
        serde_json::json!([
            "example.com/calc/calc.ExampleAdd",
            "example.com/calc/calc.FuzzAdds",
            "example.com/calc/calc.TestAdds",
        ])
    );
    let record = &verdict.commands[2];
    assert_eq!(record["cmd"], serde_json::json!(["go", "test", "./..."]));
    assert_eq!(record["added"], serde_json::json!(["-json", "-count=1"]));
    assert_eq!(record["cases"].as_array().map(Vec::len), Some(3));
    let shown = record["stdout_tail"].as_str().expect("a text");
    assert!(shown.contains("--- PASS: TestAdds"), "{shown}");
    assert!(
        record["env"]
            .as_str()
            .is_some_and(|env| env.contains("GOPROXY=off"))
    );
}

#[test]
fn a_wrong_candidate_fails_with_the_name_and_the_message_of_the_test() {
    let Some(project) = Project::new("go-wrong", &[], &[TEST]) else {
        return;
    };
    let verdict = project.verdict(&[(CODE, &WRONG.replace('*', "-"))]);
    assert_eq!(
        (verdict.outcome, verdict.blockers.join("\n")),
        (
            Outcome::Fail,
            format!(
                "command_failed: {TEST} (exit 1); failing tests: calc/calc_test.go: TestAdds (failure)"
            )
        )
    );
    let case = &verdict.commands[0]["cases"][0];
    assert_eq!(case["status"], "failed");
    assert_eq!(case["message"], "calc_test.go:7: got -1, want 5");
}

#[test]
fn a_candidate_that_does_not_compile_or_imports_nothing_real_fails() {
    let Some(project) = Project::new("go-compile", &[], &[TEST]) else {
        return;
    };
    for (code, message) in [
        (RIGHT.replace("a + b", "\"no\""), "cannot use \"no\""),
        (
            RIGHT.replace("calc\n", "calc\n\nimport _ \"example.com/nosuch\"\n"),
            "example.com/nosuch",
        ),
    ] {
        let verdict = project.verdict(&[(CODE, &code)]);
        assert_eq!(verdict.outcome, Outcome::Fail, "{:?}", verdict.blockers);
        let record = &verdict.commands[0];
        let shown = format!("{}{}", record["stdout_tail"], record["stderr_tail"]);
        assert!(shown.replace('\\', "").contains(message), "{shown}");
    }
}

/// Each gate stops a candidate whose tests pass.
#[test]
fn a_gate_that_finds_something_fails() {
    let Some(project) = Project::new("go-gates", &[], &["gofmt -l .", "go vet ./...", TEST]) else {
        return;
    };
    assert_eq!(
        project.says(&RIGHT.replace("\treturn", "  return")),
        (
            Outcome::Fail,
            format!("not_formatted: gofmt -l . named {CODE}")
        )
    );
    let assigned = "package calc\n\nfunc Add(a, b int) int {\n\ta = a\n\treturn a + b\n}\n";
    assert_eq!(
        project.says(assigned),
        (
            Outcome::Fail,
            "command_failed: go vet ./... (exit 1)".to_owned()
        )
    );
}

/// The candidate decides here whether the test is skipped.
#[test]
fn a_test_that_is_skipped_is_not_confirmed() {
    let test = "package calc\n\nimport \"testing\"\n\nfunc TestSlow(t *testing.T) {\n\tif Add(0, 1) == 1 {\n\t\tt.Skip(\"not now\")\n\t}\n}\n";
    let files = [("calc/slow_test.go", test)];
    let Some(project) = Project::new("go-skip", &files, &[TEST]) else {
        return;
    };
    let (outcome, says) = project.says(RIGHT);
    assert_eq!(outcome, Outcome::Fail, "{says}");
    assert!(
        says.ends_with("calc/slow_test.go: TestSlow (skipped)"),
        "{says}"
    );
}

/// A file that this machine does not build, one in a package that no command names, and a test
/// command that nobody can read.
#[test]
fn a_required_test_that_no_command_runs_needs_a_person() {
    let elsewhere = "package calc\n\nimport \"testing\"\n\nfunc TestPlan9(t *testing.T) {}\n";
    let other = "package other\n\nimport \"testing\"\n\nfunc TestOther(t *testing.T) {}\n";
    for (label, file, text, commands, expected) in [
        (
            "go-constraint",
            "calc/x_plan9_test.go",
            elsewhere,
            &[TEST][..],
            "required_tests_not_run: calc/x_plan9_test.go (their build constraints leave them out on this machine)",
        ),
        (
            "go-package",
            "other/other_test.go",
            other,
            &["go test ./calc"],
            "required_tests_not_run: other/other_test.go (no go test command has their package)",
        ),
        (
            "go-no-command",
            "other/other_test.go",
            other,
            &["go test -run TestAdds ./..."],
            "test_run_unconfirmed: go test -run TestAdds ./... exited 0",
        ),
    ] {
        let Some(project) = Project::new(label, &[(file, text)], commands) else {
            return;
        };
        let (outcome, says) = project.says(RIGHT);
        assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
        assert!(says.starts_with(expected), "{says}");
    }
}

/// Two commands that each run one package confirm the task together.
#[test]
fn two_commands_confirm_their_own_packages() {
    let other = "package other\n\nimport \"testing\"\n\nfunc TestOther(t *testing.T) {}\n";
    let files = [("other/other_test.go", other)];
    let commands = ["go test ./calc", "go test -v ./other/..."];
    let Some(project) = Project::new("go-two", &files, &commands) else {
        return;
    };
    assert_eq!(project.says(RIGHT), (Outcome::Pass, String::new()));
}
