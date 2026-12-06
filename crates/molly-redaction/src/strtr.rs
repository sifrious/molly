//! PHP's `strtr($text, $pairs)`: at each position the longest matching key wins, and
//! replaced text is never scanned again.

use std::collections::HashMap;

pub fn strtr(text: &[u8], pairs: &[(Vec<u8>, String)]) -> Vec<u8> {
    let replacements: HashMap<&[u8], &str> = pairs
        .iter()
        .filter(|(key, _)| !key.is_empty())
        .map(|(key, replacement)| (key.as_slice(), replacement.as_str()))
        .collect();
    let longest = replacements.keys().map(|key| key.len()).max().unwrap_or(0);
    let shortest = replacements.keys().map(|key| key.len()).min().unwrap_or(0);

    let mut output = Vec::with_capacity(text.len());
    let mut index = 0;

    while index < text.len() {
        let room = longest.min(text.len() - index);
        let hit = (shortest..=room)
            .rev()
            .find_map(|length| {
                replacements
                    .get(&text[index..index + length])
                    .map(|replacement| (length, *replacement))
            })
            .filter(|(length, _)| *length > 0);

        match hit {
            Some((length, replacement)) => {
                output.extend_from_slice(replacement.as_bytes());
                index += length;
            }
            None => {
                output.push(text[index]);
                index += 1;
            }
        }
    }

    output
}
