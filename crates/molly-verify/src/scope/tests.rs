use super::*;

mod tree;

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

/// These files say which modules Go builds, and `vendor/` of a module can be in any directory.
#[test]
fn the_files_that_direct_go_are_recognized_at_any_depth() {
    for path in [
        "go.mod",
        "go.sum",
        "go.work",
        "go.work.sum",
        "tools/go.mod",
        "tools/GO.SUM",
        "tools/vendor/modules.txt",
        "tools/vendor/example.com/a/a.go",
        "tools/vendor/example.com/a/a_arm64.s",
    ] {
        assert!(is_build_control(path), "{path}");
    }
    for path in [
        "go.go",
        "calc/go_mod.go",
        "docs/go.mod.md",
        "modules.txt",
        "vendors/a.go",
        "calc/vendor.go",
        "resources/views/vendor/mail/a.blade.php",
    ] {
        assert!(!is_build_control(path), "{path}");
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
