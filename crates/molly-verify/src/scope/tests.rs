use super::*;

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
