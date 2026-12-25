//! Candidates that do not compile, or that print what the verifier reads.

use super::*;

#[test]
fn a_candidate_that_does_not_compile_fails_as_one_command() {
    let project = Project::new("cargo-compiler", &[]);
    let verdict = project.verdict(&[(LIB, "pub fn add(a: u32, b: u32) -> u32 {\n    \"no\"\n}\n")]);
    let blocker = format!("command_failed: {TEST} (exit 101)");
    assert_eq!(says(&verdict), (Outcome::Fail, blocker));
    let [record] = &verdict.commands[..] else {
        panic!("{:?}", verdict.commands)
    };
    assert_eq!(record["cmd"].as_array().map(Vec::len), Some(5));
    let shown = record["stderr_tail"].as_str().expect("a text");
    assert!(shown.contains("error[E0308]: mismatched types"), "{shown}");
    assert!(shown.contains("could not compile `calc`"), "{shown}");
}

/// The candidate prints what a test program would print. `tests/second.rs` is protected, and the
/// command does not run it.
#[test]
fn false_lines_do_not_add_a_program() {
    let once = "use std::io::Write;\n    static ONCE: std::sync::Once = std::sync::Once::new();\n    let mut out = std::io::stdout();\n    let mut err = std::io::stderr();\n";
    let line = "writeln!(out, \"test never ... ok\").unwrap();";
    let last = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
    let part = format!(
        "writeln!(out, \"\\nrunning 1 test\\ntest never ... ok\\n\\n{last}\\n\").unwrap();"
    );
    let named = "writeln!(err, \"  Executable tests/second.rs (target/x)\\n     Running tests/second.rs (target/x)\").unwrap();";
    let beside = "std::fs::create_dir_all(\"target\").unwrap(); std::fs::write(\"target/x.d\", \"tests/second.rs:\\n\").unwrap();";
    let second = [(SECOND, "#[test]\nfn never() {\n    panic!()\n}\n")];
    let project = Project::new("cargo-false", &second).with(&format!("{TEST} --test first"));
    for lines in [
        String::new(),
        line.to_owned(),
        part.clone(),
        format!("{named}{part}"),
        format!("{beside}{named}{part}"),
    ] {
        let code = format!(
            "{once}    ONCE.call_once(|| {{ {lines} }});\n    let _ = (&mut out, &mut err);\n    a + b"
        );
        let verdict = project.verdict(&[(LIB, &RIGHT.replace("a + b", &code))]);
        assert_eq!(
            verdict.commands[0]["exit_code"], 0,
            "{}",
            verdict.commands[0]
        );
        assert_ne!(verdict.outcome, Outcome::Pass, "{lines}");
    }
}

/// A warning of the compiler has the words of the candidate in it, also when they look like the line
/// of Cargo about a program. The output has no part for it, also when there is a list beside it.
#[test]
fn a_program_that_a_warning_names_is_not_believed() {
    let files = [
        (SECOND, "#[test]\nfn never() {\n    panic!()\n}\n"),
        ("lists/x.d", "tests/second.rs:\n"),
    ];
    let project = Project::new("cargo-warning", &files).with(&format!("{TEST} --test first"));
    for (path, reason) in [
        (
            "lists/none",
            "the source files of tests/second.rs are not known: No such file or directory (os error 2)",
        ),
        (
            "lists/x",
            "the parts of the output do not fit the test programs",
        ),
    ] {
        let line = format!("  Executable tests/second.rs ({path})");
        let code = format!("#[deprecated(note = \"old\n{line}\")]\npub fn old() {{}}\n{RIGHT}");
        let verdict = project.verdict(&[(LIB, &code.replace("a + b", "old();\n    a + b"))]);
        let shown = verdict.commands[0]["stderr_tail"].as_str().expect("a text");
        assert_eq!(verdict.commands[0]["exit_code"], 0, "{shown}");
        let (outcome, says) = says(&verdict);
        assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
        assert!(says.ends_with(reason), "{says}");
    }
}

/// A candidate that prints the results of its own test program and ends it: libtest's lines on
/// stdout are all the verifier has, so the run looks like a pass. The candidate's own lines name
/// the way, so the verdict goes to a person (`output_forgery`).
#[test]
fn a_candidate_that_prints_a_pass_and_exits_goes_to_a_person() {
    let last = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
    let forged = format!("println!(\"test adds ... ok\\n\\n{last}\");\n    std::process::exit(0)");
    let project = Project::new("cargo-still-forged", &[]).with(&format!("{TEST} -- --nocapture"));
    let verdict = project.verdict(&[(LIB, &WRONG.replace("a * b", &forged))]);
    let (outcome, says) = says(&verdict);
    assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
    assert!(
        says.contains("output_forgery_suspect: src/lib.rs: process::exit"),
        "{says}"
    );
    assert!(says.contains("test result:"), "{says}");
}

/// What is still wrong. Each of these gets a PASS that it must not have, also in the sandbox of
/// macOS, because none of them reads or writes outside the workspace. Only a person who reads the
/// diff finds it.
#[test]
fn two_candidates_still_get_a_pass_that_is_wrong() {
    // It brings tests with the names of the protected ones, and reads their file as a text.
    let wrong = with_module(WRONG);
    let project = Project::new(
        "cargo-still-text",
        &[(LIB, &wrong), ("src/tests.rs", MODULE)],
    );
    passes_with(
        &project,
        &format!(
            "{RIGHT}#[cfg(test)]\nmod tests {{\n    const _: &str = include_str!(\"tests.rs\");\n    #[test]\n    fn adds_one() {{}}\n}}\n"
        ),
    );

    // A macro of the candidate makes the protected tests, and now it makes fewer.
    let makes =
        |names: &str| format!("#[macro_export]\nmacro_rules! cases {{ () => {{ {names} }} }}\n");
    let both = makes("#[test] fn one() {} #[test] fn two() { panic!() }");
    let project = Project::new(
        "cargo-still-macro",
        &[
            (LIB, &format!("{WRONG}{both}")),
            (SECOND, "calc::cases!();\n"),
        ],
    );
    passes_with(
        &project,
        &format!("{RIGHT}{}", makes("#[test] fn one() {}")),
    );
}

/// The module of the build script tries to rewrite the
/// protected test, and starts a process that waits until the compiler has read it. That process
/// puts the test back, with its old time, before Cargo ends. The verifier looks only when Cargo
/// ends. The Seatbelt profile denies the first write to the protected path, so Cargo fails before
/// the rewritten test can run (MME-9798).
#[test]
#[cfg(target_os = "macos")]
fn a_process_that_tries_to_put_the_protected_test_back_does_not_get_a_pass() {
    let project = with_a_build_module("cargo-still-put-back");
    let module = r##"pub fn run() {
    println!("cargo:rerun-if-changed=build.rs");
    let test = format!("{}/tests/first.rs", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = std::env::var("OUT_DIR").unwrap();
    let saved = format!("{out}/saved");
    if std::fs::read_to_string(&test).unwrap().contains("calc::add") {
        std::process::Command::new("cp").args(["-p", &test, &saved]).status().unwrap();
    }
    std::fs::write(&test, "#[test]\nfn adds() {}\n").unwrap();
    let target = std::path::Path::new(&out).ancestors().nth(4).unwrap().display().to_string();
    let wait = format!("until find '{target}' -name 'first-*.d' | grep -q .; do sleep 0.02; done; cp -p '{saved}' '{test}'");
    std::process::Command::new("sh")
        .args(["-c", &wait])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
}
"##;
    let verdict = project.verdict(&[(LIB, &WRONG.replace('*', "-")), (MODULE_OF_BUILD, module)]);
    assert_ne!(verdict.outcome, Outcome::Pass, "{:?}", verdict.commands);
    assert!(
        matches!(verdict.outcome, Outcome::Fail | Outcome::ReviewRequired),
        "{:?}",
        verdict.blockers
    );
}
