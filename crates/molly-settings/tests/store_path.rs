//! `settings_home` and `settings_path` against `SettingsStore` on main. Each case was run through
//! PHP with the same environment (Dec 8, 2026); `temp_dir` stands in for `sys_get_temp_dir()`.

use molly_settings::{HomeEnv, settings_home, settings_path};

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
