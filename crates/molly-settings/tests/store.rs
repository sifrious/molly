//! `SettingsStore`, `GetMollySettings` and `UpdateMollySettings` edge cases. The live comparison
//! with PHP is `crates/molly-core/tests/settings_cli.rs`.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use molly_phpjson::{Array, Value, decode, key_from_str};
use molly_settings::{SettingsStore, actions, to_json};

fn home(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "molly-settings-store-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);

    path
}

fn store(label: &str) -> (SettingsStore, PathBuf) {
    let path = home(label);

    (
        SettingsStore::in_home(path.to_string_lossy().into_owned()),
        path,
    )
}

fn array(text: &str) -> Array {
    match decode(text, 512) {
        Ok(Value::Array(array)) => array,
        other => panic!("not an array: {other:?}"),
    }
}

fn defaults_json() -> String {
    to_json(&molly_settings::defaults()).expect("encodes")
}

#[test]
fn a_missing_file_reads_as_the_defaults() {
    let (store, _) = store("missing");
    assert_eq!(
        to_json(&store.read().expect("reads")).expect("encodes"),
        defaults_json()
    );
}

#[test]
fn invalid_json_names_the_file() {
    let (store, home) = store("invalid");
    std::fs::create_dir_all(&home).expect("home");
    for text in ["{nope", "", "{\"a\":1,}", "\u{feff}{}"] {
        std::fs::write(home.join("settings.json"), text).expect("write");
        let error = store.read().expect_err("invalid");
        assert_eq!(
            error.0,
            format!(
                "SETTINGS_INVALID: {}/settings.json is not valid JSON.",
                home.display()
            )
        );
    }
    std::fs::write(home.join("settings.json"), b"\xff\xfe").expect("write");
    assert!(
        store
            .read()
            .expect_err("not UTF-8")
            .0
            .starts_with("SETTINGS_INVALID: ")
    );
}

#[test]
fn other_schemas_and_shapes_read_as_the_defaults() {
    let (store, home) = store("shapes");
    std::fs::create_dir_all(&home).expect("home");
    for text in [
        r#"{"schema_version":2,"settings":{"loop":{"max_iterations":9}}}"#,
        r#"{"schema_version":"1","settings":{"loop":{"max_iterations":9}}}"#,
        r#"{"schema_version":true,"settings":{"loop":{"max_iterations":9}}}"#,
        r#"{"settings":{"loop":{"max_iterations":9}}}"#,
        r#"{"schema_version":1,"settings":"loop"}"#,
        r#"{"schema_version":1,"settings":5}"#,
        r#"{"schema_version":1}"#,
        "[1]",
        "null",
        "5",
    ] {
        std::fs::write(home.join("settings.json"), text).expect("write");
        assert_eq!(
            to_json(&store.read().expect(text)).expect("encodes"),
            defaults_json(),
            "{text}"
        );
    }
}

#[test]
fn saved_values_overlay_the_defaults_and_unknown_keys_are_dropped() {
    let (store, home) = store("overlay");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::write(
        home.join("settings.json"),
        r#"{"schema_version":1,"settings":{"gone":1,"loop":{"max_iterations":4,"gone":2},"runtime":{"model":"m"}}}"#,
    )
    .expect("write");
    let settings = store.read().expect("reads");
    assert_eq!(
        to_json(&settings).expect("encodes"),
        r#"{"runtime":{"agent":"ollama","model":"m"},"loop":{"max_iterations":4,"timeout_seconds":180,"test_timeout_seconds":120},"usage":{"allow_metered":false,"claude_code_dir":null,"local_min_free_gb":8}}"#
    );
}

#[test]
fn write_creates_a_private_home_and_a_pretty_file() {
    let (store, home) = store("write");
    let settings =
        array(r#"{"runtime":{"agent":"ollama","model":"a/b é"},"loop":{"max_iterations":5}}"#);
    store.write(&settings).expect("writes");

    let file = home.join("settings.json");
    assert_eq!(
        std::fs::metadata(&home).expect("home").permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&file).expect("file").permissions().mode() & 0o777,
        0o600
    );
    let text = std::fs::read_to_string(&file).expect("text");
    assert!(text.ends_with("}\n"), "a final newline");
    assert!(
        text.starts_with("{\n    \"schema_version\": 1,\n    \"updated_at\": \""),
        "{text}"
    );
    assert!(
        text.contains("\"model\": \"a/b \\u00e9\""),
        "slashes stay, unicode is escaped: {text}"
    );
    let stamp = text.lines().nth(2).expect("line").trim();
    assert!(
        stamp.len() == "\"updated_at\": \"2026-12-24T07:17:49+00:00\",".len()
            && stamp.ends_with("+00:00\","),
        "{stamp}"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&home)
        .expect("dir")
        .map(|e| e.expect("e").file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "no temporary file stays: {leftovers:?}");
    assert_eq!(
        to_json(&store.read().expect("reads")).expect("encodes"),
        r#"{"runtime":{"agent":"ollama","model":"a/b é"},"loop":{"max_iterations":5,"timeout_seconds":180,"test_timeout_seconds":120},"usage":{"allow_metered":false,"claude_code_dir":null,"local_min_free_gb":8}}"#
            .replace('é', "\\u00e9")
    );
}

#[test]
fn write_refuses_a_read_only_file_with_the_documented_message() {
    let (store, home) = store("readonly");
    std::fs::create_dir_all(&home).expect("home");
    let file = home.join("settings.json");
    std::fs::write(&file, "old").expect("write");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o400)).expect("chmod");

    let error = store
        .write(&molly_settings::defaults())
        .expect_err("refused");
    assert_eq!(
        error.0,
        format!(
            "SETTINGS_UNWRITABLE: Molly could not write {} (the file is read-only). Make it writable, then run the command again. The file was not changed.",
            file.display()
        )
    );
    assert_eq!(std::fs::read_to_string(&file).expect("text"), "old");
}

#[test]
fn write_names_the_folder_it_cannot_create() {
    let (store, home) = store("blocked");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::write(home.join("file"), "x").expect("file");
    let blocked = SettingsStore::in_home(home.join("file/inside").to_string_lossy().into_owned());

    let error = blocked
        .write(&molly_settings::defaults())
        .expect_err("refused");
    assert!(
        error.0.starts_with(&format!(
            "DIRECTORY_UNWRITABLE: Molly could not create {}/file/inside (",
            home.display()
        )),
        "{}",
        error.0
    );
    assert!(
        error
            .0
            .ends_with("). Check free disk space and that the parent directory is writable."),
        "{}",
        error.0
    );
    let _ = store;
}

#[test]
fn write_names_the_file_it_cannot_create() {
    let (store, home) = store("nodir");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let error = store.write(&molly_settings::defaults());
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).expect("chmod back");

    // A user who can write anywhere, such as root, is not refused.
    if let Err(error) = error {
        assert!(
            error.0.starts_with(&format!("SETTINGS_UNWRITABLE: Molly could not write {}/settings.json (Permission denied). Check free disk space and that {} is writable.", home.display(), home.display())),
            "{}",
            error.0
        );
    }
}

#[test]
fn an_update_refuses_an_unknown_key_at_any_level() {
    let (store, home) = store("unknown");
    for (patch, key) in [
        (r#"{"nope":1}"#, "nope"),
        (r#"{"loop":{"max_iteratons":1}}"#, "loop.max_iteratons"),
        (
            r#"{"runtime":{"agent":"x","extra":{"a":1}}}"#,
            "runtime.extra",
        ),
        ("[1]", "0"),
    ] {
        let error = actions::update_settings(&store, &array(patch)).expect_err(patch);
        assert_eq!(
            error.0,
            format!("SETTINGS_UNKNOWN_KEY: Unsupported settings key \"{key}\".")
        );
    }
    assert!(!home.join("settings.json").exists(), "nothing is saved");
}

#[test]
fn an_update_merges_into_the_saved_values_and_returns_the_payload() {
    let (store, home) = store("update");
    actions::update_settings(&store, &array(r#"{"loop":{"max_iterations":9}}"#)).expect("first");
    let payload = actions::update_settings(&store, &array(r#"{"loop":{"timeout_seconds":30}}"#))
        .expect("second");

    let keys: Vec<String> = payload.iter().map(|(key, _)| key.to_text()).collect();
    assert_eq!(keys, ["schema_version", "defaults", "settings", "path"]);
    let settings = to_json(match payload.get(&key_from_str("settings")) {
        Some(Value::Array(settings)) => settings,
        other => panic!("{other:?}"),
    })
    .expect("encodes");
    assert!(
        settings.contains(
            r#""loop":{"max_iterations":9,"timeout_seconds":30,"test_timeout_seconds":120}"#
        ),
        "{settings}"
    );
    assert_eq!(
        payload.get(&key_from_str("path")),
        Some(&Value::Str(format!("{}/settings.json", home.display())))
    );
}

#[test]
fn effective_values_come_from_the_highest_layer_that_sets_them() {
    let machine = array(
        r#"{"runtime":{"agent":"ollama","model":"machine"},"loop":{"max_iterations":4,"timeout_seconds":"x"}}"#,
    );
    let none = Array::new();
    let effective = |application: &Array| {
        to_json(&actions::layer(&machine, application, &none, &none)).expect("encodes")
    };

    assert_eq!(
        effective(&none),
        r#"{"runtime":{"agent":"ollama","model":"machine"},"loop":{"max_iterations":4,"timeout_seconds":"x","test_timeout_seconds":120}}"#
    );
    let application = actions::application_layer(
        Value::Str("ollama".into()),
        Value::Str("app".into()),
        Value::Int(8),
        Value::Null,
        Value::Int(7),
    );
    assert_eq!(
        effective(&application),
        r#"{"runtime":{"agent":"ollama","model":"app"},"loop":{"max_iterations":8,"timeout_seconds":"x","test_timeout_seconds":7}}"#
    );
    // The model belongs to Ollama: any other agent has none, whatever is saved.
    let amp = actions::application_layer(
        Value::Str("amp".into()),
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
    );
    assert_eq!(
        effective(&amp),
        r#"{"runtime":{"agent":"amp","model":null},"loop":{"max_iterations":4,"timeout_seconds":"x","test_timeout_seconds":120}}"#
    );
    // A task override and an Orb placement outrank the application.
    let overrides = array(r#"{"loop":{"max_iterations":2}}"#);
    let placement = array(r#"{"runtime":{"agent":"amp"}}"#);
    assert_eq!(
        to_json(&actions::layer(
            &machine,
            &application,
            &overrides,
            &placement
        ))
        .expect("encodes"),
        r#"{"runtime":{"agent":"amp","model":null},"loop":{"max_iterations":2,"timeout_seconds":"x","test_timeout_seconds":7}}"#
    );
    // The usage area never reaches a run.
    assert!(!effective(&none).contains("usage"));
}

#[test]
fn the_settings_payload_lists_defaults_settings_and_effective_values() {
    let (store, _) = store("payload");
    let application = actions::application_layer(
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
        Value::Null,
    );
    let payload = actions::get_settings(&store, &application).expect("payload");
    let keys: Vec<String> = payload.iter().map(|(key, _)| key.to_text()).collect();
    assert_eq!(
        keys,
        [
            "schema_version",
            "defaults",
            "settings",
            "effective",
            "path"
        ]
    );
}

#[test]
fn a_save_keeps_the_top_level_keys_it_does_not_write() {
    let (store, home) = store("other-keys");
    std::fs::create_dir_all(&home).expect("home");
    let file = home.join("settings.json");
    for text in [
        r#"{"verifier":{"path_dirs":["/opt/tools/bin"]},"schema_version":1,"settings":{"loop":{"max_iterations":4}},"7":"seven"}"#,
        r#"{"verifier":{"path_dirs":["/opt/tools/bin"]},"7":"seven"}"#,
    ] {
        std::fs::write(&file, text).expect("write");
        actions::update_settings(&store, &array(r#"{"loop":{"timeout_seconds":30}}"#))
            .expect("saves");

        let saved = array(&std::fs::read_to_string(&file).expect("text"));
        let keys: Vec<String> = saved.iter().map(|(key, _)| key.to_text()).collect();
        assert_eq!(
            keys,
            ["schema_version", "updated_at", "settings", "verifier", "7"]
        );
        assert_eq!(
            saved.get(&key_from_str("verifier")),
            array(text).get(&key_from_str("verifier"))
        );
    }
}

#[test]
fn a_save_does_not_replace_a_file_that_is_not_json() {
    let (store, home) = store("broken-save");
    std::fs::create_dir_all(&home).expect("home");
    let file = home.join("settings.json");
    std::fs::write(&file, "{\"verifier\": {").expect("write");

    let error = store
        .write(&molly_settings::defaults())
        .expect_err("refused");
    assert!(error.0.starts_with("SETTINGS_INVALID: "), "{}", error.0);
    assert_eq!(
        std::fs::read_to_string(&file).expect("text"),
        "{\"verifier\": {"
    );
}
