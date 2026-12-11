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

/// Like [`strtr`], but keys match ASCII-case-insensitively.
///
/// Only ASCII letters are folded (`A`–`Z` / `a`–`z`). That is cheap and UTF-8-safe:
/// those bytes never appear as UTF-8 continuation bytes. Non-ASCII letters are compared
/// exactly. Keys that are equal under this folding follow the same last-pair-wins rule
/// as a repeated exact key. The longest match still wins, and replaced text is not
/// scanned again.
pub fn strtr_ignore_ascii_case(text: &[u8], pairs: &[(Vec<u8>, String)]) -> Vec<u8> {
    // Later pairs win for keys that are equal under ASCII case folding.
    let mut unique: HashMap<Vec<u8>, &str> = HashMap::new();
    for (key, replacement) in pairs {
        if key.is_empty() {
            continue;
        }
        unique.insert(key.to_ascii_lowercase(), replacement.as_str());
    }
    let mut buckets: Vec<Vec<(Vec<u8>, &str)>> = vec![Vec::new(); 256];
    for (key, replacement) in unique {
        buckets[usize::from(key[0])].push((key, replacement));
    }
    for bucket in &mut buckets {
        bucket.sort_by(|left, right| right.0.len().cmp(&left.0.len()).then(left.0.cmp(&right.0)));
    }

    let mut output = Vec::with_capacity(text.len());
    let mut index = 0;

    while index < text.len() {
        let rest = &text[index..];
        let hit = buckets[usize::from(rest[0].to_ascii_lowercase())]
            .iter()
            .find(|(key, _)| {
                rest.len() >= key.len() && rest[..key.len()].eq_ignore_ascii_case(key)
            });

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
    use super::{strtr, strtr_ignore_ascii_case};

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

    #[test]
    fn ascii_case_variants_match_and_the_longest_key_still_wins() {
        let out = strtr_ignore_ascii_case(
            b"ZQTEST_upper zqbeta_lower ZQBETA_upper azqtestb_embedded ZqBeta_exact",
            &pairs(&[
                ("ZqBeta", "public-beta"),
                ("zqtest", "pubtest"),
                ("zq", "short"),
            ]),
        );
        assert_eq!(
            out,
            b"pubtest_upper public-beta_lower public-beta_upper apubtestb_embedded public-beta_exact"
        );
    }

    #[test]
    fn a_case_variant_key_takes_the_later_replacement() {
        assert_eq!(
            strtr_ignore_ascii_case(b"ZqBeta", &pairs(&[("ZqBeta", "a"), ("zqbeta", "b")])),
            b"b"
        );
    }

    #[test]
    fn exact_strtr_stays_case_sensitive() {
        assert_eq!(
            strtr(b"zqbeta ZqBeta", &pairs(&[("ZqBeta", "public-beta")])),
            b"zqbeta public-beta"
        );
    }
}
