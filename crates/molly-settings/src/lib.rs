//! Rust port of Molly's settings store and journal export (MOLLY-RUST-08, MME-9514).
//!
//! Each module ports one PHP class from `src/Settings`, `src/Journal` or `src/Workspace` and is
//! tested against output the PHP class produced.
//!
//! - [`SettingsStore`] reads and writes `MOLLY_HOME/settings.json` like `SettingsStore.php`.
//! - [`actions`] builds the payloads of `GetMollySettings` and `UpdateMollySettings`.
//! - [`JournalRenderer`] renders Markdown without touching the filesystem.
//! - [`JournalWriter`] validates and atomically replaces journal files.

pub mod actions;
pub mod clock;
pub mod directory;
mod error;
mod journal_renderer;
mod journal_writer;
mod settings;
mod store;
mod store_path;
pub mod text;

pub use error::CodedError;
pub use journal_renderer::{
    GLOSSARY_END, GLOSSARY_SOURCE, GLOSSARY_START, JournalRenderer, SourceLink, at, escape,
    escape_text, quote,
};
pub use journal_writer::{Expected, JournalWriter, sha256_hex};
pub use settings::{
    SCHEMA_VERSION, SettingsError, allow_metered, claude_code_dir, defaults, from_overrides,
    from_overrides_text, merge, to_json, to_pretty_json,
};
pub use store::SettingsStore;
pub use store_path::{
    HomeEnv, named_home, process_home, process_named_home, settings_home, settings_path,
};
