//! A port of the part of `vlucas/phpdotenv` v5.8.1 that `Dotenv::parse()` uses: `Lines`,
//! `EntryParser`, `Lexer` and the loader's last-write-wins rule.
//!
//! Anything the PHP parser rejects makes the whole file invalid, and PHP's redactor then
//! treats the file as empty. Values that use variable interpolation
//! (`${NAME}`) are valid in PHP and resolved there. This port does not resolve them, so it reports
//! [`DotenvError::Unsupported`] instead of guessing.

use std::sync::OnceLock;

use regex::Regex as TextRegex;
use regex::bytes::{Regex, RegexBuilder};

/// Why a `.env` file produced no variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotenvError {
    /// phpdotenv rejects the file, so PHP's redactor reads no variables from it.
    Invalid,
    /// phpdotenv accepts the file, and this port cannot resolve it. The payload names the form.
    Unsupported(&'static str),
}

/// Parse dotenv content into variables, in the order PHP's array holds them.
///
/// A later definition replaces an earlier one in place, and a name written without `=`
/// clears it, as the loader does. Names with no value are left out.
///
/// # Errors
///
/// See [`DotenvError`].
pub fn parse_dotenv(content: &[u8]) -> Result<Vec<(String, Vec<u8>)>, DotenvError> {
    let content = content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(content);
    let mut variables: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    let mut interpolates = false;

    for raw in process_lines(&split_lines(content)) {
        let (name, value) = parse_entry(&raw).ok_or(DotenvError::Invalid)?;

        let value = match value {
            Some((chars, has_variables)) => {
                interpolates |= has_variables;
                Some(chars)
            }
            None => None,
        };

        match variables.iter_mut().find(|(known, _)| *known == name) {
            Some(existing) => existing.1 = value,
            None => variables.push((name, value)),
        }
    }

    if interpolates {
        return Err(DotenvError::Unsupported("variable interpolation"));
    }

    Ok(variables
        .into_iter()
        .filter_map(|(name, value)| value.map(|value| (name, value)))
        .collect())
}

/// `preg_split("/(\r\n|\n|\r)/")`.
fn split_lines(content: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;

    while index < content.len() {
        match content[index] {
            b'\n' => {
                lines.push(&content[start..index]);
                index += 1;
                start = index;
            }
            b'\r' => {
                lines.push(&content[start..index]);
                index += if content.get(index + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = index;
            }
            _ => index += 1,
        }
    }

    lines.push(&content[start..]);

    lines
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// `trim($value, " \n\r\t\0\x0B")`.
fn trim(value: &[u8]) -> &[u8] {
    let is_blank = |byte: &u8| matches!(*byte, b' ' | b'\n' | b'\r' | b'\t' | 0 | 0x0B);
    let start = value.iter().take_while(|byte| is_blank(byte)).count();
    let value = &value[start..];
    let end = value.iter().rev().take_while(|byte| is_blank(byte)).count();

    &value[..value.len() - end]
}

/// PHP's `ctype_space()` set.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// `Lines::process()`: join multi-line quoted values and drop comments and blank lines.
fn process_lines(lines: &[&[u8]]) -> Vec<Vec<u8>> {
    let mut output = Vec::new();
    let mut multiline = false;
    let mut buffer: Vec<&[u8]> = Vec::new();

    for line in lines {
        let starts_here = !multiline && looks_like_multiline_start(line);

        if starts_here {
            multiline = true;
        }

        let mut current = line.to_vec();

        if multiline {
            buffer.push(line);

            if looks_like_multiline_stop(line, starts_here) {
                multiline = false;
                current = buffer.join(&b'\n');
                buffer.clear();
            }
        }

        if !multiline && !is_comment_or_whitespace(&current) {
            output.push(current);
        }
    }

    // A quoted value that never closes is dropped and the entries before it still
    // count, as in phpdotenv 5.7 and older. phpdotenv 5.8.x instead emits the dangling
    // value so the whole file fails to parse and PHP reads no workspace variables.
    // Consumers can run either version, so Rust takes the behavior that keeps more
    // secrets: it redacts a superset of what PHP with phpdotenv 5.8.1 redacts, and never
    // less than PHP does with 5.7 or older (MME-9508, Gage QA on #169).
    output
}

fn looks_like_multiline_start(line: &[u8]) -> bool {
    let Some(position) = find(line, b"=\"") else {
        return false;
    };

    if find(line, b"#").is_some_and(|hash| hash < position) {
        return false;
    }

    !looks_like_multiline_stop(line, true)
}

/// Count double quotes that no backslash precedes, after dropping `\\` pairs.
fn looks_like_multiline_stop(line: &[u8], started: bool) -> bool {
    let mut stripped = Vec::with_capacity(line.len());
    let mut index = 0;

    while index < line.len() {
        if line[index..].starts_with(b"\\\\") {
            index += 2;
        } else {
            stripped.push(line[index]);
            index += 1;
        }
    }

    let quotes = stripped
        .iter()
        .enumerate()
        .filter(|(position, byte)| {
            **byte == b'"' && (*position == 0 || stripped[*position - 1] != b'\\')
        })
        .count();

    if started { quotes > 1 } else { quotes >= 1 }
}

fn is_comment_or_whitespace(line: &[u8]) -> bool {
    let line = trim(line);

    line.is_empty() || line[0] == b'#'
}

/// `EntryParser::parse()`. `None` means the entry is invalid. The value is `None` for a
/// name written without `=`, and otherwise holds the characters and whether any `$` marks a variable.
#[allow(clippy::type_complexity)]
fn parse_entry(entry: &[u8]) -> Option<(String, Option<(Vec<u8>, bool)>)> {
    let (name, value) = match entry.iter().position(|byte| *byte == b'=') {
        Some(at) => (trim(&entry[..at]), Some(trim(&entry[at + 1..]))),
        None => (entry, None),
    };

    if name.is_empty() {
        return None;
    }

    let name = parse_name(name)?;
    let value = match value {
        Some(value) => Some(parse_value(value)?),
        None => None,
    };

    Some((name, value))
}

fn parse_name(name: &[u8]) -> Option<String> {
    let mut name = name;

    if name.len() > 6 && name.starts_with(b"export") && is_space(name[6]) {
        let skip = name[6..]
            .iter()
            .take_while(|byte| matches!(**byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C))
            .count();
        name = &name[6 + skip..];
    }

    if name.len() >= 3 {
        let (first, last) = (name[0], name[name.len() - 1]);

        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            name = &name[1..name.len() - 1];
        }
    }

    is_valid_name(name).then(|| String::from_utf8_lossy(name).into_owned())
}

fn is_valid_name(name: &[u8]) -> bool {
    static ASCII: OnceLock<Regex> = OnceLock::new();
    static UNICODE: OnceLock<TextRegex> = OnceLock::new();

    let ascii = ASCII.get_or_init(|| {
        RegexBuilder::new(r"\A[a-zA-Z0-9_.]+\z")
            .unicode(false)
            .build()
            .expect("the pattern is valid")
    });

    if ascii.is_match(name) {
        return true;
    }

    let unicode = UNICODE.get_or_init(|| {
        TextRegex::new(r"\A[\p{Ll}\p{Lu}\p{M}\p{N}_.]+\z").expect("the pattern is valid")
    });

    std::str::from_utf8(name).is_ok_and(|name| unicode.is_match(name))
}

/// `EntryParser::parseValue()`: the characters of the value and whether it holds a `${NAME}`
/// reference. phpdotenv resolves a `$` only when `{NAME}` follows it, and leaves any other `$` alone.
fn parse_value(value: &[u8]) -> Option<(Vec<u8>, bool)> {
    if trim(value).is_empty() {
        return Some((Vec::new(), false));
    }

    if let Some(literal) = parse_literal(value) {
        return Some((literal, false));
    }

    let mut state = State::Initial;
    let mut chars = Vec::new();
    let mut variable_starts = Vec::new();

    for token in lex(value) {
        let (chunk, variable, next) = process_token(state, token)?;

        if variable {
            variable_starts.push(chars.len());
        }

        chars.extend_from_slice(&chunk);
        state = next;
    }

    let has_variables = variable_starts
        .iter()
        .any(|start| is_braced_reference(&chars[*start..]));

    if matches!(state, State::Single | State::Double | State::Escape) {
        return None;
    }

    Some((chars, has_variables))
}

/// `${NAME}` with `NAME` made of letters, digits, `_` and `.`, at the start of `text`.
fn is_braced_reference(text: &[u8]) -> bool {
    let Some(rest) = text.strip_prefix(b"${") else {
        return false;
    };
    let name = rest
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(**byte, b'_' | b'.'))
        .count();

    name > 0 && rest.get(name) == Some(&b'}')
}

fn parse_literal(value: &[u8]) -> Option<Vec<u8>> {
    static LITERAL: OnceLock<Regex> = OnceLock::new();

    let literal = LITERAL.get_or_init(|| {
        RegexBuilder::new(r#"\A(?:([^\s\\'"\#$]{1,1000})|'([^']*)'|"([^"\\$]*)")\z"#)
            .unicode(false)
            .build()
            .expect("the pattern is valid")
    });

    let captures = literal.captures(value)?;

    (1..=3)
        .find_map(|group| captures.get(group))
        .map(|found| found.as_bytes().to_vec())
}

/// `Lexer::lex()`: runs of line breaks, other whitespace and ordinary characters (each
/// capped at 1000 bytes), and the single characters `\`, `'`, `"`, `#` and `$`.
fn lex(content: &[u8]) -> Vec<&[u8]> {
    let is_break = |byte: u8| matches!(byte, b'\r' | b'\n');
    let is_inline_space = |byte: u8| is_space(byte) && !is_break(byte);
    let is_special = |byte: u8| matches!(byte, b'\\' | b'\'' | b'"' | b'#' | b'$');
    let mut tokens = Vec::new();
    let mut offset = 0;

    while offset < content.len() {
        let first = content[offset];
        let length = if is_break(first) {
            run(&content[offset..], is_break)
        } else if is_inline_space(first) {
            run(&content[offset..], is_inline_space)
        } else if is_special(first) {
            1
        } else {
            run(&content[offset..], |byte| {
                !is_space(byte) && !is_special(byte)
            })
        };

        tokens.push(&content[offset..offset + length]);
        offset += length;
    }

    tokens
}

fn run(bytes: &[u8], accepts: impl Fn(u8) -> bool) -> usize {
    bytes
        .iter()
        .take(1000)
        .take_while(|byte| accepts(**byte))
        .count()
}

#[derive(Clone, Copy)]
enum State {
    Initial,
    Unquoted,
    Single,
    Double,
    Escape,
    Whitespace,
    Comment,
}

/// `EntryParser::processToken()`: the text to keep, whether it starts a variable, and the next state.
fn process_token(state: State, token: &[u8]) -> Option<(Vec<u8>, bool, State)> {
    let whitespace = token.iter().all(|byte| is_space(*byte));
    let same = || token.to_vec();

    Some(match state {
        State::Initial => match token {
            b"'" => (Vec::new(), false, State::Single),
            b"\"" => (Vec::new(), false, State::Double),
            b"#" => (Vec::new(), false, State::Comment),
            b"$" => (same(), true, State::Unquoted),
            _ => (same(), false, State::Unquoted),
        },
        State::Unquoted => match token {
            b"#" => (Vec::new(), false, State::Comment),
            b"$" => (same(), true, State::Unquoted),
            _ if whitespace => (Vec::new(), false, State::Whitespace),
            _ => (same(), false, State::Unquoted),
        },
        State::Single => match token {
            b"'" => (Vec::new(), false, State::Whitespace),
            _ => (same(), false, State::Single),
        },
        State::Double => match token {
            b"\"" => (Vec::new(), false, State::Whitespace),
            b"\\" => (Vec::new(), false, State::Escape),
            b"$" => (same(), true, State::Double),
            _ => (same(), false, State::Double),
        },
        State::Escape => match token {
            b"\"" | b"\\" | b"$" => (same(), false, State::Double),
            _ => {
                let escaped = match token.first()? {
                    b'f' => 0x0C,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'v' => 0x0B,
                    _ => return None,
                };
                let mut chunk = vec![escaped];
                chunk.extend_from_slice(&token[1..]);

                (chunk, false, State::Double)
            }
        },
        State::Whitespace => match token {
            b"#" => (Vec::new(), false, State::Comment),
            _ if !whitespace => return None,
            _ => (Vec::new(), false, State::Whitespace),
        },
        State::Comment => (Vec::new(), false, State::Comment),
    })
}
