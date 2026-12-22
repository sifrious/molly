//! Text that came from outside and may reach an error message.

use molly_redaction::Redactor;

/// The longest detail an error message keeps.
const DETAIL_CHARS: usize = 300;

/// Redacts secrets known to this process, then cuts the text short. Error details go through
/// here before they leave a provider, so a key echoed by a remote service is not kept.
pub(crate) fn scrub(text: &str) -> String {
    let redacted = Redactor::of_process().text(text.as_bytes());
    let text = String::from_utf8_lossy(&redacted);
    let mut kept: String = text.chars().take(DETAIL_CHARS).collect();
    if text.chars().count() > DETAIL_CHARS {
        kept.push_str("...");
    }
    kept
}

/// A model name that `common.schema.json#/$defs/model_id` accepts.
pub(crate) fn valid_model_id(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 120
        && chars
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "._:/@-".contains(c))
}
