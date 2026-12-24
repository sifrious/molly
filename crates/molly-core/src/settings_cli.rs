//! `molly-core settings` and `molly-core settings-set`: what `php artisan molly:settings` and
//! `molly:settings-set` print and write, over the same `MOLLY_HOME/settings.json`.
//!
//! `--json` output is byte for byte what PHP prints. The application layer of the effective
//! settings is `config('molly.*')` in PHP: `MOLLY_AGENT` and `MOLLY_LOCAL_MODEL` fill the agent
//! and the model as `config/molly.php` does, and `--agent`, `--model`, `--max-attempts`,
//! `--timeout` and `--test-timeout` set the five values for one call.

use molly_phpjson::{Array, Options, Value as Php, decode, encode, key_from_str};
use molly_settings::{CodedError, SettingsStore, actions};
use serde_json::{Map, Value};

use crate::command_options::parse;
use crate::command_output::{encode as encode_json, notes, report_failure};

/// Laravel's `env()` for a value that is set: `true`, `false`, `null` and `empty` become what
/// they spell, and a value in matching quotes loses them.
fn laravel_env(value: &str) -> Php {
    match value.to_ascii_lowercase().as_str() {
        "true" | "(true)" => return Php::Bool(true),
        "false" | "(false)" => return Php::Bool(false),
        "empty" | "(empty)" => return Php::Str(String::new()),
        "null" | "(null)" => return Php::Null,
        _ => {}
    }
    let quoted = value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')));
    if quoted {
        return Php::Str(value.get(1..value.len() - 1).unwrap_or_default().to_owned());
    }

    Php::Str(value.to_owned())
}

/// A flag value as a setting: a whole number becomes an integer, anything else text.
fn scalar(text: &str) -> Php {
    text.parse::<i64>()
        .map_or_else(|_| Php::Str(text.to_owned()), Php::Int)
}

/// The five `config('molly.*')` values: an option, else the environment, else `null`.
fn application(parsed: &crate::command_options::Parsed) -> Array {
    let from = |option: &str, variable: Option<&str>| -> Php {
        if let Some(text) = parsed.value(option) {
            return scalar(text);
        }

        variable
            .and_then(|name| std::env::var(name).ok())
            .map_or(Php::Null, |text| laravel_env(&text))
    };

    actions::application_layer(
        from("agent", Some("MOLLY_AGENT")),
        from("model", Some("MOLLY_LOCAL_MODEL")),
        from("max-attempts", None),
        from("timeout", None),
        from("test-timeout", None),
    )
}

/// `['status' => 'ok', ...$payload]` as a document.
fn ok_document(payload: &Array) -> Value {
    let mut document = Map::new();
    document.insert("status".to_owned(), Value::String("ok".to_owned()));
    if let Value::Object(entries) = molly_seams::value::from_php(&Php::Array(payload.clone())) {
        document.extend(entries);
    }

    Value::Object(document)
}

/// The settings as `json_encode($settings, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)`.
fn pretty(settings: Option<&Php>) -> Result<String, CodedError> {
    encode(
        settings.unwrap_or(&Php::Null),
        Options {
            escape_unicode: true,
            pretty_print: true,
            ..Options::default()
        },
    )
    .map_err(|error| CodedError::new(error.to_string()))
}

/// The usage mistakes of these commands print a message and exit 2.
pub type Outcome = Result<(String, u8), String>;

/// `molly-core settings [--json]`.
pub fn settings(args: &[&str]) -> Outcome {
    let parsed = parse(
        args,
        &["agent", "model", "max-attempts", "timeout", "test-timeout"],
        &["json"],
        0,
    )?;
    let json = parsed.flag("json");
    let store = SettingsStore::new();

    let payload = match actions::get_settings(&store, &application(&parsed)) {
        Ok(payload) => payload,
        Err(error) => return Ok(failure(&error, None, json)),
    };
    if json {
        return Ok((encode_json(&ok_document(&payload)), 0));
    }

    let path = payload.get(&key_from_str("path")).map(|value| match value {
        Php::Str(path) => path.clone(),
        _ => String::new(),
    });
    let shown = match pretty(payload.get(&key_from_str("settings"))) {
        Ok(shown) => shown,
        Err(error) => return Ok(failure(&error, None, json)),
    };
    let text = notes(&[
        format!("Settings file: {}", path.unwrap_or_default()),
        shown,
    ]);

    Ok((text.strip_suffix('\n').unwrap_or(&text).to_owned(), 0))
}

/// `molly-core settings-set --patch=<json> [--json]`.
pub fn settings_set(args: &[&str]) -> Outcome {
    let parsed = parse(args, &["patch"], &["json"], 0)?;
    let json = parsed.flag("json");

    let raw = parsed.value("patch").filter(|raw| !raw.trim().is_empty());
    let Some(raw) = raw else {
        return Ok(failure(
            &CodedError::new(
                "SETTINGS_PATCH_REQUIRED: Pass --patch='{\"loop\":{\"max_iterations\":5}}'.",
            ),
            None,
            json,
        ));
    };
    let invalid = || CodedError::new("SETTINGS_PATCH_INVALID: --patch must be a JSON object.");
    let overrides = match decode(raw, 512) {
        Ok(Php::Array(overrides)) => overrides,
        _ => return Ok(failure(&invalid(), None, json)),
    };

    let store = SettingsStore::new();
    let payload = match actions::update_settings(&store, &overrides) {
        Ok(payload) => payload,
        Err(error) => return Ok(failure(&error, None, json)),
    };
    if json {
        return Ok((encode_json(&ok_document(&payload)), 0));
    }

    let path = match payload.get(&key_from_str("path")) {
        Some(Php::Str(path)) => path.clone(),
        _ => String::new(),
    };
    let text = notes(&[
        format!("Updated {path}"),
        "Historical run effective_config values are unchanged.".to_owned(),
    ]);

    Ok((text.strip_suffix('\n').unwrap_or(&text).to_owned(), 0))
}

/// `reportFailure($exception->getMessage(), ['status' => 'error', 'error' => $message])`.
fn failure(error: &CodedError, document: Option<Value>, json: bool) -> (String, u8) {
    let document = document.unwrap_or_else(|| {
        let mut map = Map::new();
        map.insert("status".to_owned(), Value::String("error".to_owned()));
        map.insert("error".to_owned(), Value::String(error.0.clone()));
        Value::Object(map)
    });

    report_failure(&error.0, Some(document), json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_values_read_like_laravel() {
        assert_eq!(laravel_env("TRUE"), Php::Bool(true));
        assert_eq!(laravel_env("(null)"), Php::Null);
        assert_eq!(laravel_env("empty"), Php::Str(String::new()));
        assert_eq!(laravel_env("\"qwen\""), Php::Str("qwen".to_owned()));
        assert_eq!(laravel_env("amp"), Php::Str("amp".to_owned()));
    }

    #[test]
    fn flag_values_become_integers_when_whole() {
        assert_eq!(scalar("5"), Php::Int(5));
        assert_eq!(scalar("five"), Php::Str("five".to_owned()));
    }
}
