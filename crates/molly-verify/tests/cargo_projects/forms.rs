//! How a test is written, and where it is.

use super::*;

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
