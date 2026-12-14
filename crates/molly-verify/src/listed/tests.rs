use super::*;

/// What `cargo test --no-run` prints about these programs.
fn printed(programs: &[(&str, &str)]) -> String {
    let mut text = "   Compiling calc v0.1.0 (/repo)\n    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.25s\n".to_owned();
    for (name, path) in programs {
        text.push_str(&format!("  Executable {name} ({path})\n"));
    }
    text
}

#[test]
fn cargo_names_each_program_with_its_path() {
    let programs = [
        ("unittests src/lib.rs", "/target/debug/deps/calc-1"),
        ("tests/arith.rs", "/target/debug/deps/arith-2"),
        ("tests/a b/own.rs", "/tar get/\u{fc}/own-3"),
        ("tests/c.rs", "/target (1)/c-4"),
    ];
    assert_eq!(executables(&printed(&programs)), programs);
    for other in [
        "",
        "Executable\n",
        "Executable tests/arith.rs\n",
        "Executable tests/arith.rs (/target/arith\n",
        "     Running tests/arith.rs (/target/arith)\n",
        "warning: Executable tests/arith.rs (/target/arith)\n",
    ] {
        assert_eq!(executables(other), [], "{other}");
    }
}

/// What the compiler writes about a program with these files.
fn list_of(files: &[&str]) -> String {
    let files: Vec<String> = files.iter().map(|file| file.replace(' ', "\\ ")).collect();
    let all = files.join(" ");
    let mut text = format!("/target/a-1.d: {all}\n\n/target/a-1: {all}\n\n");
    for file in &files {
        text.push_str(&format!("{file}:\n"));
    }
    format!("{text}\n# env-dep:CARGO_PKG_NAME=calc\n# env-dep:NO_SUCH\n")
}

#[test]
fn the_compiler_gives_each_source_file_a_line() {
    let files = [
        "src/lib.rs",
        "src/a/tests.rs",
        "tests/a b/\u{fc} c.rs",
        "src/../shared/./x.rs",
        "/elsewhere/y.rs",
    ];
    let read = sources(&list_of(&files), Path::new(""));
    let plain = [
        "src/lib.rs",
        "src/a/tests.rs",
        "tests/a b/\u{fc} c.rs",
        "shared/x.rs",
        "elsewhere/y.rs",
    ];
    assert_eq!(read, plain);
    assert_eq!(sources("", Path::new("")), Vec::<String>::new());
    assert_eq!(sources("src/lib.rs\n", Path::new("")), Vec::<String>::new());
}

/// The workspace of Cargo can be a directory of the repository, and a file outside of it can be
/// in a program.
#[test]
fn the_paths_begin_at_the_workspace_of_cargo() {
    let list = list_of(&["src/lib.rs", "../shared/x.rs"]);
    assert_eq!(
        sources(&list, Path::new("rust/calc")),
        ["rust/calc/src/lib.rs", "rust/shared/x.rs"]
    );
}
