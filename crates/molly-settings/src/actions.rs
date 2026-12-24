//! Port of `RunSettings::layer`, `GetMollySettings` and `UpdateMollySettings`.

use molly_phpjson::{Array, Key, Value, key_from_str};

use crate::settings::{SCHEMA_VERSION, defaults, from_overrides, merge};
use crate::{CodedError, SettingsStore};

fn text_key(name: &str) -> Key {
    Key::Str(name.to_owned())
}

fn int(value: u64) -> Value {
    Value::Int(i64::try_from(value).unwrap_or(i64::MAX))
}

/// `$layer[$area][$key] ?? null`, as PHP reads it: a missing key, a null, or an area that is not
/// an array gives `None`.
fn lookup<'a>(layer: &'a Array, area: &Key, key: &Key) -> Option<&'a Value> {
    match layer.get(area) {
        Some(Value::Array(keys)) => keys.get(key).filter(|value| !matches!(value, Value::Null)),
        _ => None,
    }
}

/// The settings one run uses: `RunSettings::layer($machine, $application, $overrides, $placement)`
/// followed by `toArray()`. A value comes from the highest layer that sets it. The model belongs to
/// Ollama, so it is `null` for any other agent. The `usage` area is not part of a run.
#[must_use]
pub fn layer(machine: &Array, application: &Array, overrides: &Array, placement: &Array) -> Array {
    let mut merged = Array::new();
    for (area, keys) in defaults().iter() {
        let Value::Array(keys) = keys else { continue };
        let mut area_values = Array::new();
        for (key, default) in keys.iter() {
            let chosen = [placement, overrides, application, machine]
                .into_iter()
                .find_map(|layer| lookup(layer, area, key))
                .unwrap_or(default);
            area_values.set(key.clone(), chosen.clone());
        }
        merged.set(area.clone(), Value::Array(area_values));
    }

    let value_of = |area: &str, key: &str| -> Value {
        lookup(&merged, &text_key(area), &text_key(key))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let agent = value_of("runtime", "agent");
    let model = if agent == Value::Str("ollama".to_owned()) {
        value_of("runtime", "model")
    } else {
        Value::Null
    };

    let mut runtime = Array::new();
    runtime.set(text_key("agent"), agent);
    runtime.set(text_key("model"), model);
    let mut limits = Array::new();
    for key in ["max_iterations", "timeout_seconds", "test_timeout_seconds"] {
        limits.set(text_key(key), value_of("loop", key));
    }
    let mut effective = Array::new();
    effective.set(text_key("runtime"), Value::Array(runtime));
    effective.set(text_key("loop"), Value::Array(limits));

    effective
}

/// `GetMollySettings::handle()`: `schema_version`, `defaults`, `settings`, `effective` and `path`.
///
/// # Errors
///
/// A failure of [`SettingsStore::read`].
pub fn get_settings(store: &SettingsStore, application: &Array) -> Result<Array, CodedError> {
    let settings = store.read()?;
    let effective = layer(&settings, application, &Array::new(), &Array::new());

    let mut payload = Array::new();
    payload.set(text_key("schema_version"), int(SCHEMA_VERSION));
    payload.set(text_key("defaults"), Value::Array(defaults()));
    payload.set(text_key("settings"), Value::Array(settings));
    payload.set(text_key("effective"), Value::Array(effective));
    payload.set(text_key("path"), Value::Str(store.path()));

    Ok(payload)
}

/// `UpdateMollySettings::assertKnownKeys`: refuse a key that is not in the defaults, at any level.
fn assert_known_keys(overrides: &Array, shape: &Array, prefix: &str) -> Result<(), CodedError> {
    for (key, value) in overrides.iter() {
        let Some(inner_shape) = shape.get(key) else {
            return Err(CodedError::new(format!(
                "SETTINGS_UNKNOWN_KEY: Unsupported settings key \"{prefix}{}\".",
                key.to_text()
            )));
        };
        if let (Value::Array(inner), Value::Array(inner_shape)) = (value, inner_shape) {
            if !inner_shape.is_list() {
                assert_known_keys(inner, inner_shape, &format!("{prefix}{}.", key.to_text()))?;
            }
        }
    }

    Ok(())
}

/// `UpdateMollySettings::handle($overrides)`: `schema_version`, `defaults`, `settings` and `path`.
///
/// # Errors
///
/// `SETTINGS_UNKNOWN_KEY`, or a failure of [`SettingsStore::read`] or [`SettingsStore::write`].
pub fn update_settings(store: &SettingsStore, overrides: &Array) -> Result<Array, CodedError> {
    assert_known_keys(overrides, &defaults(), "")?;
    let current = store.read()?;
    let merged = from_overrides(&merge(&current, overrides));
    store.write(&merged)?;

    let mut payload = Array::new();
    payload.set(text_key("schema_version"), int(SCHEMA_VERSION));
    payload.set(text_key("defaults"), Value::Array(defaults()));
    payload.set(text_key("settings"), Value::Array(merged));
    payload.set(text_key("path"), Value::Str(store.path()));

    Ok(payload)
}

/// The `application` layer `ResolveEffectiveRunConfig` builds from `config('molly.*')`.
#[must_use]
pub fn application_layer(
    agent: Value,
    model: Value,
    max_attempts: Value,
    timeout: Value,
    test_timeout: Value,
) -> Array {
    let mut runtime = Array::new();
    runtime.set(key_from_str("agent"), agent);
    runtime.set(key_from_str("model"), model);
    let mut limits = Array::new();
    limits.set(key_from_str("max_iterations"), max_attempts);
    limits.set(key_from_str("timeout_seconds"), timeout);
    limits.set(key_from_str("test_timeout_seconds"), test_timeout);
    let mut application = Array::new();
    application.set(key_from_str("runtime"), Value::Array(runtime));
    application.set(key_from_str("loop"), Value::Array(limits));

    application
}
