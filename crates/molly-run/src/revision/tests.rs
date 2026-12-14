//! Which commits a run can work on, and which of their files.

use serde_json::json;

use super::*;

mod commit;
mod source;

const ID: &str = "0123456789abcdef0123456789abcdef01234567";

/// Why a task with this revision and this command is refused.
fn refused(revision: Option<&str>, program: &str) -> Option<String> {
    let task = json!({
        "id": "t", "title": "t", "description": "t", "repo": "r", "revision": revision,
        "symbols": [], "acceptance": [], "authorized_files": ["src/lib.rs"], "protected": [],
        "verification": [
            {"cmd": ["cargo", "test"], "timeout_s": 1},
            {"cmd": [program, "tests"], "timeout_s": 1},
        ],
    });
    problem(&serde_json::from_value(task).expect("a task"))
}

#[test]
fn a_revision_is_the_full_id_of_a_commit() {
    let long = "a".repeat(64);
    for revision in [None, Some(ID), Some(long.as_str())] {
        assert_eq!(refused(revision, "cargo"), None, "{revision:?}");
    }
    let (upper, not_hex) = (ID.to_uppercase(), ID.replace('0', "g"));
    let (line, other) = (format!("{ID}\n"), ["a".repeat(39), "a".repeat(41)]);
    for name in [
        "main",
        "v1",
        "HEAD",
        "HEAD~1",
        "0123456",
        "",
        &upper,
        &not_hex,
        &line,
        &other[0],
        &other[1],
        &format!("{long}a"),
        "ü".repeat(20).as_str(),
    ] {
        assert_eq!(
            refused(Some(name), "cargo"),
            Some(format!(
                "revision is {name}. Give the full id of a commit, 40 or 64 characters of 0-9 and a-f, because a name can mean another commit tomorrow. This prints the id: git rev-parse '{name}^{{commit}}'"
            ))
        );
    }
}

/// `composer install` makes `vendor/`, and Git ignores it. So no commit has it.
#[test]
fn a_commit_has_no_programs_of_composer() {
    for program in ["vendor/bin/pest", "vendor/bin/pint"] {
        assert_eq!(
            refused(Some(ID), program),
            Some(format!(
                "verification runs {program}, and a commit does not have the packages that Composer installs. Leave out revision, and give the task a copy of the repository with its vendor/."
            ))
        );
        assert_eq!(refused(None, program), None, "a copy can have them");
    }
    assert_eq!(refused(Some(ID), "composer"), None);
    let name_first = refused(Some("main"), "vendor/bin/pest").expect("refused");
    assert!(name_first.starts_with("revision is main. "), "{name_first}");
}

/// What Git says about a commit with these files: a kind and a path for each of them.
fn listing(files: &[(&str, &str)]) -> String {
    let line = |(kind, path): &(&str, &str)| {
        let (mode, object) = match *kind {
            "file" => ("100644", "blob"),
            "program" => ("100755", "blob"),
            "link" => ("120000", "blob"),
            "submodule" => ("160000", "commit"),
            other => panic!("{other}"),
        };
        format!("{mode} {object} {ID}\t{path}\0")
    };
    files.iter().map(line).collect()
}

/// The rules of the copy of a directory, see `workspace/tests.rs`.
#[test]
fn a_commit_goes_without_its_dotenv_files_and_its_build_output() {
    let out = [
        ("file", ".env"),
        ("link", "app/.env"),
        ("file", "app/config/.env"),
        ("file", "src/target/deep/a.rs"),
        ("program", "target/debug/a"),
        ("link", "target/latest"),
        ("submodule", "target/other"),
        ("file", "packages/vendor/target/a.rs"),
        ("file", "vendor/acme/.env"),
        ("link", "vendor/acme/local"),
        ("link", "vendor/bin"),
    ];
    let kept = [
        ("file", ".env.example"),
        ("file", ".env/a.rs"),
        ("file", "a\tb\nc.rs"),
        ("program", "bin/run"),
        ("file", "src/target.rs"),
        ("file", "src/target"),
        ("file", "src/targets/a.rs"),
        ("file", "src/ü/a.rs"),
        ("file", "vendor/acme/target/a.php"),
        ("file", "vendor/target/a.php"),
    ];
    let mut files = [&out[..], &kept[..]].concat();
    files.sort_by_key(|(_, path)| *path);
    let mut expected = out.map(|(_, path)| path.to_owned());
    expected.sort();
    assert_eq!(paths_left_out(&listing(&files)), Ok(expected.to_vec()));
    assert_eq!(paths_left_out(&listing(&kept)), Ok(Vec::new()));
    assert_eq!(paths_left_out(""), Ok(Vec::new()));
}

/// A run copies neither from a directory.
#[test]
fn a_link_or_a_submodule_refuses_the_commit() {
    for path in ["up", "src/up", "vendor", "target", "packages/vendor/acme"] {
        let files = [("file", ".env"), ("link", path), ("link", "z")];
        assert_eq!(
            paths_left_out(&listing(&files)),
            Err(format!(
                "{path} is a link in this commit, and a run works without links. Leave out revision, and give the task a copy of the repository without it."
            ))
        );
    }
    for path in ["module", "a/module", "vendor/module", "target"] {
        let files = [("file", ".env"), ("submodule", path), ("link", "z")];
        assert_eq!(
            paths_left_out(&listing(&files)),
            Err(format!(
                "{path} is a submodule in this commit, and its files are in another repository. Leave out revision, and give the task a copy of the repository without it."
            ))
        );
    }
}
