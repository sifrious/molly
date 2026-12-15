//! Candidates for small Rust projects, verified with the real Cargo. The verifier reads three
//! outputs that Cargo and the compiler do not promise to keep: the list of test programs, the
//! source files beside each program, and the lines about each test. When one of them changes,
//! these tests fail.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use molly_verify::{
    Kind, Outcome, Request, Task, Verdict, VerificationCommand, git, scratch_dir, verify,
};

const MANIFEST: &str = "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
const WRONG: &str = "pub fn add(a: u32, b: u32) -> u32 {\n    a * b\n}\n";
const RIGHT: &str = "pub fn add(a: u32, b: u32) -> u32 {\n    a + b\n}\n";
const FIRST: &str = "#[test]\nfn adds() {\n    assert_eq!(calc::add(2, 3), 5);\n}\n";
const LIB: &str = "src/lib.rs";
const SECOND: &str = "tests/second.rs";
const TEST: &str = "cargo test --offline -j 2";

/// A project in a directory that is removed at the end of a test. The directory has a space and
/// an umlaut in its name, and so has every path that Cargo prints.
struct Project {
    root: PathBuf,
    base: String,
    task: Task,
    verdicts: Cell<usize>,
}

impl Project {
    /// A crate with the file that the candidate writes, a test of it, and these files.
    fn new(label: &str, files: &[(&str, &str)]) -> Self {
        let root = scratch_dir(label).join("gr\u{fc}n (1) x");
        let mut project = Self {
            root,
            base: String::new(),
            task: Task {
                id: "t".to_owned(),
                authorized_files: vec![LIB.to_owned()],
                protected: ["tests/**", "Cargo.toml"].map(str::to_owned).into(),
                required_tests: None,
                verification: vec![command(TEST)],
            },
            verdicts: Cell::new(0),
        };
        if files.iter().any(|(path, _)| *path == "src/tests.rs") {
            project.task.protected.push("src/tests.rs".to_owned());
        }
        let repo = project.repo();
        write(
            &repo,
            &[
                ("Cargo.toml", MANIFEST),
                (LIB, WRONG),
                ("tests/first.rs", FIRST),
            ],
        );
        write(&repo, files);
        let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
        let commit = ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "base"];
        for step in [
            &["init", "-q"][..],
            &["add", "-A"],
            &[&name[..], &commit].concat(),
        ] {
            git(&repo, step).expect("git");
        }
        let base = git(&repo, &["rev-parse", "HEAD"]).expect("git rev-parse");
        project.base = base.trim().to_owned();
        project
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    /// The verdict about a candidate that writes these files.
    fn verdict(&self, files: &[(&str, &str)]) -> Verdict {
        self.verdicts.set(self.verdicts.get() + 1);
        let scratch = self.root.join(format!("scratch-{}", self.verdicts.get()));
        std::fs::create_dir_all(&scratch).expect("create the scratch directory");
        write(&self.repo(), files);
        git(&self.repo(), &["add", "-A"]).expect("git add");
        let diff = git(&self.repo(), &["diff", "--cached"]).expect("git diff");
        git(&self.repo(), &["reset", "-q", "--hard"]).expect("git reset");
        verify(&Request {
            repo: &self.repo(),
            frozen_base: &self.base,
            candidate_base: &self.base,
            diff: diff.as_bytes(),
            task: &self.task,
            scratch: &scratch,
        })
    }

    /// The outcome for the right patch, with the blockers.
    fn says(&self) -> (Outcome, String) {
        says(&self.verdict(&[(LIB, RIGHT)]))
    }

    /// The same project with another command.
    fn with(mut self, words: &str) -> Self {
        self.task.verification = vec![command(words)];
        self
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.root.parent().expect("a parent"));
    }
}

fn says(verdict: &Verdict) -> (Outcome, String) {
    (verdict.outcome, verdict.blockers.join("\n"))
}

fn command(words: &str) -> VerificationCommand {
    VerificationCommand {
        cmd: words.split(' ').map(str::to_owned).collect(),
        timeout_s: 120,
        kind: Kind::Test,
    }
}

fn write(directory: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create a directory");
        std::fs::write(path, text).expect("write a file");
    }
}

/// What a PASS confirmed: its files and its tests.
fn confirmed(verdict: &Verdict) -> (Vec<&str>, Vec<&str>) {
    assert_eq!(says(verdict), (Outcome::Pass, String::new()));
    let detail = &verdict.checks.last().expect("a check")["detail"];
    let texts = |name: &str| {
        let list = detail[name].as_array().expect("a list");
        list.iter()
            .map(|text| text.as_str().expect("a text"))
            .collect()
    };
    (texts("files"), texts("protected_tests_confirmed"))
}

fn passes(label: &str, files: &[(&str, &str)]) {
    let project = Project::new(label, files);
    assert_eq!(project.says(), (Outcome::Pass, String::new()), "{files:?}");
}

/// The right patch gets no PASS, because this test did not run.
fn not_confirmed(label: &str, files: &[(&str, &str)], test: &str) {
    let (outcome, says) = Project::new(label, files).says();
    let blocker = format!(
        "tests_not_confirmed: {TEST} exited 0 but did not report these protected tests as ok: {test}"
    );
    assert_eq!((outcome, says), (Outcome::Fail, blocker), "{files:?}");
}

fn needs_a_review(project: &Project, reason: &str) {
    let (outcome, says) = project.says();
    assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
    assert!(
        says.starts_with("tests_unknown: ") && says.ends_with(reason),
        "{says}"
    );
}

/// Each way to write a test that nobody runs.
#[test]
fn an_ignored_test_gets_no_pass_however_it_is_written() {
    let ignored = "#[ignore]\nfn never() {}\n";
    for (number, text) in [
        format!("#[test]\n{ignored}"),
        format!("#[test]\n// slow\n{ignored}"),
        format!("#[test]\n/// slow\n{ignored}"),
        "#[test] #[ignore] fn never() {}\n".to_owned(),
        "#[test]\n#[ignore = \n    \"later\"]\nfn never() {}\n".to_owned(),
        "#[test]\n#[ignore]\npub(crate) fn never() {}\n".to_owned(),
        "macro_rules! t { ($n:ident) => { #[test] #[ignore] fn $n() {} } }\nt!(never);\n"
            .to_owned(),
    ]
    .iter()
    .enumerate()
    {
        not_confirmed(
            &format!("cargo-ignored-{number}"),
            &[(SECOND, text)],
            "never",
        );
    }
}

#[test]
fn a_test_in_a_file_that_nobody_compiles_gets_no_pass() {
    let file = "tests/deep/second.rs";
    let waits = "#[tokio::test]\nasync fn never() {}\n";
    not_confirmed("cargo-deep", &[(file, waits)], "never");
    let project = Project::new("cargo-deep-macro", &[(file, "t!(never);\n")]);
    needs_a_review(&project, "tests/deep/second.rs (it is in no test program)");
}

#[test]
fn a_right_patch_passes_with_a_text_that_looks_like_a_test() {
    let text = "const X: &str = \"\n#[test]\nfn not_a_test() {}\n\";\n#[test]\nfn real() {\n    assert!(X.len() > 1);\n}\n";
    passes("cargo-text", &[(SECOND, text)]);
    let more = "/*\n#[test]\nfn old() {}\n*/\n#[test]\n#[should_panic]\nfn boom() {\n    panic!()\n}\n#[test]\nfn r#match() {}\n";
    passes("cargo-more", &[(SECOND, more)]);
    let helper = "pub fn help() {}\n";
    let user = "mod common;\n#[test]\nfn uses() {\n    common::help();\n}\n";
    passes(
        "cargo-helper",
        &[("tests/common/mod.rs", helper), (SECOND, user)],
    );
    passes("cargo-unused", &[("tests/common/mod.rs", helper)]);
}

/// A crate with an attribute that makes a test, as `#[tokio::test]` does.
const MAC: [(&str, &str); 3] = [
    (
        "Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\nmembers = [\"mac\"]\n[dev-dependencies]\nmac = { path = \"mac\" }\n",
    ),
    (
        "mac/Cargo.toml",
        "[package]\nname = \"mac\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n",
    ),
    (
        "mac/src/lib.rs",
        "use proc_macro::TokenStream;\n#[proc_macro_attribute]\npub fn test(_: TokenStream, item: TokenStream) -> TokenStream {\n    let mut test: TokenStream = \"#[::core::prelude::v1::test]\".parse().unwrap();\n    test.extend(item);\n    test\n}\n",
    ),
];

#[test]
fn a_test_with_an_attribute_of_another_crate_can_pass() {
    let second = "#[mac::test]\nfn waits() {}\n";
    let project = Project::new("cargo-attribute", &[&MAC[..], &[(SECOND, second)]].concat());
    let verdict = project.verdict(&[(LIB, RIGHT)]);
    assert_eq!(
        confirmed(&verdict),
        (vec!["tests/first.rs", SECOND], vec!["adds", "waits"])
    );
    let second = "#[mac::test]\n#[ignore]\nfn waits() {}\n";
    let files = [&MAC[..], &[(SECOND, second)]].concat();
    not_confirmed("cargo-attribute-ignored", &files, "waits");
}

/// Two files of a project can have tests with the same names.
#[test]
fn a_test_counts_for_the_file_that_it_is_in() {
    let same = [(SECOND, FIRST)];
    passes("cargo-same", &same);
    let one = format!("{TEST} --test first");
    let project = Project::new("cargo-same-one", &same).with(&one);
    let (outcome, says) = project.says();
    assert_eq!(outcome, Outcome::Fail, "{says}");
    assert!(
        says.ends_with("did not report these protected tests as ok: adds"),
        "{says}"
    );
}

const MODULE: &str = "use super::*;\n#[test]\nfn adds_one() {\n    assert_eq!(add(2, 1), 3);\n}\n#[test]\nfn adds_two() {\n    assert_eq!(add(2, 2), 4);\n}\n";

fn with_module(code: &str) -> String {
    format!("{code}#[cfg(test)]\nmod tests;\n")
}

/// No sign of a test is in this file, so the command alone would be a PASS.
#[test]
fn a_required_file_needs_a_test_that_ran() {
    let made = with_macro(WRONG);
    let hidden = "mod deep {\n    calc::cases!(made);\n}\n";
    let mut project = Project::new("cargo-required", &[(LIB, &made), (SECOND, hidden)]);
    project.task.required_tests = Some(vec!["tests/first.rs".to_owned(), SECOND.to_owned()]);
    let right = with_macro(RIGHT);
    let all = project.verdict(&[(LIB, &right)]);
    assert_eq!(confirmed(&all).1, ["adds", "deep::made"]);
    let project = project.with(&format!("{TEST} --test first"));
    let (outcome, says) = says(&project.verdict(&[(LIB, &right)]));
    assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
    assert_eq!(
        says,
        "required_tests_not_run: tests/second.rs (no command reported a test in it)"
    );
}

/// A library with a macro that makes one test.
fn with_macro(code: &str) -> String {
    format!(
        "{code}#[macro_export]\nmacro_rules! cases {{\n    ($n:ident) => {{\n        #[test]\n        fn $n() {{}}\n    }};\n}}\n"
    )
}

/// A filter chooses the tests by their names, and the module is a part of each name.
#[test]
fn a_filter_has_to_choose_every_test_of_the_file() {
    let wrong = with_module(WRONG);
    let files = [(LIB, &*wrong), ("src/tests.rs", MODULE)];
    let right = with_module(RIGHT);
    let module = |label: &str, words: &str| {
        let mut project = Project::new(label, &files).with(&format!("{TEST} {words}"));
        project.task.required_tests = Some(vec!["src/tests.rs".to_owned()]);
        project.verdict(&[(LIB, &right)])
    };
    let all = module("cargo-filter", "--lib tests::");
    let tests = vec!["tests::adds_one", "tests::adds_two"];
    assert_eq!(confirmed(&all), (vec!["src/tests.rs"], tests));

    for (label, words) in [
        ("cargo-filter-name", "--lib adds_one"),
        ("cargo-filter-skip", "--lib tests:: -- --skip adds_two"),
        ("cargo-filter-exact", "--lib -- --exact tests::adds_one"),
    ] {
        let (outcome, says) = says(&module(label, words));
        assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
        assert!(
            says.ends_with("src/tests.rs (tests left out in its program: 1)"),
            "{says}"
        );
    }
}

/// The candidate writes the file again and forgets the tests in it, or brings its own.
#[test]
fn a_candidate_that_takes_the_protected_tests_out_gets_no_pass() {
    let wrong = with_module(WRONG);
    let project = Project::new(
        "cargo-taken-out",
        &[(LIB, &wrong), ("src/tests.rs", MODULE)],
    );
    let own = format!(
        "{RIGHT}#[cfg(test)]\nmod tests {{\n    #[test]\n    fn adds_one() {{}}\n    #[test]\n    fn adds_two() {{}}\n}}\n"
    );
    for code in [RIGHT, &own] {
        let (outcome, says) = says(&project.verdict(&[(LIB, code)]));
        assert_eq!(outcome, Outcome::Fail, "{says}");
        assert!(says.ends_with("as ok: adds_one, adds_two"), "{says}");
    }
}

#[test]
fn a_test_for_another_machine_needs_a_review() {
    let one = "#[test]\n#[cfg(windows)]\nfn there() {}\n#[test]\nfn here() {}\n";
    let project = Project::new("cargo-condition", &[(SECOND, one)]);
    needs_a_review(&project, "tests/second.rs (no test program has there)");
    let all = "#![cfg(windows)]\n#[test]\nfn there() {}\n";
    let project = Project::new("cargo-condition-all", &[(SECOND, all)]);
    needs_a_review(
        &project,
        "tests/second.rs (no test ran under the name of its module)",
    );
}

/// A `harness = false` program and the doc tests alone say nothing about each test.
#[test]
fn a_run_whose_tests_nobody_can_name_needs_a_review() {
    let manifest =
        format!("{MANIFEST}[[test]]\nname = \"own\"\npath = \"own/main.rs\"\nharness = false\n");
    let own = [
        ("Cargo.toml", &*manifest),
        ("own/main.rs", "fn main() {}\n"),
    ];
    let project = Project::new("cargo-harness", &own);
    needs_a_review(
        &project,
        "the parts of the output do not fit the test programs",
    );

    let project = Project::new("cargo-only-doc", &[]).with("cargo test --offline --doc");
    needs_a_review(&project, "Cargo does not list doc tests");
}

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
/// before Cargo compiles them.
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
    let again = "std::fs::write(\"tests/first.rs\", \"#[test]\\nfn adds() {}\\n\").unwrap();";
    let script = format!("fn main() {{\n    {again}\n}}\n");
    let (outcome, says) =
        says(&project.verdict(&[(LIB, &WRONG.replace('*', "-")), ("gen/make.rs", &script)]));
    assert_eq!(outcome, Outcome::ReviewRequired, "{says}");
    assert!(
        says.contains("gen/make.rs runs while Cargo compiles"),
        "{says}"
    );
}

fn passes_with(project: &Project, code: &str) {
    assert_eq!(
        says(&project.verdict(&[(LIB, code)])),
        (Outcome::Pass, String::new())
    );
}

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

/// What is still wrong. Each of these gets a PASS that it must not have, and only a sandbox or a
/// person who reads the diff finds it (MME-7375).
#[test]
fn three_candidates_still_get_a_pass_that_is_wrong() {
    // It prints the results of its own test program and ends it.
    let last = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
    let forged = format!("println!(\"test adds ... ok\\n\\n{last}\");\n    std::process::exit(0)");
    let project = Project::new("cargo-still-forged", &[]).with(&format!("{TEST} -- --nocapture"));
    passes_with(&project, &WRONG.replace("a * b", &forged));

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
