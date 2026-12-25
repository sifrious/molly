//! The closed vocabularies of `common.schema.json` the router checks against.

use serde::{Deserialize, Serialize};

pub const CHANGE_KINDS: [&str; 14] = [
    "copy",
    "config",
    "translation",
    "validation_rule",
    "view",
    "component",
    "controller",
    "livewire_component",
    "route",
    "model",
    "migration",
    "job",
    "native_bridge",
    "other",
];

pub const SENSITIVE_AREAS: [&str; 8] = [
    "auth",
    "payments",
    "patient_data",
    "migrations",
    "production_guards",
    "human_gates",
    "sync",
    "app_state",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Local,
    Haiku,
    Sonnet,
    Opus,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Local => "local",
            Tier::Haiku => "haiku",
            Tier::Sonnet => "sonnet",
            Tier::Opus => "opus",
        }
    }
}

/// Format characters (Unicode Cf) that hide or reorder text in a path.
fn invisible(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x180E | 0x200B..=0x200F
        | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB
        | 0xE0000..=0xE007F)
}

/// `common.schema.json` `repo_path`: no leading slash, no empty, `.` or `..` segment, no NUL.
/// The router also refuses a backslash and control or format characters: a path that reads one
/// way and matches another is how a sensitive file slips under a glob.
pub fn repo_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1000
        && !path
            .chars()
            .any(|c| c == '\\' || c.is_control() || invisible(c))
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

/// `common.schema.json` `model_id` (1.1): one bracketed variant may end it, such as
/// `claude-opus-5-5[1m]`.
pub fn model_id(model: &str) -> bool {
    if model.len() > 120 {
        return false;
    }
    let model = match model.strip_suffix(']').and_then(|m| m.rsplit_once('[')) {
        Some((base, variant))
            if !variant.is_empty() && variant.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            base
        }
        Some(_) => return false,
        None => model,
    };
    let mut chars = model.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    model.len() <= 120
        && first.is_ascii_alphanumeric()
        && chars
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '@' | '-'))
}

/// `common.schema.json` `ulid`.
pub fn ulid(id: &str) -> bool {
    id.len() == 26
        && id
            .bytes()
            .all(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b))
}

/// `common.schema.json` `sha256`.
pub fn sha256(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
