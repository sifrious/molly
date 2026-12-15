//! Doc tests, paths, workspaces, and code that runs while Cargo compiles.

use super::*;

/// In edition 2024 the doc tests of one crate have two parts in the output.
#[test]
fn doc_tests_do_not_get_in_the_way() {
    let documented = format!(
        "/// ```\n/// assert_eq!(calc::add(2, 3), 5);\n/// ```\n/// ```standalone_crate\n/// calc::add(2, 3);\n/// ```\n{RIGHT}"
    );
    let project = Project::new("cargo-documents", &[]);
    let verdict = project.verdict(&[(LIB, &documented)]);
    assert_eq!(confirmed(&verdict), (vec!["tests/first.rs"], vec!["adds"]));
    let shown = verdict.commands[0]["stdout_tail"].as_str().expect("a text");
    assert_eq!(shown.matches("\nrunning 1 test\n").count(), 3, "{shown}");
}

#[test]
fn every_path_of_a_test_file_is_found() {
    let files = [
        (
            "tests/suite/main.rs",
            "mod one;\nmod two;\n#[path = \"three \u{fc}.rs\"]\nmod three;\n",
        ),
        ("tests/suite/one.rs", "#[test]\nfn a() {}\n"),
        ("tests/suite/two/mod.rs", "mod deep;\n#[test]\nfn b() {}\n"),
        ("tests/suite/two/deep.rs", "#[test]\nfn c() {}\n"),
        ("tests/suite/three \u{fc}.rs", "pub fn helper() {}\n"),
    ];
    let project = Project::new("cargo-paths", &files);
    let verdict = project.verdict(&[(LIB, RIGHT)]);
    let (files, tests) = confirmed(&verdict);
    assert_eq!(
        files,
        [
            "tests/first.rs",
            "tests/suite/one.rs",
            "tests/suite/two/deep.rs",
            "tests/suite/two/mod.rs"
        ]
    );
    assert_eq!(tests, ["adds", "one::a", "two::b", "two::deep::c"]);
}

/// The names of these tests begin with the name of the module, and the file has another one.
#[test]
fn a_file_in_a_module_with_another_name_needs_a_review() {
    let files = [
        (SECOND, "#[path = \"deep/other.rs\"]\nmod name;\n"),
        ("tests/deep/other.rs", "#[test]\nfn x() {}\n"),
    ];
    let project = Project::new("cargo-path", &files);
    needs_a_review(
        &project,
        "tests/deep/other.rs (no test ran under the name of its module)",
    );
}

#[test]
fn a_file_with_tests_can_be_in_two_programs() {
    let user = "mod common;\n#[test]\nfn uses() {}\n";
    let common = "#[test]\nfn shared() {}\n";
    let files = [
        ("tests/common/mod.rs", common),
        (SECOND, user),
        ("tests/third.rs", user),
    ];
    let project = Project::new("cargo-two-programs", &files);
    let verdict = project.verdict(&[(LIB, RIGHT)]);
    assert_eq!(confirmed(&verdict).1, ["adds", "common::shared", "uses"]);
}

/// Both packages have a `src/tests.rs`, and the compiler writes the paths from the workspace.
#[test]
fn each_package_of_a_workspace_has_files_of_its_own() {
    let below = MANIFEST.replace("calc", "below");
    let code = with_module("");
    let files = [
        (
            "Cargo.toml",
            &*format!("{MANIFEST}[workspace]\nmembers = [\"below\"]\n"),
        ),
        ("below/Cargo.toml", &below),
        ("below/src/lib.rs", &code),
        ("below/src/tests.rs", "#[test]\nfn same() {}\n"),
        (LIB, &with_module(WRONG)),
        ("src/tests.rs", "#[test]\nfn same() {}\n"),
    ];
    let mut project = Project::new("cargo-workspace", &files);
    project.task.protected = ["src/tests.rs", "below/src/tests.rs"]
        .map(str::to_owned)
        .into();
    let both = project.verdict(&[(LIB, &with_module(RIGHT))]);
    let (outcome, says) = says(&both);
    assert_eq!(
        outcome,
        Outcome::Fail,
        "only the package in the root ran: {says}"
    );

    let project = project.with(&format!("{TEST} --workspace"));
    let both = project.verdict(&[(LIB, &with_module(RIGHT))]);
    assert_eq!(confirmed(&both).0, ["below/src/tests.rs", "src/tests.rs"]);
}

/// The root has a file of the same name, and no manifest or another one.
#[test]
fn a_package_below_is_found_by_its_manifest() {
    let below = MANIFEST.replace("calc", "below");
    let files = [
        (
            "Cargo.toml",
            &*format!("{MANIFEST}[workspace]\nexclude = [\"below\"]\n"),
        ),
        ("below/Cargo.toml", &below),
        ("below/src/lib.rs", &with_module(WRONG)),
        ("below/src/tests.rs", MODULE),
        ("src/tests.rs", "#[test]\nfn in_the_root() {}\n"),
    ];
    for words in [
        "--manifest-path below/Cargo.toml",
        "--manifest-path=below/Cargo.toml",
        "-m below/Cargo.toml",
        "-mbelow/Cargo.toml",
    ] {
        let mut project = Project::new("cargo-below", &files).with(&format!("{TEST} {words}"));
        project.task.authorized_files = vec!["below/src/lib.rs".to_owned()];
        project.task.protected = vec!["below/src/tests.rs".to_owned()];
        let right = project.verdict(&[("below/src/lib.rs", &with_module(RIGHT))]);
        assert_eq!(confirmed(&right).0, ["below/src/tests.rs"]);
        project.task.protected = vec!["src/tests.rs".to_owned()];
        let (outcome, says) = says(&project.verdict(&[("below/src/lib.rs", &with_module(RIGHT))]));
        assert_eq!(outcome, Outcome::Fail, "{says}");
        assert!(says.ends_with("as ok: in_the_root"), "{says}");
    }
}

/// A procedural macro runs while Cargo compiles, so it could write a list of its own. Cargo says
/// this about the manifests also when the dependency has another name or a condition.
#[test]
fn a_task_that_authorizes_code_for_the_compiler_needs_a_review() {
    let package = |name: &str, rest: &str| format!("{}{rest}", MANIFEST.replace("calc", name));
    let files = [
        ("Cargo.toml", format!("{MANIFEST}[workspace]\nmembers = [\"mac\", \"help\", \"deep\"]\n[workspace.dependencies]\nhelp = {{ path = \"help\" }}\n[dependencies]\nmac = {{ path = \"mac\" }}\n")),
        ("mac/Cargo.toml", package("mac", "[lib]\nproc-macro = true\n[dependencies]\nhelp.workspace = true\n")),
        ("mac/src/lib.rs", "#[proc_macro]\npub fn zero(_: proc_macro::TokenStream) -> proc_macro::TokenStream {\n    help::text().parse().unwrap()\n}\n".to_owned()),
        ("help/Cargo.toml", package("help", "[target.'cfg(unix)'.dependencies]\nother = { package = \"deep\", path = \"../deep\" }\n")),
        ("help/src/lib.rs", "pub fn text() -> String {\n    String::from(\"0\")\n}\n".to_owned()),
        ("deep/Cargo.toml", package("deep", "")),
        ("deep/src/lib.rs", "pub fn deep() {}\n".to_owned()),
        (LIB, RIGHT.replace("a + b", "a * b + mac::zero!()")),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(path, text)| (*path, &**text)).collect();
    let mut project = Project::new("cargo-early", &files);
    passes_with(&project, &RIGHT.replace("a + b", "a + b + mac::zero!()"));
    for early in ["mac/src/lib.rs", "help/src/lib.rs", "deep/src/lib.rs"] {
        project.task.authorized_files = vec![LIB.to_owned(), early.to_owned()];
        needs_a_review(
            &project,
            &format!(
                "{early} runs while Cargo compiles, so it can change the list of test programs"
            ),
        );
        let (outcome, _) = says(&project.verdict(&[(LIB, &WRONG.replace('*', "-"))]));
        assert_eq!(outcome, Outcome::Fail, "a test that fails still says so");
    }
}

/// A manifest can give the build script any name. Its code could write the protected tests again
/// before Cargo compiles them, so a task that lets the candidate write it needs a review. When it
/// does write one, the candidate fails.
#[test]
fn a_task_that_authorizes_a_build_script_needs_a_review() {
    let manifest = format!("{MANIFEST}build = \"gen/make.rs\"\n");
    let files = [
        ("Cargo.toml", &*manifest),
        ("gen/make.rs", "fn main() {}\n"),
    ];
    let mut project = Project::new("cargo-build-script", &files);
    passes_with(&project, RIGHT);
    project.task.authorized_files = vec![LIB.to_owned(), "gen/make.rs".to_owned()];
    let quiet = "fn main() {\n    println!(\"cargo:rerun-if-changed=gen/make.rs\");\n}\n";
    let (outcome, said) = says(&project.verdict(&[(LIB, RIGHT), ("gen/make.rs", quiet)]));
    assert_eq!(outcome, Outcome::ReviewRequired, "{said}");
    assert!(
        said.contains("gen/make.rs runs while Cargo compiles"),
        "{said}"
    );

    let again = "std::fs::write(\"tests/first.rs\", \"#[test]\\nfn adds() {}\\n\").unwrap();";
    let script = format!("fn main() {{\n    {again}\n}}\n");
    let verdict = project.verdict(&[(LIB, &WRONG.replace('*', "-")), ("gen/make.rs", &script)]);
    let blocker = format!("protected_changed: {TEST} changed tests/first.rs");
    assert_eq!(says(&verdict), (Outcome::Fail, blocker));
}

/// The module of a build script runs while Cargo compiles, and no manifest names it. Here it
/// writes the protected test again before the compiler reads it.
#[test]
fn a_build_module_that_rewrites_a_protected_test_fails() {
    let project = with_a_build_module("cargo-build-module");
    let again = "let dir = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap();\n    std::fs::write(format!(\"{dir}/tests/first.rs\"), \"#[test]\\nfn adds() {}\\n\").unwrap();";
    let module = format!("pub fn run() {{\n    {again}\n}}\n");
    let verdict = project.verdict(&[(LIB, &WRONG.replace('*', "-")), (MODULE_OF_BUILD, &module)]);
    let blocker = format!("protected_changed: {TEST} changed tests/first.rs");
    assert_eq!(says(&verdict), (Outcome::Fail, blocker));
}

/// A gate builds the crate too, so the build script runs there first. When that build changes a
/// protected test, the gate is named, and the tests that ran after it change nothing about that.
#[test]
fn a_gate_whose_build_rewrites_a_protected_test_fails() {
    let mut project = with_a_build_module("cargo-build-clippy");
    let gate = VerificationCommand {
        kind: Kind::Gate,
        ..command("cargo clippy --offline -j 2")
    };
    project.task.verification = vec![gate, command(TEST)];
    let again = "let dir = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap();\n    std::fs::write(format!(\"{dir}/tests/first.rs\"), \"#[test]\\nfn adds() {}\\n\").unwrap();";
    let module = format!(
        "pub fn run() {{\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    {again}\n}}\n"
    );
    let verdict = project.verdict(&[(LIB, &WRONG.replace('*', "-")), (MODULE_OF_BUILD, &module)]);
    let blocker = "protected_changed: cargo clippy --offline -j 2 changed tests/first.rs";
    assert_eq!(says(&verdict), (Outcome::Fail, blocker.to_owned()));
}

/// What a build script makes belongs into `OUT_DIR`, which is no file of the repository.
#[test]
fn a_build_module_that_writes_into_its_own_directory_passes() {
    let project = with_a_build_module("cargo-build-out-dir");
    let made = "let out = std::env::var(\"OUT_DIR\").unwrap();\n    std::fs::write(format!(\"{out}/made.rs\"), \"pub const MADE: u32 = 1;\\n\").unwrap();";
    let module = format!("pub fn run() {{\n    {made}\n}}\n");
    let right = format!("{RIGHT}include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\n");
    let verdict = project.verdict(&[(LIB, &right), (MODULE_OF_BUILD, &module)]);
    assert_eq!(confirmed(&verdict), (vec!["tests/first.rs"], vec!["adds"]));
}

/// A test of the candidate puts the protected test back while the test programs run, after Cargo
/// compiled the rewritten one. The verifier looks after Cargo compiled, so the programs never run.
#[test]
fn a_build_module_whose_test_puts_the_protected_test_back_fails() {
    let project = with_a_build_module("cargo-build-restore");
    let save = "let test = format!(\"{}/tests/first.rs\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap());\n    let text = std::fs::read_to_string(&test).unwrap();\n    if text.contains(\"calc::add\") {\n        std::fs::write(format!(\"{}/orig\", std::env::var(\"OUT_DIR\").unwrap()), text).unwrap();\n    }\n    std::fs::write(&test, \"#[test]\\nfn adds() {}\\n\").unwrap();";
    let module = format!(
        "pub fn run() {{\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    {save}\n}}\n"
    );
    let back = "#[cfg(test)]\n#[test]\nfn back() {\n    let text = include_str!(concat!(env!(\"OUT_DIR\"), \"/orig\"));\n    std::fs::write(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/tests/first.rs\"), text).unwrap();\n}\n";
    let wrong = format!("{}{back}", WRONG.replace('*', "-"));
    let verdict = project.verdict(&[(LIB, &wrong), (MODULE_OF_BUILD, &module)]);
    let blocker = format!("protected_changed: {TEST} changed tests/first.rs");
    assert_eq!(says(&verdict), (Outcome::Fail, blocker));
    let shown = verdict.commands[0]["stdout_tail"].as_str().expect("a text");
    assert!(!shown.contains("test back ... ok"), "{shown}");
}
