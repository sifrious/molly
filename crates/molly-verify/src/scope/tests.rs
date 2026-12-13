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
