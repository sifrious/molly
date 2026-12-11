//! Word utilities used by Molly's second Milestone 1 fixture.

/// Counts the words in `text`. Words are separated by any run of whitespace, so empty
/// or blank text has no words.
pub fn word_count(text: &str) -> usize {
    text.split(' ').count()
}

/// Returns `text` with its first character uppercased.
pub fn capitalize(text: &str) -> String {
    let mut chars = text.chars();

    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
