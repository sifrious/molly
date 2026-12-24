//! `settings` reads a small INI-style configuration. Standalone fixture `optional-config`,
//! version 1.
//!
//! ```text
//! [server]
//! port = 8080
//!
//! [retry]
//! attempts = 5
//! ```

/// How often a request is tried when the configuration has no `[retry]` section, or a
/// `[retry]` section without `attempts`.
pub const DEFAULT_RETRY_ATTEMPTS: u32 = 3;

/// The configuration after loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `[server] port`, required.
    pub port: u16,
    /// `[retry] attempts`, optional, `DEFAULT_RETRY_ATTEMPTS` when it is not given.
    pub retry_attempts: u32,
}

/// Loads a configuration from its text. Blank lines and lines starting with `#` are skipped.
pub fn load(text: &str) -> Result<Config, String> {
    let mut section = String::new();
    let mut port: Option<u16> = None;
    let mut retry_attempts: Option<u32> = None;
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            section = name.trim().to_owned();
            if section != "server" && section != "retry" {
                return Err(format!("line {}: unknown section [{section}]", number + 1));
            }
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("line {}: expected key = value", number + 1))?;
        match (section.as_str(), key.trim()) {
            ("server", "port") => {
                let parsed = value
                    .trim()
                    .parse::<u16>()
                    .map_err(|_| format!("line {}: port must be a number", number + 1))?;
                port = Some(parsed);
            }
            ("retry", "attempts") => {
                let parsed = value
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("line {}: attempts must be a number", number + 1))?;
                retry_attempts = Some(parsed);
            }
            (section, key) => {
                return Err(format!("line {}: unknown key {section}.{key}", number + 1));
            }
        }
    }
    let port = port.ok_or_else(|| "[server] port is missing".to_owned())?;
    Ok(Config {
        port,
        retry_attempts: retry_attempts.unwrap_or(DEFAULT_RETRY_ATTEMPTS),
    })
}
