//! Provider settings from the process environment and the Molly env file.
//!
//! Four names are settings: `MOLLY_PROVIDERS`, `MOLLY_CLAUDE_BIN`, `MOLLY_OLLAMA_URL` and
//! `ANTHROPIC_API_KEY`. Each is read from the process environment first. A name the process
//! does not set, or sets to an empty value, is read from the Molly env file: the file
//! `MOLLY_ENV_FILE` names, else `.env` in the Molly home (`MOLLY_HOME`, else `~/.molly`).
//!
//! The file is never looked up in the current directory, a repository or a workspace: a
//! project's own `.env` belongs to that project. Every other line of the file is skipped and
//! its value is not kept. A value is held as a [`Secret`] and no error repeats one.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::allow::{AllowList, AllowListError, Excluded, Source};
use crate::{ProviderKind, Secret, env};

/// The code of a Molly env file that cannot be read.
pub const ENV_FILE_UNREADABLE: &str = "env_file_unreadable";

/// The code of a Molly env file with a line that is not `NAME=value`.
pub const ENV_FILE_INVALID: &str = "env_file_invalid";

/// The names read from the Molly env file. Nothing else in the file is kept.
pub const FILE_NAMES: [&str; 4] = [
    env::MOLLY_PROVIDERS,
    env::MOLLY_CLAUDE_BIN,
    env::MOLLY_OLLAMA_URL,
    env::ANTHROPIC_API_KEY,
];

/// The largest env file Molly reads.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Why the settings could not be read. No variant holds a value of a setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingError {
    /// `MOLLY_PROVIDERS` is not an allow-list.
    Providers {
        error: AllowListError,
        source: Source,
    },
    /// `MOLLY_ENV_FILE` is not an absolute path, so it could name a file of the workspace.
    EnvFileNotAbsolute,
    /// The env file exists and cannot be read, or `MOLLY_ENV_FILE` names no file.
    EnvFileUnreadable { kind: std::io::ErrorKind },
    /// Line `line` (counted from 1) of the env file is not `NAME=value`.
    EnvFileInvalid { line: usize, problem: &'static str },
}

impl fmt::Display for SettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingError::Providers { error, source } => {
                let place = match source {
                    Source::Process => "the process environment",
                    Source::EnvFile => "the Molly env file",
                };
                write!(f, "{error} It was read from {place}.")
            }
            SettingError::EnvFileNotAbsolute => write!(
                f,
                "{ENV_FILE_UNREADABLE}: {} must be an absolute path. Molly never reads an env file relative to the current directory, because that could be the .env of the project it works on.",
                env::MOLLY_ENV_FILE
            ),
            SettingError::EnvFileUnreadable { kind } => write!(
                f,
                "{ENV_FILE_UNREADABLE}: the Molly env file could not be read ({kind}). Fix the file or the path in {}, or unset it.",
                env::MOLLY_ENV_FILE
            ),
            SettingError::EnvFileInvalid { line, problem } => write!(
                f,
                "{ENV_FILE_INVALID}: line {line} of the Molly env file {problem}. Each line is NAME=value, a comment that starts with #, or empty."
            ),
        }
    }
}

impl std::error::Error for SettingError {}

/// The provider settings of one process.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    allow: AllowList,
    /// Where `MOLLY_PROVIDERS` was read. `None` when it is unset.
    allow_source: Option<Source>,
    /// The other settings that have a value, by name.
    values: Vec<(&'static str, Secret)>,
}

impl Settings {
    /// The settings `lookup` (the process environment) and the env file give. `read` reads a
    /// file, so a test needs neither a real environment nor a real home.
    ///
    /// # Errors
    ///
    /// [`SettingError`] for an env file that cannot be used and for a `MOLLY_PROVIDERS` that
    /// is not an allow-list.
    pub fn resolve(
        lookup: &dyn Fn(&str) -> Option<String>,
        read: &dyn Fn(&Path) -> std::io::Result<String>,
    ) -> Result<Settings, SettingError> {
        let mut file = match env_file_path(lookup)? {
            None => Vec::new(),
            Some((path, named)) => match read(&path) {
                Ok(text) => parse_env_file(&text)?,
                // The default file is optional. A file `MOLLY_ENV_FILE` names is not.
                Err(error) if !named && error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(error) => return Err(SettingError::EnvFileUnreadable { kind: error.kind() }),
            },
        };
        let mut settings = Settings::default();
        for name in FILE_NAMES {
            let process = lookup(name).filter(|value| !is_unset(name, value));
            let (value, source) = match process {
                Some(value) => (Secret(value), Source::Process),
                None => match file.iter().position(|(known, _)| *known == name) {
                    Some(index) => (file.swap_remove(index).1, Source::EnvFile),
                    None => continue,
                },
            };
            // A blank line of the file (`ANTHROPIC_API_KEY=`) sets nothing.
            if is_unset(name, value.expose()) {
                continue;
            }
            if name == env::MOLLY_PROVIDERS {
                settings.allow = AllowList::parse(value.expose())
                    .map_err(|error| SettingError::Providers { error, source })?;
                settings.allow_source = Some(source);
            } else {
                settings.values.push((name, value));
            }
        }
        Ok(settings)
    }

    /// The settings of this process: its environment, then the Molly env file. Read once.
    ///
    /// # Errors
    ///
    /// The same as [`Settings::resolve`], every time it is asked.
    pub fn of_process() -> Result<&'static Settings, SettingError> {
        static SETTINGS: OnceLock<Result<Settings, SettingError>> = OnceLock::new();
        SETTINGS
            .get_or_init(|| Settings::resolve(&process_variable, &read_env_file))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Settings with this allow-list and no other value, as the process environment set it.
    ///
    /// # Errors
    ///
    /// [`SettingError::Providers`] when `value` is not an allow-list.
    pub fn with_providers(value: &str) -> Result<Settings, SettingError> {
        Settings::resolve(
            &|name| (name == env::MOLLY_PROVIDERS).then(|| value.to_owned()),
            &|_| Err(std::io::ErrorKind::NotFound.into()),
        )
    }

    /// The allow-list of `MOLLY_PROVIDERS`.
    pub fn allow_list(&self) -> &AllowList {
        &self.allow
    }

    /// The value of `name`, one of [`FILE_NAMES`] other than `MOLLY_PROVIDERS`, when it is set.
    pub fn value(&self, name: &str) -> Option<&Secret> {
        self.values
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value)
    }

    /// The refusal for `kind` when `MOLLY_PROVIDERS` leaves it out, or `None` when it may be
    /// built.
    pub fn excluded(&self, kind: ProviderKind) -> Option<Excluded> {
        if self.allow.allows(kind) {
            return None;
        }
        Some(Excluded {
            kind,
            source: self.allow_source.unwrap_or(Source::Process),
            allowed: self.allow.allowed(),
        })
    }

    /// Refuses a run whose workflow may ask only providers `MOLLY_PROVIDERS` leaves out.
    /// `listed` is the workflow's providers (`runtime.providers`, or the defaults of its
    /// `runtime.inference`). A workflow with one allowed provider starts, and a request to an
    /// excluded one is refused when it is made.
    ///
    /// # Errors
    ///
    /// The refusal for the first listed provider.
    pub fn check_workflow(&self, listed: &[String]) -> Result<(), Excluded> {
        let kinds: Vec<ProviderKind> = listed
            .iter()
            .filter_map(|id| ProviderKind::parse(id))
            .collect();
        if kinds.iter().any(|kind| self.allow.allows(*kind)) {
            return Ok(());
        }
        match kinds.first().and_then(|kind| self.excluded(*kind)) {
            Some(refusal) => Err(refusal),
            None => Ok(()),
        }
    }
}

/// What `molly-core run` asks before a run starts: the settings of this process are valid,
/// and the workflow's providers (`listed`, when the workflow could be read) are not all left
/// out by `MOLLY_PROVIDERS`. With the setting unset and no env file this is always `Ok`.
///
/// # Errors
///
/// The coded message: `providers_setting_invalid`, `env_file_unreadable`, `env_file_invalid`
/// or `provider_excluded`.
pub fn check_run(listed: Option<&[String]>) -> Result<(), String> {
    let settings = Settings::of_process().map_err(|error| error.to_string())?;
    match listed {
        Some(listed) => settings
            .check_workflow(listed)
            .map_err(|refusal| refusal.to_string()),
        None => Ok(()),
    }
}

/// Whether a process value counts as unset, by the rule each variable had before the file.
fn is_unset(name: &str, value: &str) -> bool {
    if name == env::MOLLY_OLLAMA_URL {
        value.is_empty()
    } else {
        value.trim().is_empty()
    }
}

/// A variable of the real process environment. A value that is not UTF-8 is read lossily, so
/// it is refused as a bad value instead of being taken for unset.
fn process_variable(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// The text of the real env file, up to [`MAX_FILE_BYTES`].
fn read_env_file(path: &Path) -> std::io::Result<String> {
    if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    std::fs::read_to_string(path)
}

/// Where the env file is, and whether `MOLLY_ENV_FILE` named it: that path, else `.env` in
/// the Molly home (`MOLLY_HOME`, else `.molly` in `HOME` or `USERPROFILE`). `None` when no
/// absolute home is known. The current directory is never part of the answer.
fn env_file_path(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<(PathBuf, bool)>, SettingError> {
    let set = |name: &str| lookup(name).filter(|value| !value.trim().is_empty());
    if let Some(named) = set(env::MOLLY_ENV_FILE) {
        let path = PathBuf::from(named);
        if !path.is_absolute() {
            return Err(SettingError::EnvFileNotAbsolute);
        }
        return Ok(Some((path, true)));
    }
    let home = set("MOLLY_HOME").map(PathBuf::from).or_else(|| {
        set("HOME")
            .or_else(|| set("USERPROFILE"))
            .map(|home| PathBuf::from(home).join(".molly"))
    });
    Ok(home
        .filter(|home| home.is_absolute())
        .map(|home| (home.join(".env"), false)))
}

/// The settings in the text of an env file. A line is `NAME=value`, optionally after
/// `export `, a `#` comment, or empty. A value may be in single or double quotes, which are
/// removed and nothing inside them is changed. An unquoted value ends at ` #`. There is no
/// `$VAR` expansion and no value over several lines.
fn parse_env_file(text: &str) -> Result<Vec<(&'static str, Secret)>, SettingError> {
    let invalid =
        |line: usize, problem: &'static str| SettingError::EnvFileInvalid { line, problem };
    let mut found: Vec<(&'static str, Secret)> = Vec::new();
    for (index, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((name, value)) = line.split_once('=') else {
            return Err(invalid(number, "has no `=`"));
        };
        let name = name.trim_end();
        let mut bytes = name.bytes();
        let starts = bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_');
        if !starts || !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
            return Err(invalid(number, "does not start with a variable name"));
        }
        // A name Molly does not own is skipped before its value is looked at.
        let Some(owned) = FILE_NAMES.into_iter().find(|known| *known == name) else {
            continue;
        };
        if found.iter().any(|(known, _)| *known == owned) {
            return Err(invalid(number, "sets a name an earlier line set"));
        }
        let value = unquote(value.trim())
            .ok_or_else(|| invalid(number, "has a quote that does not close"))?;
        found.push((owned, Secret(value.to_owned())));
    }
    Ok(found)
}

/// The value of one line without its quotes or its trailing comment, or `None` for a quote
/// that does not close or has text after it.
fn unquote(value: &str) -> Option<&str> {
    for quote in ['"', '\''] {
        if let Some(rest) = value.strip_prefix(quote) {
            let (inner, after) = rest.split_once(quote)?;
            let after = after.trim();
            return (after.is_empty() || after.starts_with('#')).then_some(inner);
        }
    }
    if value.starts_with('#') {
        return Some("");
    }
    let end = value
        .find(" #")
        .or_else(|| value.find("\t#"))
        .unwrap_or(value.len());
    Some(value[..end].trim_end())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const FILE: &str = "/home/mary/.molly/.env";

    /// Resolves settings over a made-up environment and one made-up env file at [`FILE`].
    /// Returns them with every path that was read.
    fn resolve(
        process: &[(&str, &str)],
        file: Option<&str>,
    ) -> (Result<Settings, SettingError>, Vec<PathBuf>) {
        let asked: RefCell<Vec<PathBuf>> = RefCell::new(Vec::new());
        let settings = Settings::resolve(
            &|name| {
                process
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, value)| (*value).to_owned())
            },
            &|path| {
                asked.borrow_mut().push(path.to_path_buf());
                match file {
                    Some(text) if path == Path::new(FILE) => Ok(text.to_owned()),
                    _ => Err(std::io::ErrorKind::NotFound.into()),
                }
            },
        );
        (settings, asked.into_inner())
    }

    const HOME: (&str, &str) = ("HOME", "/home/mary");

    fn exposed<'a>(settings: &'a Settings, name: &str) -> Option<&'a str> {
        settings.value(name).map(Secret::expose)
    }

    #[test]
    fn with_nothing_set_every_provider_is_allowed_and_no_value_is_set() {
        let (settings, asked) = resolve(&[HOME], None);
        let settings = settings.expect("settings");
        assert!(settings.allow_list().is_every());
        for name in FILE_NAMES {
            assert!(settings.value(name).is_none(), "{name}");
        }
        for kind in [
            ProviderKind::Ollama,
            ProviderKind::ClaudeCode,
            ProviderKind::AnthropicApi,
        ] {
            assert_eq!(settings.excluded(kind), None);
        }
        assert_eq!(asked, [PathBuf::from(FILE)]);
        assert!(Settings::default().allow_list().is_every());
    }

    #[test]
    fn the_env_file_is_read() {
        let file = "# Claude only\nMOLLY_PROVIDERS=claude\nexport MOLLY_CLAUDE_BIN=\"/opt/claude/bin/claude\"\n\nANTHROPIC_API_KEY='sk-ant-file-0001' # metered\nMOLLY_OLLAMA_URL=http://127.0.0.1:11500 # local\r\n";
        let (settings, _) = resolve(&[HOME], Some(file));
        let settings = settings.expect("settings");
        assert!(!settings.allow_list().allows(ProviderKind::Ollama));
        assert_eq!(
            settings
                .excluded(ProviderKind::Ollama)
                .map(|refusal| refusal.source),
            Some(Source::EnvFile)
        );
        assert_eq!(
            exposed(&settings, env::MOLLY_CLAUDE_BIN),
            Some("/opt/claude/bin/claude")
        );
        assert_eq!(
            exposed(&settings, env::ANTHROPIC_API_KEY),
            Some("sk-ant-file-0001")
        );
        assert_eq!(
            exposed(&settings, env::MOLLY_OLLAMA_URL),
            Some("http://127.0.0.1:11500")
        );
    }

    #[test]
    fn the_process_environment_wins_over_the_file() {
        let file = "MOLLY_PROVIDERS=ollama\nMOLLY_CLAUDE_BIN=/file/claude\nANTHROPIC_API_KEY=sk-ant-file-0002\n";
        let process = [
            HOME,
            ("MOLLY_PROVIDERS", "claude"),
            ("MOLLY_CLAUDE_BIN", "/process/claude"),
        ];
        let (settings, _) = resolve(&process, Some(file));
        let settings = settings.expect("settings");
        assert!(!settings.allow_list().allows(ProviderKind::Ollama));
        assert!(settings.allow_list().allows(ProviderKind::ClaudeCode));
        assert_eq!(
            settings
                .excluded(ProviderKind::Ollama)
                .map(|refusal| refusal.source),
            Some(Source::Process)
        );
        assert_eq!(
            exposed(&settings, env::MOLLY_CLAUDE_BIN),
            Some("/process/claude")
        );
        // A name the process does not set still comes from the file.
        assert_eq!(
            exposed(&settings, env::ANTHROPIC_API_KEY),
            Some("sk-ant-file-0002")
        );
    }

    #[test]
    fn an_empty_process_variable_is_unset_so_the_file_still_applies() {
        let file = "MOLLY_PROVIDERS=claude\n";
        for empty in ["", "  "] {
            let (settings, _) = resolve(&[HOME, ("MOLLY_PROVIDERS", empty)], Some(file));
            let settings = settings.expect("settings");
            assert!(
                !settings.allow_list().allows(ProviderKind::Ollama),
                "{empty:?}"
            );
        }
        // With no file either, an empty value is every provider, as an unset one is.
        let (settings, _) = resolve(&[HOME, ("MOLLY_PROVIDERS", "")], None);
        assert!(settings.expect("settings").allow_list().is_every());
    }

    #[test]
    fn the_file_is_molly_env_file_else_dot_env_in_the_molly_home() {
        let path = |process: &[(&str, &str)]| resolve(process, None).1;
        assert_eq!(path(&[HOME]), [PathBuf::from("/home/mary/.molly/.env")]);
        assert_eq!(
            path(&[HOME, ("MOLLY_HOME", "/srv/molly")]),
            [PathBuf::from("/srv/molly/.env")]
        );
        assert_eq!(
            path(&[("USERPROFILE", "/users/mary")]),
            [PathBuf::from("/users/mary/.molly/.env")]
        );
        // MOLLY_ENV_FILE wins over the Molly home, and the home file is then not read at all.
        let (settings, asked) = resolve(
            &[HOME, ("MOLLY_ENV_FILE", FILE), ("MOLLY_HOME", "/srv/molly")],
            Some("MOLLY_PROVIDERS=ollama\n"),
        );
        assert_eq!(asked, [PathBuf::from(FILE)]);
        assert!(
            !settings
                .expect("settings")
                .allow_list()
                .allows(ProviderKind::ClaudeCode)
        );
    }

    #[test]
    fn a_workspace_env_file_is_never_read() {
        // No home and no MOLLY_ENV_FILE: nothing is read, whatever the current directory holds.
        let (settings, asked) = resolve(&[], Some("MOLLY_PROVIDERS=ollama\n"));
        assert!(settings.expect("settings").allow_list().is_every());
        assert_eq!(asked, Vec::<PathBuf>::new());
        // A relative home is not used: `.env` under it would be relative to the workspace.
        for home in [
            ("MOLLY_HOME", "."),
            ("MOLLY_HOME", "state/molly"),
            ("HOME", ""),
        ] {
            let (settings, asked) = resolve(&[home], None);
            assert!(settings.is_ok(), "{home:?}");
            assert_eq!(asked, Vec::<PathBuf>::new(), "{home:?}");
        }
        // A relative MOLLY_ENV_FILE is refused by name and nothing is read.
        for relative in [".env", "./.env", "app/.env", "../.env"] {
            let (settings, asked) = resolve(&[HOME, ("MOLLY_ENV_FILE", relative)], None);
            assert_eq!(settings.err(), Some(SettingError::EnvFileNotAbsolute));
            assert_eq!(asked, Vec::<PathBuf>::new(), "{relative}");
        }
        // Every path Molly reads is absolute and ends in the file it was told about.
        let (_, asked) = resolve(&[HOME], None);
        assert!(asked.iter().all(|path| path.is_absolute()));
        let text = SettingError::EnvFileNotAbsolute.to_string();
        assert!(text.starts_with("env_file_unreadable: MOLLY_ENV_FILE must be an absolute path"));
    }

    #[test]
    fn only_the_four_setting_names_are_kept_from_the_file() {
        let file = "APP_KEY=base64:app-secret-0003\nDATABASE_URL=\"mysql://root:db-secret-0004@db/app\nMOLLY_HOME=/elsewhere\nMOLLY_ENV_FILE=/elsewhere/.env\nOPENAI_API_KEY=sk-other-0005\nMOLLY_PROVIDERS=claude-code\n";
        let (settings, asked) = resolve(&[HOME], Some(file));
        let settings = settings.expect("settings");
        assert_eq!(settings.values.len(), 0);
        assert_eq!(settings.allow_list().allowed(), [ProviderKind::ClaudeCode]);
        // The file cannot move itself or the Molly home.
        assert_eq!(asked, [PathBuf::from(FILE)]);
        let debug = format!("{settings:?}");
        for secret in [
            "app-secret-0003",
            "db-secret-0004",
            "sk-other-0005",
            "/elsewhere",
        ] {
            assert!(!debug.contains(secret), "{debug}");
        }
    }

    #[test]
    fn a_value_from_the_file_never_appears_in_output_or_errors() {
        // A good file: Debug prints no value.
        let file = "MOLLY_CLAUDE_BIN=/secret-bin-0006/claude\nANTHROPIC_API_KEY=sk-ant-secret-0007\nMOLLY_OLLAMA_URL=http://user:secret-0008@127.0.0.1:11434\n";
        let (settings, _) = resolve(&[HOME], Some(file));
        let debug = format!("{:?}", settings.expect("settings"));
        for secret in ["secret-bin-0006", "sk-ant-secret-0007", "secret-0008"] {
            assert!(!debug.contains(secret), "{debug}");
        }
        // A bad allow-list, a bad line and a quote that does not close: each error names its
        // code and line and repeats nothing of the file.
        let cases = [
            (
                "MOLLY_PROVIDERS=sk-ant-secret-0009\n",
                "providers_setting_invalid: entry 1 of MOLLY_PROVIDERS",
            ),
            (
                "MOLLY_PROVIDERS=claude,sk-ant-secret-0009\n",
                "providers_setting_invalid: entry 2 of MOLLY_PROVIDERS",
            ),
            (
                "\nsk-ant-secret-0009\n",
                "env_file_invalid: line 2 of the Molly env file has no `=`",
            ),
            (
                "sk-ant secret-0009=1\n",
                "env_file_invalid: line 1 of the Molly env file does not start with a variable name",
            ),
            (
                "ANTHROPIC_API_KEY=\"sk-ant-secret-0009\n",
                "env_file_invalid: line 1 of the Molly env file has a quote that does not close",
            ),
            (
                "ANTHROPIC_API_KEY=a\nANTHROPIC_API_KEY=sk-ant-secret-0009\n",
                "env_file_invalid: line 2 of the Molly env file sets a name an earlier line set",
            ),
        ];
        for (file, starts) in cases {
            let (settings, _) = resolve(&[HOME], Some(file));
            let error = settings.expect_err(file);
            for text in [error.to_string(), format!("{error:?}")] {
                assert!(!text.contains("secret-0009"), "{text}");
            }
            assert!(error.to_string().starts_with(starts), "{error}");
        }
        // The allow-list error says where the value was read.
        let (settings, _) = resolve(&[HOME], Some("MOLLY_PROVIDERS=nope\n"));
        assert!(
            settings
                .expect_err("bad")
                .to_string()
                .ends_with("It was read from the Molly env file.")
        );
        let error = Settings::with_providers("nope").expect_err("bad");
        assert!(
            error
                .to_string()
                .ends_with("It was read from the process environment.")
        );
    }

    #[test]
    fn a_named_file_that_cannot_be_read_is_an_error_and_a_missing_default_file_is_not() {
        let (settings, _) = resolve(&[HOME, ("MOLLY_ENV_FILE", "/nowhere/.env")], None);
        let error = settings.expect_err("unreadable");
        assert_eq!(
            error,
            SettingError::EnvFileUnreadable {
                kind: std::io::ErrorKind::NotFound
            }
        );
        let text = error.to_string();
        assert!(text.starts_with("env_file_unreadable: "), "{text}");
        assert!(!text.contains("/nowhere"), "{text}");
        let (settings, _) = resolve(&[HOME], None);
        assert!(settings.is_ok());
        // The default file is there and cannot be read: an error, never "every provider".
        let denied = Settings::resolve(
            &|name| (name == "HOME").then(|| "/home/mary".to_owned()),
            &|_| Err(std::io::ErrorKind::PermissionDenied.into()),
        );
        assert_eq!(
            denied.err(),
            Some(SettingError::EnvFileUnreadable {
                kind: std::io::ErrorKind::PermissionDenied
            })
        );
    }

    #[test]
    fn values_keep_their_text_and_lose_only_quotes_and_comments() {
        let value = |line: &str| {
            parse_env_file(line)
                .expect("a file")
                .pop()
                .map(|(_, value)| value.expose().to_owned())
        };
        assert_eq!(
            value("MOLLY_CLAUDE_BIN=/a b/claude"),
            Some("/a b/claude".to_owned())
        );
        assert_eq!(
            value("MOLLY_CLAUDE_BIN = /a/claude  "),
            Some("/a/claude".to_owned())
        );
        assert_eq!(
            value("MOLLY_CLAUDE_BIN=\"/a #b/claude\" # note"),
            Some("/a #b/claude".to_owned())
        );
        assert_eq!(
            value("MOLLY_CLAUDE_BIN='$HOME/claude'"),
            Some("$HOME/claude".to_owned())
        );
        assert_eq!(value("MOLLY_CLAUDE_BIN=/a#b"), Some("/a#b".to_owned()));
        assert_eq!(value("ANTHROPIC_API_KEY="), Some(String::new()));
        assert_eq!(value("ANTHROPIC_API_KEY= # none"), Some(String::new()));
        assert_eq!(
            value("\u{feff}export  MOLLY_PROVIDERS=claude"),
            Some("claude".to_owned())
        );
        assert_eq!(value("# MOLLY_PROVIDERS=claude"), None);
        assert!(parse_env_file("MOLLY_CLAUDE_BIN=\"/a\" b").is_err());
    }

    #[test]
    fn a_blank_value_in_the_file_means_unset() {
        // `ANTHROPIC_API_KEY=` left blank in the file is the same as no key.
        let (settings, _) = resolve(&[HOME], Some("ANTHROPIC_API_KEY=\nMOLLY_PROVIDERS=\n"));
        let settings = settings.expect("settings");
        assert!(settings.allow_list().is_every());
        assert_eq!(settings.excluded(ProviderKind::Ollama), None);
        assert_eq!(exposed(&settings, env::ANTHROPIC_API_KEY), None);
    }

    #[test]
    fn a_run_is_refused_only_when_every_provider_of_its_workflow_is_left_out() {
        let ids = |ids: &[&str]| {
            ids.iter()
                .map(|id| (*id).to_owned())
                .collect::<Vec<String>>()
        };
        let claude = Settings::with_providers("claude").expect("settings");
        // A local-only workflow asks Ollama and nothing else.
        let refusal = claude
            .check_workflow(&ids(&["ollama"]))
            .expect_err("refused");
        assert_eq!(refusal.kind, ProviderKind::Ollama);
        assert!(refusal.to_string().starts_with(
            "provider_excluded: MOLLY_PROVIDERS in the process environment leaves out provider `ollama`"
        ));
        assert_eq!(claude.check_workflow(&ids(&["claude-code"])), Ok(()));
        assert_eq!(
            claude.check_workflow(&ids(&["ollama", "claude-code"])),
            Ok(())
        );
        let local = Settings::with_providers("ollama").expect("settings");
        assert_eq!(local.check_workflow(&ids(&["ollama"])), Ok(()));
        let refusal = local
            .check_workflow(&ids(&["claude-code", "anthropic-api"]))
            .expect_err("refused");
        assert_eq!(refusal.kind, ProviderKind::ClaudeCode);
        // Unset: every workflow starts, as before.
        for listed in [ids(&["ollama"]), ids(&["claude-code"]), ids(&[])] {
            assert_eq!(Settings::default().check_workflow(&listed), Ok(()));
        }
    }
}
