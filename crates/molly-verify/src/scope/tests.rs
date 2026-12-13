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
            Err(vec![format!("protected_changed: {file}")])
        );
    });
}

#[test]
fn protected_files_that_git_cannot_list_are_not_unchanged() {
    let mut repository = Repository::new("no-base", &[("tests/a.php", "a")]);
    repository.task.protected = vec!["tests/**".to_owned()];
    repository.base = "0123456789012345678901234567890123456789".to_owned();
    let blockers = repository
        .request(|request| protected_changes(request, request.scratch))
        .expect_err("no such base");
    assert_eq!(blockers.len(), 1);
    assert!(blockers[0].starts_with("ls_tree: "), "{blockers:?}");
}
