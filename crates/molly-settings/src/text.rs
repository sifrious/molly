//! The text functions `JournalRenderer::escape()` and `quote()` call, with PHP's byte-level
//! behavior: `preg_replace` and `preg_split` without the `u` flag, `htmlspecialchars` with
//! `ENT_QUOTES | ENT_SUBSTITUTE`, and the `(string)` cast of a float.

/// The bytes of U+FFFD, which `ENT_SUBSTITUTE` writes for an invalid sequence.
const REPLACEMENT: &str = "\u{FFFD}";

fn is_lead(byte: u8) -> bool {
    byte < 0x80 || (0xC2..=0xF4).contains(&byte)
}

fn is_trail(byte: u8) -> bool {
    (0x80..=0xBF).contains(&byte)
}

/// What PHP's `get_next_char` makes of the UTF-8 at `position`: the number of bytes it consumes,
/// and whether they are a valid character.
fn next_character(bytes: &[u8], position: usize) -> (usize, bool) {
    let at = |offset: usize| bytes.get(position + offset).copied();
    let available = bytes.len().saturating_sub(position);
    let Some(first) = at(0) else {
        return (1, false);
    };

    if first < 0x80 {
        (1, true)
    } else if first < 0xC2 {
        (1, false)
    } else if first < 0xE0 {
        match at(1) {
            None => (1, false),
            Some(second) if !is_trail(second) => (if is_lead(second) { 1 } else { 2 }, false),
            Some(_) => (2, true),
        }
    } else if first < 0xF0 {
        let (second, third) = (at(1), at(2));
        let trailing = |byte: Option<u8>| byte.is_some_and(is_trail);
        if available < 3 || !trailing(second) || !trailing(third) {
            return if available < 2 || second.is_some_and(is_lead) {
                (1, false)
            } else if available < 3 || third.is_some_and(is_lead) {
                (2, false)
            } else {
                (3, false)
            };
        }
        let code = (u32::from(first & 0x0F) << 12)
            | (u32::from(second.unwrap_or(0) & 0x3F) << 6)
            | u32::from(third.unwrap_or(0) & 0x3F);
        if code < 0x800 || (0xD800..=0xDFFF).contains(&code) {
            (3, false)
        } else {
            (3, true)
        }
    } else if first < 0xF5 {
        let (second, third, fourth) = (at(1), at(2), at(3));
        let trailing = |byte: Option<u8>| byte.is_some_and(is_trail);
        if available < 4 || !trailing(second) || !trailing(third) || !trailing(fourth) {
            return if available < 2 || second.is_some_and(is_lead) {
                (1, false)
            } else if available < 3 || third.is_some_and(is_lead) {
                (2, false)
            } else if available < 4 || fourth.is_some_and(is_lead) {
                (3, false)
            } else {
                (4, false)
            };
        }
        let code = (u32::from(first & 0x07) << 18)
            | (u32::from(second.unwrap_or(0) & 0x3F) << 12)
            | (u32::from(third.unwrap_or(0) & 0x3F) << 6)
            | u32::from(fourth.unwrap_or(0) & 0x3F);
        if !(0x10000..=0x10FFFF).contains(&code) {
            (4, false)
        } else {
            (4, true)
        }
    } else {
        (1, false)
    }
}

/// `htmlspecialchars($text, ENT_QUOTES | ENT_SUBSTITUTE, 'UTF-8')` on bytes.
fn html_special_chars(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut position = 0;
    while position < bytes.len() {
        let (length, valid) = next_character(bytes, position);
        let end = (position + length).min(bytes.len());
        let piece = bytes.get(position..end).unwrap_or_default();
        position = end;
        if !valid {
            out.push_str(REPLACEMENT);
            continue;
        }
        match piece {
            b"&" => out.push_str("&amp;"),
            b"\"" => out.push_str("&quot;"),
            b"'" => out.push_str("&#039;"),
            b"<" => out.push_str("&lt;"),
            b">" => out.push_str("&gt;"),
            _ => out.push_str(&String::from_utf8_lossy(piece)),
        }
    }

    out
}

/// `JournalRenderer::escape()` for a string: control bytes become spaces, HTML is escaped, then
/// each Markdown character gets a backslash.
#[must_use]
pub fn escape_bytes(bytes: &[u8]) -> String {
    let spaced: Vec<u8> = bytes
        .iter()
        .map(|byte| {
            if *byte < 0x20 || *byte == 0x7F {
                b' '
            } else {
                *byte
            }
        })
        .collect();
    let mut out = String::new();
    for character in html_special_chars(&spaced).chars() {
        if "\\`*_{}[]()#+.!|>~-".contains(character) {
            out.push('\\');
        }
        out.push(character);
    }

    out
}

/// `preg_split('/\R/', $value)` without the `u` flag: a line break is `\r\n`, `\n`, `\v`, `\f`,
/// `\r` or the single byte 0x85.
#[must_use]
pub fn split_lines(bytes: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut position = 0;
    while let Some(byte) = bytes.get(position) {
        let width = match byte {
            b'\r' if bytes.get(position + 1) == Some(&b'\n') => 2,
            b'\r' | b'\n' | 0x0B | 0x0C | 0x85 => 1,
            _ => 0,
        };
        if width == 0 {
            position += 1;
            continue;
        }
        lines.push(bytes.get(start..position).unwrap_or_default());
        position += width;
        start = position;
    }
    lines.push(bytes.get(start..).unwrap_or_default());

    lines
}

/// `(string) $float` with PHP's default `precision` of 14.
#[must_use]
pub fn float_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NAN".to_owned();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-INF" } else { "INF" }.to_owned();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }

    const PRECISION: i32 = 14;
    let scientific = format!("{:.13e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let decimal_point = exponent + 1;
    let sign = if value < 0.0 { "-" } else { "" };
    let length = i32::try_from(digits.len()).unwrap_or(i32::MAX);

    let exponential = if decimal_point < 0 {
        decimal_point < -3
    } else {
        decimal_point > PRECISION
    };
    if exponential {
        let (first, rest) = digits.split_at_checked(1).unwrap_or((&digits, ""));
        let rest = if rest.is_empty() { "0" } else { rest };
        let marker = if exponent < 0 { '-' } else { '+' };

        return format!("{sign}{first}.{rest}E{marker}{}", exponent.abs());
    }
    if decimal_point <= 0 {
        let zeros = "0".repeat(usize::try_from(-decimal_point).unwrap_or(0));

        return format!("{sign}0.{zeros}{digits}");
    }
    if decimal_point >= length {
        let zeros = "0".repeat(usize::try_from(decimal_point - length).unwrap_or(0));

        return format!("{sign}{digits}{zeros}");
    }
    let split = usize::try_from(decimal_point).unwrap_or(0);
    let (whole, fraction) = digits.split_at_checked(split).unwrap_or((&digits, ""));

    format!("{sign}{whole}.{fraction}")
}

/// PHP 8's `is_numeric()` for a string: optional surrounding whitespace, a sign, digits with an
/// optional fraction and exponent.
#[must_use]
pub fn is_numeric(text: &str) -> bool {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0B}' | '\u{0C}');
    let trimmed = text.trim_start_matches(blank).trim_end_matches(blank);
    let unsigned = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    let (mantissa, exponent) = match unsigned.find(['e', 'E']) {
        Some(position) => (
            unsigned.get(..position).unwrap_or(""),
            unsigned.get(position + 1..),
        ),
        None => (unsigned, None),
    };
    if let Some(exponent) = exponent {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
    }
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());

    all_digits(whole)
        && all_digits(fraction)
        && !(whole.is_empty() && fraction.is_empty())
        && (mantissa.contains('.') || !whole.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_matches_php_for_markup_and_markdown() {
        assert_eq!(
            escape_bytes(b"a_b *c* `d` <e> & \"f\" 'g'"),
            "a\\_b \\*c\\* \\`d\\` &lt;e&gt; &amp; &quot;f&quot; &\\#039;g&\\#039;"
        );
        assert_eq!(escape_bytes(b"line\none\x00\x7f"), "line one  ");
        assert_eq!(escape_bytes(b"1.2-3"), "1\\.2\\-3");
    }

    #[test]
    fn escape_substitutes_invalid_utf8() {
        assert_eq!(escape_bytes(b"a\xC3"), "a\u{FFFD}");
        assert_eq!(escape_bytes(b"\xE2\x80"), "\u{FFFD}");
        assert_eq!(escape_bytes(b"\xFFx"), "\u{FFFD}x");
        assert_eq!(escape_bytes("é".as_bytes()), "é");
    }

    #[test]
    fn split_lines_treats_byte_0x85_as_a_line_break() {
        assert_eq!(
            split_lines(b"a\r\nb\rc\nd"),
            vec![&b"a"[..], b"b", b"c", b"d"]
        );
        assert_eq!(split_lines(b"a\n"), vec![&b"a"[..], b""]);
        assert_eq!(split_lines(b""), vec![&b""[..]]);
        assert_eq!(split_lines("Å".as_bytes()), vec![&b"\xC3"[..], b""]);
    }

    #[test]
    fn floats_print_with_precision_fourteen() {
        assert_eq!(float_to_string(3.0), "3");
        assert_eq!(float_to_string(0.5), "0.5");
        assert_eq!(float_to_string(0.1 + 0.2), "0.3");
        assert_eq!(float_to_string(-1.25), "-1.25");
        assert_eq!(float_to_string(1.0e25), "1.0E+25");
        assert_eq!(float_to_string(0.00001), "1.0E-5");
        assert_eq!(float_to_string(0.0001), "0.0001");
        assert_eq!(
            float_to_string(123_456_789_012_345.0),
            "1.2345678901234E+14"
        );
        assert_eq!(float_to_string(12_345_678_901_234.0), "12345678901234");
        assert_eq!(float_to_string(1.0e14), "1.0E+14");
        assert_eq!(float_to_string(999_999_999_999_999.0), "1.0E+15");
        assert_eq!(float_to_string(1.5e300), "1.5E+300");
        assert_eq!(float_to_string(2.5e-7), "2.5E-7");
        assert_eq!(float_to_string(-0.0), "-0");
    }

    #[test]
    fn numeric_strings_follow_php_eight() {
        for text in ["1", " 1", "1 ", "-1.5", ".5", "1.", "1e5", "+0.1E-3"] {
            assert!(is_numeric(text), "{text}");
        }
        for text in ["", " ", ".", "e5", "1e", "0x1A", "abc", "1 2", "--1"] {
            assert!(!is_numeric(text), "{text}");
        }
    }
}
