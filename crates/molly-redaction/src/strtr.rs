//! PHP's `strtr($text, $pairs)`: at each position the longest matching key wins, and
//! replaced text is never scanned again.
//!
//! Keys are bucketed by first byte, longest first, as PHP's own implementation filters
//! on the first byte. A position whose byte starts no key costs one table lookup, and a
//! candidate key is compared with `starts_with`, which stops at the first differing byte.
//! The cost no longer grows with the length of a long secret at every position.

use std::collections::HashMap;

pub fn strtr(text: &[u8], pairs: &[(Vec<u8>, String)]) -> Vec<u8> {
    // Later pairs win for a repeated key, as with a PHP array.
    let unique: HashMap<&[u8], &str> = pairs
        .iter()
        .filter(|(key, _)| !key.is_empty())
        .map(|(key, replacement)| (key.as_slice(), replacement.as_str()))
        .collect();
    let mut buckets: Vec<Vec<(&[u8], &str)>> = vec![Vec::new(); 256];

    for (key, replacement) in unique {
        buckets[usize::from(key[0])].push((key, replacement));
    }
    for bucket in &mut buckets {
        bucket.sort_by(|left, right| right.0.len().cmp(&left.0.len()).then(left.0.cmp(right.0)));
    }

    let mut output = Vec::with_capacity(text.len());
    let mut index = 0;

    while index < text.len() {
        let rest = &text[index..];
        let hit = buckets[usize::from(rest[0])]
            .iter()
            .find(|(key, _)| rest.starts_with(key));

        match hit {
            Some((key, replacement)) => {
                output.extend_from_slice(replacement.as_bytes());
                index += key.len();
            }
            None => {
                output.push(rest[0]);
                index += 1;
            }
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::strtr;

    fn pairs(list: &[(&str, &str)]) -> Vec<(Vec<u8>, String)> {
        list.iter()
            .map(|(key, value)| (key.as_bytes().to_vec(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn the_longest_key_wins_and_replacements_are_not_rescanned() {
        let out = strtr(
            b"ab abc abcd",
            &pairs(&[("ab", "1"), ("abc", "2"), ("2", "X")]),
        );
        assert_eq!(out, b"1 2 2d");
    }

    #[test]
    fn a_repeated_key_takes_the_later_replacement() {
        assert_eq!(strtr(b"key", &pairs(&[("key", "a"), ("key", "b")])), b"b");
    }

    /// Gage's perf finding on #169: 10 MB with 8 secrets took 8.3 s (PHP 0.16 s), and one
    /// 3 KB secret took 7.7 s. This bound is loose enough for a debug build and still
    /// fails the old per-position hashing by a wide margin.
    #[test]
    fn ten_megabytes_with_eight_secrets_and_a_long_one_stays_fast() {
        let mut secrets: Vec<(Vec<u8>, String)> = (0..8)
            .map(|n| {
                (
                    format!("secret-value-{n}-{}", "x".repeat(8 * n)).into_bytes(),
                    format!("[redacted:K{n}]"),
                )
            })
            .collect();
        secrets.push((
            format!("s{}", "y".repeat(3000)).into_bytes(),
            "[redacted:LONG]".to_owned(),
        ));
        let line = b"some ordinary log text with sssss and secret-value-3-xxxxxxxxxxxxxxxxxxxxxxxx in it\n";
        let mut text = Vec::with_capacity(10 * 1024 * 1024);
        while text.len() < 10 * 1024 * 1024 {
            text.extend_from_slice(line);
        }

        let started = std::time::Instant::now();
        let out = strtr(&text, &secrets);
        let elapsed = started.elapsed();

        assert!(out.windows(13).any(|window| window == b"[redacted:K3]"));
        assert!(
            elapsed < std::time::Duration::from_secs(3),
            "strtr took {elapsed:?} on 10 MB"
        );
    }
}
