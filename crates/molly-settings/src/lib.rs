//! Rust port of Molly's settings store (MOLLY-RUST-08, MME-9514). Journal export follows in the
//! same crate until a second caller exists (docs/rust/rebuild-plan.md).
//!
//! Each module ports one PHP class from `src/Settings` and is tested against output the PHP class
//! produced on main.

mod settings;
mod store_path;

pub use settings::{
    SCHEMA_VERSION, SettingsError, allow_metered, claude_code_dir, defaults, from_overrides,
    from_overrides_text, merge, to_json, to_pretty_json,
};
pub use store_path::{HomeEnv, settings_home, settings_path};
