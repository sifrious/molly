//! `settings_home` and `settings_path` against `SettingsStore` on main. Each case was run through
//! PHP with the same environment (Dec 8, 2026); `temp_dir` stands in for `sys_get_temp_dir()`.

use molly_settings::{HomeEnv, named_home, settings_home, settings_path};

#[test]
fn php_case_0() {
    let env = HomeEnv {
        molly_home: Some("/opt/molly/"),
        home: None,
        userprofile: None,
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "/opt/molly");
    assert_eq!(settings_path(&env), "/opt/molly/settings.json");
}

#[test]
fn php_case_1() {
    let env = HomeEnv {
        molly_home: Some("C:\\Users\\m\\molly\\"),
        home: None,
        userprofile: None,
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "C:/Users/m/molly");
    assert_eq!(settings_path(&env), "C:/Users/m/molly/settings.json");
}

#[test]
fn php_case_2() {
    let env = HomeEnv {
        molly_home: Some(""),
        home: Some("/Users/m"),
        userprofile: None,
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "/Users/m/.molly");
    assert_eq!(settings_path(&env), "/Users/m/.molly/settings.json");
}

#[test]
fn php_case_3() {
    let env = HomeEnv {
        molly_home: None,
        home: Some("/Users/m//"),
        userprofile: None,
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "/Users/m/.molly");
    assert_eq!(settings_path(&env), "/Users/m/.molly/settings.json");
}

#[test]
fn php_case_4() {
    let env = HomeEnv {
        molly_home: None,
        home: Some("0"),
        userprofile: Some("C:\\Users\\m"),
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "C:/Users/m/.molly");
    assert_eq!(settings_path(&env), "C:/Users/m/.molly/settings.json");
}

#[test]
fn php_case_5() {
    let env = HomeEnv {
        molly_home: None,
        home: Some(""),
        userprofile: Some(""),
        temp_dir: "/var/folders/x",
    };
    assert_eq!(settings_home(&env), "/var/folders/x/.molly");
    assert_eq!(settings_path(&env), "/var/folders/x/.molly/settings.json");
}

#[test]
fn php_case_6() {
    let env = HomeEnv {
        molly_home: Some("0"),
        home: None,
        userprofile: None,
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "0");
    assert_eq!(settings_path(&env), "0/settings.json");
}

#[test]
fn php_case_7() {
    let env = HomeEnv {
        molly_home: Some("/"),
        home: None,
        userprofile: None,
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "");
    assert_eq!(settings_path(&env), "/settings.json");
}

#[test]
fn php_case_8() {
    let env = HomeEnv {
        molly_home: None,
        home: Some("/"),
        userprofile: None,
        temp_dir: "/var/tmp",
    };
    assert_eq!(settings_home(&env), "/.molly");
    assert_eq!(settings_path(&env), "/.molly/settings.json");
}

#[test]
fn php_case_9() {
    let env = HomeEnv {
        molly_home: None,
        home: Some(""),
        userprofile: Some("0"),
        temp_dir: "/tmp",
    };
    assert_eq!(settings_home(&env), "/tmp/.molly");
    assert_eq!(settings_path(&env), "/tmp/.molly/settings.json");
}

#[test]
fn php_case_10() {
    let env = HomeEnv {
        molly_home: None,
        home: None,
        userprofile: None,
        temp_dir: "/tmp/",
    };
    assert_eq!(settings_home(&env), "/tmp/.molly");
    assert_eq!(settings_path(&env), "/tmp/.molly/settings.json");
}

/// `named_home` is `settings_home` without the temp directory: the same folder when a variable
/// names one, and nothing when `settings_home` would use `temp_dir`.
#[test]
fn a_named_home_is_the_settings_home_unless_that_is_the_temp_directory() {
    let env = |molly_home, home, userprofile| HomeEnv {
        molly_home,
        home,
        userprofile,
        temp_dir: "/var/tmp",
    };
    for named in [
        env(Some("/opt/molly/"), Some("/Users/m"), None),
        env(Some("state/molly"), None, None),
        env(Some("0"), None, None),
        env(Some(""), Some("/Users/m"), None),
        env(None, Some("/Users/m//"), None),
        env(None, Some("0"), Some("C:\\Users\\m")),
        env(None, Some("/"), None),
    ] {
        assert_eq!(named_home(&named), Some(settings_home(&named)), "{named:?}");
    }
    assert_eq!(
        named_home(&env(None, Some("/Users/m"), None)).as_deref(),
        Some("/Users/m/.molly")
    );
    for unnamed in [
        env(None, None, None),
        env(Some(""), Some(""), Some("")),
        env(None, Some("0"), Some("0")),
    ] {
        assert_eq!(named_home(&unnamed), None, "{unnamed:?}");
        assert_eq!(settings_home(&unnamed), "/var/tmp/.molly", "{unnamed:?}");
    }
}
