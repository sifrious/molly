use std::fs::Permissions;
use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;
use crate::checkout::Checkout;
use crate::testing::{Repository, write};

#[test]
fn modes_are_octal_and_leading_zeros_do_not_hide_a_symlink() {
    assert_eq!(parse_mode("120000"), Some(0o120_000));
    assert_eq!(parse_mode("0120000"), Some(0o120_000));
    assert_eq!(parse_mode("00120000"), Some(0o120_000));
    assert_eq!(parse_mode("12000x"), None);
    assert!(refused_mode_line("new file mode 0120000").is_some());
    assert!(refused_mode_line("new file mode 00120000").is_some());
    assert!(refused_mode_line("new mode 160000").is_some());
    assert!(refused_mode_line("index 0000000..1234567 0120000").is_some());
    assert!(refused_mode_line("new file mode 100644").is_none());
    assert!(refused_mode_line("new file mode 0100755").is_none());
}

/// A name that only begins like the directory is not in it.
#[test]
fn a_pattern_matches_one_file_or_all_below_a_directory() {
    for (pattern, path, expected) in [
        ("tests/**", "tests/a.rs", true),
        ("tests/**", "tests/deep/a.rs", true),
        ("tests/**", "tests.rs", false),
        ("tests/**", "tests2/a.rs", false),
        ("tests/**", "src/tests/a.rs", false),
        ("tests/a.rs", "tests/a.rs", true),
        ("tests/a.rs", "tests/a.rs.snap", false),
        ("tests", "tests/a.rs", false),
        ("tests/*.rs", "tests/a.rs", false),
    ] {
        assert_eq!(matches(pattern, path), expected, "{pattern} {path}");
    }
}

/// Molly asks this about the paths of a task too, before a run writes to one.
#[test]
fn a_path_with_anything_but_names_in_it_leaves_the_repository() {
    for path in [
        "/etc/hosts",
        "..",
        "../notes.rs",
        "src/../../notes.rs",
        "src/../src/lib.rs",
        "./src/lib.rs",
    ] {
        assert!(escapes(path), "{path}");
    }
    for path in [
        "src/lib.rs",
        "tests/**",
        ".github/x.yml",
        "src/..rs",
        "a..b",
    ] {
        assert!(!escapes(path), "{path}");
    }
}

#[test]
fn build_control_files_are_recognized_at_any_depth() {
    for path in [
        "build.rs",
        "crates/x/build.rs",
        "Cargo.toml",
        ".cargo/config.toml",
        ".cargo/config",
        "rust-toolchain.toml",
        ".gitattributes",
        ".git/hooks/pre-commit",
        ".git",
        "crates/x/.GIT/config",
        ".github/workflows/x.yml",
        "docs/.gitlab/x.md",
        "BUILD.RS",
    ] {
        assert!(is_build_control(path), "{path}");
    }
    assert!(!is_build_control("src/lib.rs"));
}

/// rustfmt and clippy read these files from the folder of a source file and from every
/// folder above it, so a candidate could turn a gate off with one.
#[test]
fn the_settings_of_rustfmt_and_clippy_are_refused_even_when_authorized() {
    for path in [
        "rustfmt.toml",
        ".rustfmt.toml",
        "clippy.toml",
        ".clippy.toml",
        "crates/x/rustfmt.toml",
        "crates/x/src/.clippy.toml",
        "RustFmt.toml",
    ] {
        let task = Task {
            id: "t".to_owned(),
            authorized_files: vec![path.to_owned()],
            protected: Vec::new(),
            required_tests: None,
            verification: Vec::new(),
        };
        assert_eq!(
            path_blockers(&[path.to_owned()], &task),
            [format!("build_control_path: {path}")]
        );
    }
    for path in ["src/rustfmt.rs", "clippy.toml.md", "docs/clippy.md"] {
        assert!(!is_build_control(path), "{path}");
    }
}

/// These files say which packages are loaded, which tests PHPUnit and Pest run, and what Pint
/// looks at. A candidate that writes one of them decides about its own verification.
#[test]
fn the_files_that_direct_the_php_tools_are_refused_even_when_authorized() {
    for path in [
        "composer.json",
        "composer.lock",
        "phpunit.xml",
        "phpunit.xml.dist",
        "phpunit.dist.xml",
        "pint.json",
        "tests/Pest.php",
        "vendor/autoload.php",
        "vendor/bin/pest",
        "vendor/laravel/pint/src/Rule.php",
        "packages/shop/composer.lock",
        "packages/shop/phpunit.xml",
        "packages/shop/pint.json",
        "packages/shop/tests/Pest.php",
        "Tests/pest.php",
        "PHPUnit.xml",
        "Vendor/autoload.php",
    ] {
        let task = Task {
            id: "t".to_owned(),
            authorized_files: vec![path.to_owned()],
            protected: Vec::new(),
            required_tests: None,
            verification: Vec::new(),
        };
        assert_eq!(
            path_blockers(&[path.to_owned()], &task),
            [format!("build_control_path: {path}")]
        );
    }
    for path in [
        "resources/views/vendor/mail/button.blade.php",
        "packages/shop/vendor/a.php",
        "vendor",
        "vendors/a.php",
        "src/Pest.php",
        "tests/Unit/Pest.php",
        "tests/Pest.php.md",
        "tests/Pest/CalcTest.php",
        "tests/TestCase.php",
        "src/composer.php",
        "docs/phpunit.xml.md",
        "src/pint.json.php",
    ] {
        assert!(!is_build_control(path), "{path}");
    }
}

/// Git writes a name with an umlaut in quotes, unless it is asked not to.
#[test]
fn a_protected_file_with_an_umlaut_in_its_name_is_compared_too() {
    let file = "tests/\u{dc}berTest.php";
    let mut repository = Repository::new("umlaut", &[(file, "as it was"), ("a.php", "a")]);
    repository.task.protected = vec!["tests/**".to_owned()];
    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        assert_eq!(protected_changes(request, workspace.path()), Ok(1));
        write(&workspace.path().join(file), "altered");
        assert_eq!(
            protected_changes(request, workspace.path()),
            Err(Stop::fail(vec![format!("protected_changed: {file}")]))
        );
    });
}

/// A commit that no repository has.
const NOWHERE: &str = "0123456789012345678901234567890123456789";

/// The check stopped because Git gave `step` no answer, and it says so about nothing else.
fn not_run<T: std::fmt::Debug>(result: Result<T, Stop>, step: &str) {
    let stop = result.expect_err(step);
    assert_eq!(stop.outcome, crate::Outcome::NotRun, "{stop:?}");
    assert_eq!(stop.blockers.len(), 1, "{stop:?}");
    let error = stop.blockers[0].strip_prefix(step).expect("the step");
    assert!(error.len() > ": ".len(), "{stop:?}");
}

/// Nothing here is the fault of a candidate.
#[test]
fn a_tree_that_git_says_nothing_about_gives_no_verdict() {
    let repository = Repository::new("no-answer", &[("a.php", "a")]);
    repository.request(|request| {
        not_run(tree_scope(request, request.scratch), "git_add");

        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        let other = Request {
            frozen_base: NOWHERE,
            ..request.clone()
        };
        not_run(tree_scope(&other, workspace.path()), "diff_raw");
        let other = Request {
            repo: request.scratch,
            ..request.clone()
        };
        not_run(tree_scope(&other, workspace.path()), "ls_tree");

        let closed = workspace.path().join("closed");
        std::fs::create_dir(&closed).expect("a directory");
        let mode = |mode| std::fs::set_permissions(&closed, Permissions::from_mode(mode));
        mode(0o000).expect("nobody reads it");
        let result = tree_scope(request, workspace.path());
        mode(0o755).expect("it can be deleted");
        assert_eq!(result, Err(Stop::not_run("tree_unreadable", "closed")));
    });
}

#[test]
fn protected_files_that_git_does_not_show_are_neither_changed_nor_unchanged() {
    let files = [("tests/a.php", "a"), ("tests/b.php", "b")];
    let mut repository = Repository::new("no-show", &files);
    repository.task.protected = vec!["tests/**".to_owned()];
    repository.request(|request| {
        let other = Request {
            frozen_base: NOWHERE,
            ..request.clone()
        };
        not_run(protected_changes(&other, request.scratch), "ls_tree");

        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        let name = git(request.repo, &["rev-parse", "HEAD:tests/a.php"]).expect("a name");
        let (directory, file) = name.trim().split_at(2);
        let objects = request.repo.join(".git/objects");
        std::fs::remove_file(objects.join(directory).join(file)).expect("the object");
        not_run(protected_changes(request, workspace.path()), "show");

        // What was found decides, and the rest of the answer stays away.
        write(&workspace.path().join("tests/b.php"), "altered");
        assert_eq!(
            protected_changes(request, workspace.path()),
            Err(Stop::fail(vec!["protected_changed: tests/b.php".into()]))
        );
    });
}

/// The candidate did not make it, so there is nothing to repair. The verifier does not follow a
/// link, so it has no other answer either.
#[test]
fn a_link_of_the_base_gives_no_verdict_and_a_link_of_the_candidate_is_refused() {
    let mut repository = Repository::new("links", &[("a.php", "a")]);
    symlink("..", repository.path().join("up")).expect("a link");
    repository.base = repository.commit(&[]);
    let allowed = ["a.php", "up", "new"];
    repository.task.authorized_files = allowed.map(str::to_owned).to_vec();

    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        let at = |name: &str| workspace.path().join(name);
        let scope = || tree_scope(request, workspace.path());
        write(&at("a.php"), "b");
        assert_eq!(scope(), Err(Stop::not_run("symlink_in_base", "up")));

        symlink("..", at("new")).expect("a link");
        let refused = |path: &str| {
            let mode = format!("mode_refused: symlink 120000 {path}");
            Err(Stop::fail(vec![mode, format!("symlink: {path}")]))
        };
        assert_eq!(scope(), refused("new"));
        std::fs::remove_file(at("new")).expect("remove");

        std::fs::remove_file(at("up")).expect("remove");
        symlink("/etc", at("up")).expect("a link");
        assert_eq!(scope(), refused("up"));

        // The task may write this path, so the candidate may take the link away.
        std::fs::remove_file(at("up")).expect("remove");
        assert_eq!(scope(), Ok(vec!["a.php".to_owned(), "up".to_owned()]));
    });
}

/// Names that Git writes in quotes, and one with a space. In the second name the letter with the
/// dots is two characters, as a commit from another computer can have it.
const NAMES: [&str; 5] = [
    "docs/gr\u{fc}n.md",
    "docs/mu\u{308}de.md",
    "docs/a b.md",
    "docs/a\"b.md",
    "docs/a\nb.md",
];

#[test]
fn a_file_of_the_base_is_in_scope_whatever_its_name() {
    let mut repository = Repository::new("names", &[("a.php", "a")]);
    repository.base = repository.commit(&NAMES.map(|name| (name, "as it was")));
    repository.task.authorized_files = vec!["a.php".to_owned()];
    repository.request(|request| {
        let workspace = Checkout::new(request, "workspace").expect("a workspace");
        write(&workspace.path().join("a.php"), "b");
        assert_eq!(
            tree_scope(request, workspace.path()),
            Ok(vec!["a.php".to_owned()])
        );
    });
}

#[test]
fn a_file_that_the_base_does_not_have_is_refused_whatever_its_name() {
    for name in NAMES {
        let repository = Repository::new("stray", &[("a.php", "a")]);
        repository.request(|request| {
            let workspace = Checkout::new(request, "workspace").expect("a workspace");
            write(&workspace.path().join(name), "new");
            assert_eq!(
                tree_scope(request, workspace.path()),
                Err(Stop::fail(vec![format!("unauthorized_path: {name}")]))
            );
        });
    }
}

/// Which paths a patch touches is nothing that this text can say. Git says it.
#[test]
fn the_text_of_a_patch_is_refused_for_a_mode_or_for_binary_content_alone() {
    let plain =
        "diff --git a/../a b.rs b/tests/c.rs\nold mode 100644\nnew mode 100755\nrename to d.rs\n";
    assert!(refused_lines(plain.as_bytes()).is_empty());
    assert!(refused_lines(b"hello").is_empty());

    let refused = [
        "index 1234567..89abcde 120000",
        "GIT binary patch",
        "Binary files a/x and b/x differ",
        "Binary files a/y and b/y differ",
        "new file mode 160000",
    ];
    assert_eq!(
        refused_lines(format!("{plain}{}\n", refused.join("\n")).as_bytes()),
        [
            "mode_refused: symlink 120000 (index 1234567..89abcde 120000)",
            "binary_patch",
            "mode_refused: gitlink 160000 (new file mode 160000)",
        ]
    );
}

#[test]
fn a_text_that_git_finds_no_patch_in_does_not_apply() {
    let repository = Repository::new("no-patch", &[("a.php", "a")]);
    let patch = repository.scratch().join("patch");
    write(&patch, "hello\n");
    let why = numstat_paths(&repository.path(), &patch.to_string_lossy()).expect_err("no patch");
    assert_eq!(why.blockers.len(), 1);
    assert!(
        why.blockers[0].starts_with("does_not_apply: error: "),
        "{why:?}"
    );
}

/// Git can be gone between two commands. Then nobody has looked at the patch.
#[test]
fn a_patch_does_not_apply_only_when_git_says_so() {
    let no = GitError::Refused("error: patch failed: a.php:1".to_owned());
    let why = vec!["does_not_apply: error: patch failed: a.php:1".to_owned()];
    assert_eq!(does_not_apply(no), Stop::fail(why));
    let gone = GitError::NoAnswer("No such file or directory".to_owned());
    let why = Stop::not_run("git_apply", "No such file or directory");
    assert_eq!(does_not_apply(gone), why);
}

/// The old name is in the tree that [`tree_scope`] looks at, not here.
#[test]
fn git_names_the_new_path_of_a_move_and_every_other_path() {
    let repository = Repository::new("moves", &[("a.php", "a\n"), ("b.php", "b\n")]);
    let patch = repository.scratch().join("patch");
    let moved = "diff --git a/a.php b/d e.php\nsimilarity index 100%\nrename from a.php\nrename to d e.php\n";
    let written = "diff --git a/b.php b/b.php\n--- a/b.php\n+++ b/b.php\n@@ -1 +1 @@\n-b\n+c\n";
    write(&patch, &format!("{moved}{written}"));
    assert_eq!(
        numstat_paths(&repository.path(), &patch.to_string_lossy()),
        Ok(vec!["d e.php".to_owned(), "b.php".to_owned()])
    );
}
