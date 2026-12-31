//! Provider settings from the process environment and the Molly env file.
//!
//! Three names are settings: `MOLLY_PROVIDERS`, `MOLLY_CLAUDE_BIN` and `MOLLY_OLLAMA_URL`. Each
//! is read from the process environment first. A name the process does not set, or sets to a
//! blank value, is read from the Molly env file: the file `MOLLY_ENV_FILE` names, else `.env`
//! in Molly's home (`molly_settings::process_named_home`). `docs/providers.md` explains it.
//!
//! The file is never looked for in the working directory or in a repository: a project's own
//! `.env` belongs to that project. Every other line of the file is skipped and its value is not
//! kept, and nothing from the file is put into the environment of this process.
//!
//! `ANTHROPIC_API_KEY` is not a line of the file. The redactors learn the secrets of a process
//! from its environment, so a key that is only in a file would not be removed from output.

use std::ffi::OsString;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::allow::{AllowList, AllowListError};
use crate::env;

/// The code of a Molly env file that cannot be read.
pub const ENV_FILE_UNREADABLE: &str = "env_file_unreadable";

/// The code of a Molly env file with a line that is not `NAME=value`.
pub const ENV_FILE_INVALID: &str = "env_file_invalid";

/// The names read from the Molly env file. Nothing else in the file is kept.
pub const FILE_NAMES: [&str; 3] = [
    env::MOLLY_PROVIDERS,
    env::MOLLY_CLAUDE_BIN,
    env::MOLLY_OLLAMA_URL,
];

/// The largest env file Molly reads.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Why the provider settings could not be read. Until it is fixed, Molly contacts no provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderSettingsError {
    /// `MOLLY_PROVIDERS` is not a list of providers.
    Providers {
        error: AllowListError,
        /// Whether the value is a line of the env file, not a variable of the process.
        in_file: bool,
    },
    /// `MOLLY_ENV_FILE` is not an absolute path, so it could name a file of a repository.
    EnvFileNotAbsolute,
    /// The env file cannot be read, or `MOLLY_ENV_FILE` (`named`) names no file.
    EnvFileUnreadable { named: bool, reason: String },
    /// Line `line` (counted from 1) of the env file is not `NAME=value`.
    EnvFileInvalid { line: usize, problem: &'static str },
}

impl fmt::Display for ProviderSettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderSettingsError::Providers {
                error,
                in_file: false,
            } => write!(f, "{error}"),
            ProviderSettingsError::Providers {
                error,
                in_file: true,
            } => write!(f, "{error} The value is a line of the Molly env file."),
            ProviderSettingsError::EnvFileNotAbsolute => write!(
                f,
                "{ENV_FILE_UNREADABLE}: {name} is not an absolute path. Molly reads no env file from the working directory, which can be the repository it works on. Use an absolute path, or unset {name} to read .env in Molly's home.",
                name = env::MOLLY_ENV_FILE
            ),
            ProviderSettingsError::EnvFileUnreadable {
                named: true,
                reason,
            } => write!(
                f,
                "{ENV_FILE_UNREADABLE}: the file {name} names could not be read ({reason}). Correct the path or the file, or unset {name} to read .env in Molly's home. Molly contacts no provider until then.",
                name = env::MOLLY_ENV_FILE
            ),
            ProviderSettingsError::EnvFileUnreadable {
                named: false,
                reason,
            } => write!(
                f,
                "{ENV_FILE_UNREADABLE}: .env in Molly's home could not be read ({reason}). Correct the file or remove it. Molly contacts no provider until then."
            ),
            ProviderSettingsError::EnvFileInvalid { line, problem } => write!(
                f,
                "{ENV_FILE_INVALID}: line {line} of the Molly env file {problem}. Each line is NAME=value, a comment that starts with #, or empty. Molly contacts no provider until the file is valid."
            ),
        }
    }
}

impl std::error::Error for ProviderSettingsError {}

/// The provider settings of one process: its environment, then the Molly env file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderSettings {
    allow: AllowList,
    claude_bin: Option<String>,
    ollama_url: Option<String>,
}

impl ProviderSettings {
    /// The settings that `lookup` (the process environment) and the env file give. `home` is
    /// Molly's home when a variable names it, and `read` reads a file, so a test needs neither
    /// a real environment nor a real home.
    ///
    /// # Errors
    ///
    /// [`ProviderSettingsError`] for an env file that cannot be used and for a
    /// `MOLLY_PROVIDERS` that is not a list of providers.
    pub fn resolve(
        lookup: &dyn Fn(&str) -> Option<OsString>,
        home: Option<&str>,
        read: &dyn Fn(&Path) -> std::io::Result<String>,
    ) -> Result<ProviderSettings, ProviderSettingsError> {
        let file = match env_file_path(lookup, home)? {
            None => Vec::new(),
            Some((path, named)) => match read(&path) {
                Ok(text) => parse_env_file(&text)?,
                // The default file is optional. A file `MOLLY_ENV_FILE` names is not.
                Err(error) if !named && is_missing(&error) => Vec::new(),
                Err(error) => {
                    return Err(ProviderSettingsError::EnvFileUnreadable {
                        named,
                        reason: error.to_string(),
                    });
                }
            },
        };
        // A value of the process wins. One that is blank counts as unset, so the line of the
        // file still applies: an empty variable never widens a file that says `claude`.
        let setting = |name: &str, is_blank: &dyn Fn(&str) -> bool| {
            let process = lookup(name)
                .and_then(|value| value.into_string().ok())
                .filter(|value| !is_blank(value));
            let in_file = process.is_none();
            process
                .or_else(|| {
                    file.iter()
                        .find(|(known, _)| *known == name)
                        .map(|(_, value)| value.clone())
                        .filter(|value| !is_blank(value))
                })
                .map(|value| (value, in_file))
        };
        // Each name keeps the rule that says when its variable is unset.
        let trimmed_blank = |value: &str| value.trim().is_empty();
        if lookup(env::MOLLY_PROVIDERS).is_some_and(|value| value.to_str().is_none()) {
            return Err(ProviderSettingsError::Providers {
                error: AllowListError::not_utf8(),
                in_file: false,
            });
        }
        let allow = match setting(env::MOLLY_PROVIDERS, &AllowList::is_blank) {
            Some((value, in_file)) => AllowList::parse(&value)
                .map_err(|error| ProviderSettingsError::Providers { error, in_file })?,
            None => AllowList::default(),
        };
        Ok(ProviderSettings {
            allow,
            claude_bin: setting(env::MOLLY_CLAUDE_BIN, &trimmed_blank).map(|(value, _)| value),
            ollama_url: setting(env::MOLLY_OLLAMA_URL, &str::is_empty).map(|(value, _)| value),
        })
    }

    /// The settings of this process: its environment, then the Molly env file. The file is
    /// read each time, so a long-running `molly-core serve` follows an edit.
    ///
    /// # Errors
    ///
    /// The same as [`ProviderSettings::resolve`].
    pub fn of_process() -> Result<ProviderSettings, ProviderSettingsError> {
        ProviderSettings::resolve(
            &|name| std::env::var_os(name),
            molly_settings::process_named_home().as_deref(),
            &read_env_file,
        )
    }

    /// The providers Molly may contact (`MOLLY_PROVIDERS`).
    #[must_use]
    pub fn allow_list(&self) -> &AllowList {
        &self.allow
    }

    /// The path of the `claude` program (`MOLLY_CLAUDE_BIN`), when it is set.
    #[must_use]
    pub fn claude_bin(&self) -> Option<&str> {
        self.claude_bin.as_deref()
    }

    /// Ollama's address (`MOLLY_OLLAMA_URL`), when it is set.
    #[must_use]
    pub fn ollama_url(&self) -> Option<&str> {
        self.ollama_url.as_deref()
    }
}

/// Whether reading the default file failed because there is no such file. A home that is not
/// a folder (`HOME=/dev/null`) has no file either.
fn is_missing(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// The text of the real env file. It reads no more than [`MAX_FILE_BYTES`] and one byte, so a
/// path that never ends, such as `/dev/zero`, is refused like a file that is too large.
fn read_env_file(path: &Path) -> std::io::Result<String> {
    let invalid = |reason: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, reason);
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid("the file is larger than 64 KB"));
    }
    String::from_utf8(bytes).map_err(|_| invalid("the file is not UTF-8 text"))
}

/// Where the env file is, and whether `MOLLY_ENV_FILE` named it: that path, else `.env` in
/// `home`. `None` when no variable names a home, which is when Molly's home is in the temp
/// directory, a folder every account may write to. A path that is not absolute is never the
/// answer, because it would be read from the working directory.
fn env_file_path(
    lookup: &dyn Fn(&str) -> Option<OsString>,
    home: Option<&str>,
) -> Result<Option<(PathBuf, bool)>, ProviderSettingsError> {
    let named =
        lookup(env::MOLLY_ENV_FILE).filter(|value| !value.to_string_lossy().trim().is_empty());
    if let Some(named) = named {
        let path = PathBuf::from(named);
        if !path.is_absolute() {
            return Err(ProviderSettingsError::EnvFileNotAbsolute);
        }
        return Ok(Some((path, true)));
    }
    Ok(home
        .map(|home| PathBuf::from(format!("{home}/.env")))
        .filter(|path| path.is_absolute())
        .map(|path| (path, false)))
}

/// The settings in the text of an env file. A line is `NAME=value`, optionally after
/// `export `, a `#` comment, or empty. A value may be in single or double quotes, which are
/// removed and nothing inside them is changed. An unquoted value ends at ` #`. There is no
/// `$VAR` expansion and no value over several lines.
fn parse_env_file(text: &str) -> Result<Vec<(&'static str, String)>, ProviderSettingsError> {
    let invalid = |line: usize, problem: &'static str| ProviderSettingsError::EnvFileInvalid {
        line,
        problem,
    };
    let mut found: Vec<(&'static str, String)> = Vec::new();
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
        // A name that is not a setting is skipped before its value is looked at.
        let Some(owned) = FILE_NAMES.into_iter().find(|known| *known == name) else {
            continue;
        };
        if found.iter().any(|(known, _)| *known == owned) {
            return Err(invalid(number, "sets a name an earlier line set"));
        }
        let value = unquote(value.trim()).ok_or_else(|| {
            invalid(
                number,
                "has a quote that does not close, or text after the closing quote",
            )
        })?;
        found.push((owned, value.to_owned()));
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
        .match_indices('#')
        .find(|(index, _)| value[..*index].ends_with([' ', '\t']))
        .map_or(value.len(), |(index, _)| index);
    Some(value[..end].trim_end())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::ProviderKind;

    const HOME: &str = "/Users/someone/.molly";
    const FILE: &str = "/Users/someone/.molly/.env";

    /// Resolves settings over a made-up environment, the home [`HOME`] and one made-up env file
    /// at [`FILE`]. Returns them with every path that was read.
    fn resolve_in(
        process: &[(&str, &str)],
        home: Option<&str>,
        file: Option<&str>,
    ) -> (
        Result<ProviderSettings, ProviderSettingsError>,
        Vec<PathBuf>,
    ) {
        let asked: RefCell<Vec<PathBuf>> = RefCell::new(Vec::new());
        let settings = ProviderSettings::resolve(
            &|name| {
                process
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, value)| value.into())
            },
            home,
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

    fn resolve(
        process: &[(&str, &str)],
        file: Option<&str>,
    ) -> Result<ProviderSettings, ProviderSettingsError> {
        resolve_in(process, Some(HOME), file).0
    }

    fn allowed(settings: &ProviderSettings) -> Vec<&'static str> {
        [
            ProviderKind::Ollama,
            ProviderKind::ClaudeCode,
            ProviderKind::AnthropicApi,
        ]
        .into_iter()
        .filter(|kind| settings.allow_list().allows(*kind))
        .map(ProviderKind::as_str)
        .collect()
    }

    const EVERY: [&str; 3] = ["ollama", "claude-code", "anthropic-api"];
    const CLAUDE: [&str; 2] = ["claude-code", "anthropic-api"];

    #[test]
    fn with_no_file_and_no_variable_every_provider_is_allowed() {
        let (settings, asked) = resolve_in(&[], Some(HOME), None);
        let settings = settings.expect("settings");
        assert_eq!(settings, ProviderSettings::default());
        assert_eq!(allowed(&settings), EVERY);
        assert_eq!(settings.claude_bin(), None);
        assert_eq!(settings.ollama_url(), None);
        // The default file was looked for, and its absence is not an error.
        assert_eq!(asked, [PathBuf::from(FILE)]);
    }

    #[test]
    fn the_env_file_is_read() {
        let file = "# Claude only\nMOLLY_PROVIDERS=claude\nexport MOLLY_CLAUDE_BIN=\"/opt/claude/bin/claude\"\n\nMOLLY_OLLAMA_URL=http://127.0.0.1:11500 # local\r\n";
        let settings = resolve(&[], Some(file)).expect("settings");
        assert_eq!(allowed(&settings), CLAUDE);
        assert_eq!(settings.claude_bin(), Some("/opt/claude/bin/claude"));
        assert_eq!(settings.ollama_url(), Some("http://127.0.0.1:11500"));
    }

    #[test]
    fn the_process_environment_wins_over_the_file() {
        let file = "MOLLY_PROVIDERS=ollama\nMOLLY_CLAUDE_BIN=/file/claude\nMOLLY_OLLAMA_URL=http://127.0.0.1:11500\n";
        let process = [
            ("MOLLY_PROVIDERS", "claude"),
            ("MOLLY_CLAUDE_BIN", "/process/claude"),
        ];
        let settings = resolve(&process, Some(file)).expect("settings");
        assert_eq!(allowed(&settings), CLAUDE);
        assert_eq!(settings.claude_bin(), Some("/process/claude"));
        // A name the process does not set still comes from the file.
        assert_eq!(settings.ollama_url(), Some("http://127.0.0.1:11500"));
        // `all` in the process widens a file that says `claude`.
        let settings = resolve(
            &[("MOLLY_PROVIDERS", "all")],
            Some("MOLLY_PROVIDERS=claude\n"),
        )
        .expect("all");
        assert_eq!(allowed(&settings), EVERY);
        // A line of the file that the process overrides is not read as a list.
        let settings = resolve(
            &[("MOLLY_PROVIDERS", "ollama")],
            Some("MOLLY_PROVIDERS=mistral\n"),
        )
        .expect("the process value");
        assert_eq!(allowed(&settings), ["ollama"]);
    }

    #[test]
    fn a_blank_process_variable_is_unset_so_the_file_still_applies() {
        let file = "MOLLY_PROVIDERS=claude\nMOLLY_CLAUDE_BIN=/file/claude\n";
        for blank in ["", "  ", " \t\n"] {
            let process = [("MOLLY_PROVIDERS", blank), ("MOLLY_CLAUDE_BIN", blank)];
            let settings = resolve(&process, Some(file)).expect("settings");
            assert_eq!(allowed(&settings), CLAUDE, "{blank:?}");
            assert_eq!(settings.claude_bin(), Some("/file/claude"), "{blank:?}");
        }
        // With no file either, a blank value is every provider, as an unset one is.
        let settings = resolve(&[("MOLLY_PROVIDERS", "")], None).expect("settings");
        assert_eq!(allowed(&settings), EVERY);
    }

    #[test]
    fn a_blank_line_of_the_file_sets_nothing() {
        let file = "MOLLY_PROVIDERS=\nMOLLY_CLAUDE_BIN=\"\"\nMOLLY_OLLAMA_URL= # none\n";
        let settings = resolve(&[], Some(file)).expect("settings");
        assert_eq!(settings, ProviderSettings::default());
    }

    #[test]
    fn the_file_is_molly_env_file_else_dot_env_in_the_home() {
        let asked = |process: &[(&str, &str)], home| resolve_in(process, home, None).1;
        assert_eq!(asked(&[], Some(HOME)), [PathBuf::from(FILE)]);
        assert_eq!(
            asked(&[], Some("/srv/molly")),
            [PathBuf::from("/srv/molly/.env")]
        );
        // A blank MOLLY_ENV_FILE is unset.
        assert_eq!(
            asked(&[("MOLLY_ENV_FILE", " ")], Some(HOME)),
            [PathBuf::from(FILE)]
        );
        // MOLLY_ENV_FILE wins over the home, and the file of the home is then not read at all.
        let (settings, asked) = resolve_in(
            &[("MOLLY_ENV_FILE", FILE)],
            Some("/srv/molly"),
            Some("MOLLY_PROVIDERS=ollama\n"),
        );
        assert_eq!(asked, [PathBuf::from(FILE)]);
        assert_eq!(allowed(&settings.expect("settings")), ["ollama"]);
    }

    #[test]
    fn an_env_file_of_the_working_directory_is_never_read() {
        // No home that a variable names and no MOLLY_ENV_FILE: nothing is read, whatever the
        // working directory holds.
        let (settings, asked) = resolve_in(&[], None, Some("MOLLY_PROVIDERS=ollama\n"));
        assert_eq!(settings, Ok(ProviderSettings::default()));
        assert_eq!(asked, Vec::<PathBuf>::new());
        // A relative home is not used: `.env` under it would be relative to the working
        // directory.
        for home in [".", "state/molly", "0", "~/.molly"] {
            let (settings, asked) = resolve_in(&[], Some(home), None);
            assert_eq!(settings, Ok(ProviderSettings::default()), "{home}");
            assert_eq!(asked, Vec::<PathBuf>::new(), "{home}");
        }
        // A relative MOLLY_ENV_FILE is refused by name and nothing is read.
        for relative in [".env", "./.env", "app/.env", "../.env"] {
            let (settings, asked) = resolve_in(&[("MOLLY_ENV_FILE", relative)], Some(HOME), None);
            let error = settings.expect_err(relative);
            assert_eq!(error, ProviderSettingsError::EnvFileNotAbsolute);
            assert!(
                error
                    .to_string()
                    .starts_with("env_file_unreadable: MOLLY_ENV_FILE is not an absolute path."),
                "{error}"
            );
            assert_eq!(asked, Vec::<PathBuf>::new(), "{relative}");
        }
    }

    #[test]
    fn only_the_three_settings_are_kept_from_the_file() {
        let file = "APP_KEY=base64:app-secret-0003\nDATABASE_URL=\"mysql://root:db-secret-0004@db/app\nMOLLY_HOME=/elsewhere\nMOLLY_ENV_FILE=/elsewhere/.env\nANTHROPIC_API_KEY=sk-ant-secret-0005\nMOLLY_PROVIDERS=claude-code\n";
        let (settings, asked) = resolve_in(&[], Some(HOME), Some(file));
        let settings = settings.expect("settings");
        assert_eq!(allowed(&settings), ["claude-code"]);
        assert_eq!(settings.claude_bin(), None);
        assert_eq!(settings.ollama_url(), None);
        // The file cannot move itself or the home.
        assert_eq!(asked, [PathBuf::from(FILE)]);
        let debug = format!("{settings:?}");
        for other in ["secret-0003", "secret-0004", "secret-0005", "/elsewhere"] {
            assert!(!debug.contains(other), "{debug}");
        }
        assert_eq!(
            parse_env_file(file).expect("lines"),
            [("MOLLY_PROVIDERS", "claude-code".to_owned())]
        );
    }

    #[test]
    fn a_file_that_is_not_lines_of_name_and_value_is_an_error() {
        let cases = [
            (
                "\nsecret-0009\n",
                "env_file_invalid: line 2 of the Molly env file has no `=`.",
            ),
            (
                "MOLLY_PROVIDERS=claude\nsecret 0009=1\n",
                "env_file_invalid: line 2 of the Molly env file does not start with a variable name.",
            ),
            (
                "MOLLY_CLAUDE_BIN=\"/secret-0009/claude\n",
                "env_file_invalid: line 1 of the Molly env file has a quote that does not close, or text after the closing quote.",
            ),
            (
                "MOLLY_CLAUDE_BIN='/a' secret-0009\n",
                "env_file_invalid: line 1 of the Molly env file has a quote that does not close, or text after the closing quote.",
            ),
            (
                "MOLLY_PROVIDERS=claude\n\nMOLLY_PROVIDERS=secret-0009\n",
                "env_file_invalid: line 3 of the Molly env file sets a name an earlier line set.",
            ),
        ];
        for (file, starts) in cases {
            // The process sets every name, and the file is still an error: nothing is contacted
            // under a file that Molly cannot read as a whole.
            let process = [
                ("MOLLY_PROVIDERS", "all"),
                ("MOLLY_CLAUDE_BIN", "claude"),
                ("MOLLY_OLLAMA_URL", "http://127.0.0.1:11434"),
            ];
            for process in [&process[..], &[]] {
                let error = resolve(process, Some(file)).expect_err(file);
                let text = error.to_string();
                assert!(text.starts_with(starts), "{text}");
                assert!(
                    text.ends_with("Molly contacts no provider until the file is valid."),
                    "{text}"
                );
                // The error names a line and repeats nothing of it.
                for text in [text, format!("{error:?}")] {
                    assert!(!text.contains("0009"), "{text}");
                }
            }
        }
    }

    #[test]
    fn a_list_that_is_not_a_list_says_where_it_was_read() {
        let error = resolve(&[], Some("MOLLY_PROVIDERS=claude,mistral\n")).expect_err("a file");
        assert_eq!(
            error.to_string(),
            format!(
                "{} The value is a line of the Molly env file.",
                AllowList::parse("claude,mistral").expect_err("a list")
            )
        );
        assert!(
            error
                .to_string()
                .starts_with("providers_invalid: MOLLY_PROVIDERS names \"mistral\"")
        );
        // The same value in the process reads as it did before there was a file.
        let error =
            resolve(&[("MOLLY_PROVIDERS", "claude,mistral")], None).expect_err("a variable");
        assert_eq!(
            error.to_string(),
            AllowList::parse("claude,mistral")
                .expect_err("a list")
                .to_string()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_process_variable_that_is_not_text_is_an_error_whatever_the_file_says() {
        use std::os::unix::ffi::OsStringExt;

        let settings = ProviderSettings::resolve(
            &|name| (name == "MOLLY_PROVIDERS").then(|| OsString::from_vec(vec![0x63, 0xff])),
            Some(HOME),
            &|_| Ok("MOLLY_PROVIDERS=claude\n".to_owned()),
        );
        let error = settings.expect_err("not text").to_string();
        assert!(
            error.starts_with("providers_invalid: MOLLY_PROVIDERS is not UTF-8 text."),
            "{error}"
        );
    }

    #[test]
    fn a_named_file_that_cannot_be_read_is_an_error_and_a_missing_default_file_is_not() {
        let named = [("MOLLY_ENV_FILE", "/Users/someone/nowhere/.env")];
        let error = resolve(&named, None).expect_err("unreadable");
        let text = error.to_string();
        assert!(
            text.starts_with(
                "env_file_unreadable: the file MOLLY_ENV_FILE names could not be read (entity not found)."
            ),
            "{text}"
        );
        assert!(
            text.ends_with("Molly contacts no provider until then."),
            "{text}"
        );
        // The error does not repeat the path.
        assert!(!text.contains("nowhere"), "{text}");

        // The default file: missing is no file, and so is a home that is not a folder.
        let default = |kind: std::io::ErrorKind| {
            ProviderSettings::resolve(&|_| None, Some(HOME), &|_| Err(kind.into()))
        };
        for missing in [
            std::io::ErrorKind::NotFound,
            std::io::ErrorKind::NotADirectory,
        ] {
            assert_eq!(default(missing), Ok(ProviderSettings::default()));
        }
        // It is there and cannot be read: an error, never "every provider".
        let text = default(std::io::ErrorKind::PermissionDenied)
            .expect_err("denied")
            .to_string();
        assert!(
            text.starts_with(
                "env_file_unreadable: .env in Molly's home could not be read (permission denied)."
            ),
            "{text}"
        );
    }

    #[test]
    fn values_keep_their_text_and_lose_only_quotes_and_comments() {
        let value = |line: &str| {
            parse_env_file(line)
                .expect("a file")
                .pop()
                .map(|(_, value)| value)
        };
        let text = |text: &str| Some(text.to_owned());
        assert_eq!(value("MOLLY_CLAUDE_BIN=/a b/claude"), text("/a b/claude"));
        assert_eq!(value("MOLLY_CLAUDE_BIN = /a/claude  "), text("/a/claude"));
        assert_eq!(
            value("MOLLY_CLAUDE_BIN=\"/a #b/claude\" # note"),
            text("/a #b/claude")
        );
        assert_eq!(
            value("MOLLY_CLAUDE_BIN='$HOME/claude'"),
            text("$HOME/claude")
        );
        assert_eq!(value("MOLLY_CLAUDE_BIN=/a#b"), text("/a#b"));
        assert_eq!(
            value("MOLLY_CLAUDE_BIN=/a\t# tab, then # space"),
            text("/a")
        );
        assert_eq!(value("MOLLY_PROVIDERS="), text(""));
        assert_eq!(value("MOLLY_PROVIDERS= # none"), text(""));
        assert_eq!(
            value("\u{feff}export  MOLLY_PROVIDERS=claude, ollama"),
            text("claude, ollama")
        );
        assert_eq!(value("# MOLLY_PROVIDERS=claude"), None);
        assert_eq!(value("   \n\t\n"), None);
    }

    /// `lefthook.yml` runs the tests under `MOLLY_ENV_FILE=/dev/null`, so that the env file of
    /// the person who pushes is not read.
    #[cfg(unix)]
    #[test]
    fn dev_null_is_an_env_file_with_no_line() {
        let named = |path: &'static str| {
            ProviderSettings::resolve(
                &|name| (name == "MOLLY_ENV_FILE").then(|| path.into()),
                Some(HOME),
                &read_env_file,
            )
        };
        assert_eq!(named("/dev/null"), Ok(ProviderSettings::default()));
        // A path that never ends is read no further than a file that is too large.
        let error = named("/dev/zero").expect_err("endless").to_string();
        assert!(error.contains("(the file is larger than 64 KB)"), "{error}");
    }

    /// A folder of the temp directory that is removed when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!(
                "molly-env-file-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_nanos())
            ));
            std::fs::create_dir_all(&path).expect("folder");
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_real_file_is_read_from_the_home_that_is_passed_in() {
        let folder = Folder::new("real");
        let home = folder.0.to_str().expect("utf-8 path");
        let read = |process: &[(&str, &str)]| {
            ProviderSettings::resolve(
                &|name| {
                    process
                        .iter()
                        .find(|(known, _)| *known == name)
                        .map(|(_, value)| value.into())
                },
                Some(home),
                &read_env_file,
            )
        };
        // No file yet.
        assert_eq!(read(&[]), Ok(ProviderSettings::default()));

        std::fs::write(folder.0.join(".env"), "MOLLY_PROVIDERS=claude\n").expect("file");
        assert_eq!(allowed(&read(&[]).expect("settings")), CLAUDE);

        // A file that MOLLY_ENV_FILE names, in another folder.
        let other = folder.0.join("other.env");
        std::fs::write(&other, "MOLLY_PROVIDERS=ollama\n").expect("file");
        let named = other.to_str().expect("utf-8 path");
        assert_eq!(
            allowed(&read(&[("MOLLY_ENV_FILE", named)]).expect("settings")),
            ["ollama"]
        );

        // A folder where the file should be, a file that is not text and a file that is too
        // large are all unreadable.
        let directory = folder.0.join("a-folder");
        std::fs::create_dir(&directory).expect("folder");
        let binary = folder.0.join("binary.env");
        std::fs::write(&binary, [0x4d, 0xff, 0xfe]).expect("file");
        let large = folder.0.join("large.env");
        std::fs::write(&large, "#".repeat(64 * 1024 + 1)).expect("file");
        for path in [&directory, &binary, &large] {
            let named = path.to_str().expect("utf-8 path");
            let error = read(&[("MOLLY_ENV_FILE", named)])
                .expect_err(named)
                .to_string();
            assert!(
                error.starts_with("env_file_unreadable: the file MOLLY_ENV_FILE names"),
                "{error}"
            );
            assert!(!error.contains(home), "{error}");
        }
        let reason = |path: &Path| {
            read(&[("MOLLY_ENV_FILE", path.to_str().expect("utf-8 path"))])
                .expect_err("unreadable")
                .to_string()
        };
        let error = reason(&large);
        assert!(error.contains("(the file is larger than 64 KB)"), "{error}");
        let error = reason(&binary);
        assert!(error.contains("(the file is not UTF-8 text)"), "{error}");
        // A file of exactly the largest size is read.
        std::fs::write(&large, "#".repeat(64 * 1024)).expect("file");
        let named = [("MOLLY_ENV_FILE", large.to_str().expect("utf-8 path"))];
        assert_eq!(read(&named), Ok(ProviderSettings::default()));
    }
}
