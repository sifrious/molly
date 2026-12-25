//! Port of `SettingsStore::read()` and `write()` in `src/Settings/SettingsStore.php`.

use std::path::Path;

use molly_phpjson::{Array, Key, Options, Value, decode, encode, key_from_str};

use crate::settings::{SCHEMA_VERSION, defaults, from_overrides};
use crate::{CodedError, clock, directory, store_path};

/// Persists the global Molly settings under `MOLLY_HOME/settings.json`.
#[derive(Debug, Clone, Default)]
pub struct SettingsStore {
    home: Option<String>,
}

impl SettingsStore {
    /// A store in `MOLLY_HOME`, or `.molly` in the user's home.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A store in this folder, as `new SettingsStore($home)`.
    #[must_use]
    pub fn in_home(home: impl Into<String>) -> Self {
        Self {
            home: Some(home.into()),
        }
    }

    /// `SettingsStore::home()`.
    #[must_use]
    pub fn home(&self) -> String {
        self.home.clone().unwrap_or_else(store_path::process_home)
    }

    /// `SettingsStore::path()`.
    #[must_use]
    pub fn path(&self) -> String {
        format!("{}/settings.json", self.home())
    }

    /// `SettingsStore::read()->toArray()`: the defaults with the saved values on top.
    ///
    /// A missing file, a schema other than 1, or a `settings` value that is not an array reads
    /// as the defaults.
    ///
    /// # Errors
    ///
    /// `SETTINGS_INVALID` when the file is not valid JSON, or the reason PHP's
    /// `file_get_contents` gives when it cannot be read.
    pub fn read(&self) -> Result<Array, CodedError> {
        let path = self.path();
        if !Path::new(&path).is_file() {
            return Ok(defaults());
        }

        let bytes = std::fs::read(&path).map_err(|error| {
            CodedError::new(format!(
                "file_get_contents({path}): Failed to open stream: {}",
                directory::reason(&error)
            ))
        })?;
        let invalid = || CodedError::new(format!("SETTINGS_INVALID: {path} is not valid JSON."));
        let text = String::from_utf8(bytes).map_err(|_| invalid())?;
        let payload = decode(&text, 512).map_err(|_| invalid())?;

        let Value::Array(payload) = payload else {
            return Ok(defaults());
        };
        match payload.get(&key_from_str("schema_version")) {
            Some(Value::Int(version)) if u64::try_from(*version) == Ok(SCHEMA_VERSION) => {}
            _ => return Ok(defaults()),
        }

        match payload.get(&key_from_str("settings")) {
            None | Some(Value::Null) => Ok(from_overrides(&Array::new())),
            Some(Value::Array(values)) => Ok(from_overrides(values)),
            Some(_) => Ok(defaults()),
        }
    }

    /// `SettingsStore::write($settings)`: pretty JSON and a final newline, replaced atomically.
    ///
    /// # Errors
    ///
    /// `DIRECTORY_UNWRITABLE` or `SETTINGS_UNWRITABLE` with the messages PHP gives.
    pub fn write(&self, settings: &Array) -> Result<(), CodedError> {
        directory::ensure(&self.home(), 0o700)?;

        let mut payload = Array::new();
        payload.set(
            Key::Str("schema_version".to_owned()),
            Value::Int(i64::try_from(SCHEMA_VERSION).unwrap_or(1)),
        );
        payload.set(
            Key::Str("updated_at".to_owned()),
            Value::Str(clock::now_iso()),
        );
        payload.set(
            Key::Str("settings".to_owned()),
            Value::Array(settings.clone()),
        );

        let path = self.path();
        if Path::new(&path).exists() && !directory::is_writable(Path::new(&path)) {
            return Err(CodedError::new(format!(
                "SETTINGS_UNWRITABLE: Molly could not write {path} (the file is read-only). Make it writable, then run the command again. The file was not changed."
            )));
        }

        let mut json = encode(
            &Value::Array(payload),
            Options {
                escape_unicode: true,
                pretty_print: true,
                ..Options::default()
            },
        )
        .map_err(|error| CodedError::new(error.to_string()))?;
        json.push('\n');

        directory::replace_file(&path, json.as_bytes(), "SETTINGS_UNWRITABLE", 0o600, None)
    }
}
