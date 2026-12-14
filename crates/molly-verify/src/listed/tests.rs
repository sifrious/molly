use super::*;
use crate::testing::write;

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
    format!("{text}\n# env-dep:CARGO_PKG_NAME=calc\n# env-dep:NO_SUCH\n# env-dep:NOTE=a:\n")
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

/// A directory for the lists of the compiler. Removed at the end of a test.
struct Place(std::path::PathBuf);

impl Place {
    fn new(label: &str, lists: &[(&str, &str)]) -> Self {
        let place = Self(crate::scratch_dir(label));
        std::fs::create_dir_all(&place.0).expect("create a directory");
        for (name, text) in lists {
            write(&place.0.join(name), text);
        }
        place
    }

    fn listed(&self, programs: &[(&str, &str)]) -> Result<Vec<Vec<String>>, String> {
        listed(&printed(programs), &self.0, Path::new(""))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_source_files_of_each_program_are_read_in_the_order_of_cargo() {
    let lib = list_of(&["src/lib.rs", "src/tests.rs"]);
    let odd = list_of(&["tests/a b.rs"]);
    let place = Place::new(
        "listed",
        &[("target/lib-1.d", &lib), ("tar get/\u{fc}-2.d", &odd)],
    );
    let absolute = place.0.join("tar get/\u{fc}-2");
    let absolute = absolute.to_string_lossy();
    assert_eq!(
        place.listed(&[
            ("tests/a b.rs", &absolute),
            ("unittests src/lib.rs", "target/lib-1")
        ]),
        Ok(vec![
            vec!["tests/a b.rs".to_owned()],
            vec!["src/lib.rs".to_owned(), "src/tests.rs".to_owned()]
        ])
    );
}

/// Each text that is missing or that says something else is an error with words.
#[test]
fn a_program_whose_source_files_nobody_knows_is_an_error() {
    let lists = [
        ("lib-1.d", list_of(&["src/lib.rs"])),
        ("empty-2.d", String::new()),
        ("other-3.d", "other-3: src/lib.rs\n".to_owned()),
    ];
    let lists: Vec<(&str, &str)> = lists.iter().map(|(name, text)| (*name, &**text)).collect();
    let place = Place::new("listed-unknown", &lists);
    let lib = ("unittests src/lib.rs", "lib-1");
    assert!(place.listed(&[lib]).is_ok());

    let none = "the source files of tests/a.rs are not known: the list of the compiler names none";
    for path in ["empty-2", "other-3"] {
        assert_eq!(
            place.listed(&[lib, ("tests/a.rs", path)]),
            Err(none.to_owned())
        );
    }
    let missing = place.listed(&[("tests/a.rs", "no-4"), lib]);
    let missing = missing.expect_err("no such list");
    assert!(
        missing.starts_with("the source files of tests/a.rs are not known: No such file"),
        "{missing}"
    );
    assert_eq!(
        place.listed(&[]),
        Err("Cargo named no test program".to_owned())
    );
}
