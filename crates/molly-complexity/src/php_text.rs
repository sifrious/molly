//! The few PHP string functions the Clever classes depend on, with PHP's exact rules.

use std::cmp::Ordering;

/// PHP `trim()` with the default character list: space, `\t`, `\n`, `\r`, NUL and vertical tab.
pub(crate) fn trim(bytes: &[u8]) -> &[u8] {
    const WHITESPACE: &[u8] = b" \t\n\r\0\x0B";
    let mut slice = bytes;
    while let Some((first, rest)) = slice.split_first() {
        if !WHITESPACE.contains(first) {
            break;
        }
        slice = rest;
    }
    while let Some((last, rest)) = slice.split_last() {
        if !WHITESPACE.contains(last) {
            break;
        }
        slice = rest;
    }
    slice
}

/// PHP `rtrim($value, '/\\')`.
pub(crate) fn rtrim_slashes(value: &str) -> &str {
    value.trim_end_matches(['/', '\\'])
}

/// PHP `basename()` for a path with forward slashes: the part after the last `/`, ignoring
/// trailing slashes.
pub(crate) fn basename(path: &[u8]) -> &[u8] {
    let mut end = path.len();
    while end > 0 && path.get(end - 1) == Some(&b'/') {
        end -= 1;
    }
    let trimmed = path.get(..end).unwrap_or_default();
    match trimmed.iter().rposition(|byte| *byte == b'/') {
        Some(position) => trimmed.get(position + 1..).unwrap_or_default(),
        None => trimmed,
    }
}

/// PHP `dirname()` for a path with forward slashes, one level.
pub(crate) fn dirname_bytes(path: &[u8]) -> Vec<u8> {
    let mut end = path.len();
    while end > 1 && path.get(end - 1) == Some(&b'/') {
        end -= 1;
    }
    let trimmed = path.get(..end).unwrap_or(path);
    match trimmed.iter().rposition(|byte| *byte == b'/') {
        None => b".".to_vec(),
        Some(position) => {
            let mut parent = trimmed.get(..position).unwrap_or_default();
            while let Some(rest) = parent.strip_suffix(b"/") {
                parent = rest;
            }
            if parent.is_empty() {
                b"/".to_vec()
            } else {
                parent.to_vec()
            }
        }
    }
}

/// PHP `strnatcmp()`: natural order, case sensitive, as `ext/standard/strnatcmp.c` compares.
pub(crate) fn strnatcmp(left: &[u8], right: &[u8]) -> Ordering {
    // C reads the string's NUL terminator when it steps past the end; `at` does the same.
    let at = |bytes: &[u8], index: usize| bytes.get(index).copied().unwrap_or(0);
    let is_digit = |byte: u8| byte.is_ascii_digit();
    let is_space = |byte: u8| matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r');

    if left.is_empty() || right.is_empty() {
        return left.len().cmp(&right.len());
    }

    let (mut ai, mut bi) = (0usize, 0usize);
    let mut leading = true;
    loop {
        let mut ca = at(left, ai);
        let mut cb = at(right, bi);

        // Leading zeros are skipped at the start of each string only.
        while leading && ca == b'0' && ai + 1 < left.len() && is_digit(at(left, ai + 1)) {
            ai += 1;
            ca = at(left, ai);
        }
        while leading && cb == b'0' && bi + 1 < right.len() && is_digit(at(right, bi + 1)) {
            bi += 1;
            cb = at(right, bi);
        }
        leading = false;

        while is_space(ca) {
            ai += 1;
            ca = at(left, ai);
        }
        while is_space(cb) {
            bi += 1;
            cb = at(right, bi);
        }

        if is_digit(ca) && is_digit(cb) {
            let fractional = ca == b'0' || cb == b'0';
            let result = if fractional {
                compare_left(left, &mut ai, right, &mut bi)
            } else {
                compare_right(left, &mut ai, right, &mut bi)
            };
            if result != Ordering::Equal {
                return result;
            }
            if ai >= left.len() && bi >= right.len() {
                return Ordering::Equal;
            }
            if ai >= left.len() {
                return Ordering::Less;
            }
            if bi >= right.len() {
                return Ordering::Greater;
            }
            ca = at(left, ai);
            cb = at(right, bi);
        }

        match ca.cmp(&cb) {
            Ordering::Equal => {}
            other => return other,
        }

        ai += 1;
        bi += 1;
        if ai >= left.len() && bi >= right.len() {
            return Ordering::Equal;
        }
        if ai >= left.len() {
            return Ordering::Less;
        }
        if bi >= right.len() {
            return Ordering::Greater;
        }
    }
}

fn digit_at(bytes: &[u8], index: usize) -> Option<u8> {
    bytes.get(index).copied().filter(u8::is_ascii_digit)
}

/// Longest run of digits wins; otherwise the first differing digit decides.
fn compare_right(left: &[u8], ai: &mut usize, right: &[u8], bi: &mut usize) -> Ordering {
    let mut bias = Ordering::Equal;
    loop {
        match (digit_at(left, *ai), digit_at(right, *bi)) {
            (None, None) => return bias,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) => {
                if bias == Ordering::Equal {
                    bias = a.cmp(&b);
                }
            }
        }
        *ai += 1;
        *bi += 1;
    }
}

/// Left-aligned numbers: the first differing digit wins.
fn compare_left(left: &[u8], ai: &mut usize, right: &[u8], bi: &mut usize) -> Ordering {
    loop {
        match (digit_at(left, *ai), digit_at(right, *bi)) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) => match a.cmp(&b) {
                Ordering::Equal => {}
                other => return other,
            },
        }
        *ai += 1;
        *bi += 1;
    }
}

/// Laravel `Str::headline()`: `code_lines` becomes `Code Lines`, `fooBar` becomes `Foo Bar`.
pub(crate) fn headline(value: &str) -> String {
    let words: Vec<&str> = value.split_whitespace().collect();
    let parts: Vec<String> = if words.len() > 1 {
        words.iter().map(|word| title(word)).collect()
    } else {
        ucsplit(&words.join("_"))
            .iter()
            .map(|part| title(part))
            .collect()
    };

    parts
        .join("_")
        .replace(['-', ' '], "_")
        .split('_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `mb_convert_case($value, MB_CASE_TITLE)`: a letter after a non-letter is upper case, a
/// letter after a letter is lower case.
fn title(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut previous_letter = false;
    for character in value.chars() {
        if character.is_alphabetic() {
            if previous_letter {
                out.extend(character.to_lowercase());
            } else {
                out.extend(character.to_uppercase());
            }
            previous_letter = true;
        } else {
            out.push(character);
            previous_letter = false;
        }
    }
    out
}

/// `preg_split('/(?=\p{Lu})/u', $value, -1, PREG_SPLIT_NO_EMPTY)`.
fn ucsplit(value: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    for character in value.chars() {
        if character.is_uppercase() && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.push(character);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values printed by PHP 8.5: `strnatcmp($a, $b)`.
    #[test]
    fn strnatcmp_orders_like_php() {
        let cases: [(&str, &str, Ordering); 17] = [
            ("c1", "c2", Ordering::Less),
            ("c2", "c10", Ordering::Less),
            ("c10", "c9", Ordering::Greater),
            ("c01", "c1", Ordering::Less),
            ("c1", "c1", Ordering::Equal),
            ("", "c1", Ordering::Less),
            ("a", "a ", Ordering::Less),
            ("x 1", "x1", Ordering::Equal),
            ("img12", "img10", Ordering::Greater),
            ("1.5", "1.05", Ordering::Greater),
            ("a0", "a00", Ordering::Less),
            ("c4", "c4a", Ordering::Less),
            ("abc", "ABC", Ordering::Greater),
            ("a1b2", "a1b10", Ordering::Less),
            ("007", "7", Ordering::Equal),
            ("a  b", "a b", Ordering::Equal),
            ("z", "c10", Ordering::Greater),
        ];

        for (left, right, expected) in cases {
            assert_eq!(
                strnatcmp(left.as_bytes(), right.as_bytes()),
                expected,
                "{left:?} <=> {right:?}"
            );
        }
    }

    /// `resources/parity/clever/strnatcmp.tsv`: what PHP returns for 1500 seeded random pairs.
    #[test]
    fn strnatcmp_matches_php_on_random_pairs() {
        fn unhex(text: &str) -> Vec<u8> {
            (0..text.len() / 2)
                .filter_map(|index| {
                    u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()
                })
                .collect()
        }

        let corpus = include_str!("../../../resources/parity/clever/strnatcmp.tsv");
        let mut checked = 0;
        for line in corpus.lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            let [left, right, expected] = fields.as_slice() else {
                panic!("bad corpus line {line:?}");
            };
            let expected = match *expected {
                "-1" => Ordering::Less,
                "0" => Ordering::Equal,
                _ => Ordering::Greater,
            };

            assert_eq!(strnatcmp(&unhex(left), &unhex(right)), expected, "{line}");
            checked += 1;
        }

        assert_eq!(checked, 1500);
    }

    /// Expected values printed by PHP 8.5: `Str::headline($value)`.
    #[test]
    fn headline_matches_laravel() {
        let cases = [
            ("code_lines", "Code Lines"),
            ("fooBar", "Foo Bar"),
            ("FooBAR", "Foo B A R"),
            ("files-touched", "Files Touched"),
            ("a  b", "A B"),
            ("some key", "Some Key"),
            ("x__y", "X Y"),
            ("é_a", "É A"),
            ("1abc_2def", "1Abc 2Def"),
            ("", ""),
        ];

        for (value, expected) in cases {
            assert_eq!(headline(value), expected, "{value:?}");
        }
    }

    /// Expected values printed by PHP 8.5: `dirname($path)` and `basename($path)`.
    #[test]
    fn dirname_and_basename_match_php() {
        let cases = [
            ("a/b/c.php", "a/b", "c.php"),
            ("c.php", ".", "c.php"),
            ("/a", "/", "a"),
            ("a/", ".", "a"),
            ("a//b", "a", "b"),
            ("./app/x", "./app", "x"),
        ];

        for (path, directory, name) in cases {
            assert_eq!(
                dirname_bytes(path.as_bytes()),
                directory.as_bytes(),
                "{path:?}"
            );
            assert_eq!(basename(path.as_bytes()), name.as_bytes(), "{path:?}");
        }
    }

    #[test]
    fn trim_removes_only_phps_default_characters() {
        assert_eq!(trim(b" \t\n\r\0\x0Bmain\n"), b"main");
        assert_eq!(trim(b"\x0Cmain\xC2\xA0"), b"\x0Cmain\xC2\xA0");
    }
}
