//! A port of the part of `vlucas/phpdotenv` v5.8.1 that `Dotenv::parse()` uses: `Lines`,
//! `EntryParser`, `Lexer` and the loader's last-write-wins rule, plus a port of the tolerant
//! fallback in `SecretRedactor::workspaceEnvironment()` (MME-9530).
//!
//! Anything the PHP parser rejects makes [`parse_dotenv`] fail. PHP's redactor then falls
//! back to a tolerant parse that reads every line on its own, both leniently and exactly as
//! phpdotenv would, and [`parse_dotenv_tolerant`] is the same fallback, so a malformed `.env`
//! never turns redaction off. Values that use variable interpolation
//! (`${NAME}`) are valid in PHP and resolved there. This port does not resolve them, so it reports
//! [`DotenvError::Unsupported`] instead of guessing.

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex as TextRegex;
use regex::bytes::{Regex, RegexBuilder};

/// Why a `.env` file produced no variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotenvError {
    /// phpdotenv rejects the file. PHP's redactor then reads it line by line instead, which
    /// [`parse_dotenv_tolerant`] does here.
    Invalid,
    /// phpdotenv accepts the file, and this port cannot resolve it. The payload names the form.
    Unsupported(&'static str),
}

/// Names and values read from a `.env` file, in order.
pub(crate) type DotenvPairs = Vec<(String, Vec<u8>)>;

/// Parse dotenv content into variables, in the order PHP's array holds them.
///
/// A later definition replaces an earlier one in place, and a name written without `=`
/// clears it, as the loader does. Names with no value are left out.
///
/// # Errors
///
/// See [`DotenvError`].
pub fn parse_dotenv(content: &[u8]) -> Result<Vec<(String, Vec<u8>)>, DotenvError> {
    parse_checked(content).map(|(variables, _)| variables)
}

/// [`parse_dotenv`] and whether the file ends inside a quoted value that never closes.
/// phpdotenv 5.8.1 rejects such a file, so the PHP redactor reads it with its fallback.
pub(crate) fn parse_checked(content: &[u8]) -> Result<(DotenvPairs, bool), DotenvError> {
    let content = content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(content);
    let mut variables: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut interpolates = false;
    let (entries, dangling) = process_lines(&split_lines(content));

    for raw in entries {
        let (name, value) = parse_entry(&raw).ok_or(DotenvError::Invalid)?;

        let value = match value {
            Some((chars, has_variables)) => {
                interpolates |= has_variables;
                Some(chars)
            }
            None => None,
        };

        match positions.get(&name) {
            Some(&at) => variables[at].1 = value,
            None => {
                positions.insert(name.clone(), variables.len());
                variables.push((name, value));
            }
        }
    }

    if interpolates {
        return Err(DotenvError::Unsupported("variable interpolation"));
    }

    Ok((
        variables
            .into_iter()
            .filter_map(|(name, value)| value.map(|value| (name, value)))
            .collect(),
        dangling,
    ))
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

/// The first offset of `needle` in `haystack`. It looks for the first byte, then compares
/// the rest there, rather than comparing every window.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    let mut offset = 0;

    while let Some(at) = haystack[offset..].iter().position(|byte| *byte == first) {
        let start = offset + at;

        if haystack[start + 1..].starts_with(rest) {
            return Some(start);
        }

        offset = start + 1;
    }

    None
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
fn process_lines(lines: &[&[u8]]) -> (Vec<Vec<u8>>, bool) {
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
    // value so the whole file fails to parse, and PHP reads the file with its tolerant
    // fallback (MME-9530). Rust keeps the entries before the dangling value, which is
    // what 5.7 and older read, and the caller adds the tolerant fallback on top, so it
    // never redacts less than PHP does with either version (MME-9508, MME-9530).
    (output, multiline)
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

/// Count double quotes that no backslash precedes, after dropping `\\` pairs. Dropping
/// the pairs leaves one backslash of an odd run and none of an even one, so a quote counts
/// when the run of backslashes right before it is even. No copy of the line is made.
fn looks_like_multiline_stop(line: &[u8], started: bool) -> bool {
    let mut quotes = 0;
    let mut backslashes = 0;

    for &byte in line {
        if byte == b'\\' {
            backslashes += 1;

            continue;
        }

        if byte == b'"' && backslashes % 2 == 0 {
            quotes += 1;
        }

        backslashes = 0;
    }

    if started { quotes > 1 } else { quotes >= 1 }
}

fn is_comment_or_whitespace(line: &[u8]) -> bool {
    let line = trim(line);

    line.is_empty() || line[0] == b'#'
}

/// How many following lines a quoted value may span on the fallback path.
const FALLBACK_QUOTE_MAX_LINES: usize = 64;

/// How many bytes a quoted value may span on the fallback path.
const FALLBACK_QUOTE_MAX_BYTES: usize = 65_536;

/// The tolerant fallback of `SecretRedactor::parseEnvironmentTolerantly()`, for a file
/// phpdotenv rejects. A leading byte order mark is dropped, and two passes are merged,
/// keeping every name and value pair in order, so one bad line never hides
/// another secret:
///
/// - A lenient pass over secret-named `KEY=VALUE` lines (an optional `export` prefix,
///   single or double quotes, trailing comments, any line ending). Each line is read on
///   its own, and a quoted value may close up to [`FALLBACK_QUOTE_MAX_LINES`] lines and
///   [`FALLBACK_QUOTE_MAX_BYTES`] bytes later. A quoted value is kept both unescaped, in
///   one left-to-right pass, and as written.
/// - An exact pass that reads every line, and every double-quoted value phpdotenv would
///   join across lines, with phpdotenv's own entry parser, so `\$`, `\\` and `\n` give
///   the value phpdotenv gives a valid file holding those lines.
///
/// Both passes are linear in the file.
///
/// # Errors
///
/// [`DotenvError::Unsupported`] when the exact pass meets `${NAME}`: PHP resolves it
/// against the other lines, and this port refuses rather than redact less.
pub fn parse_dotenv_tolerant(content: &[u8]) -> Result<Vec<(String, Vec<u8>)>, DotenvError> {
    let content = content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(content);
    let lines = split_lines(content);
    let mut pairs = lenient_pairs(&lines);

    // Without `${` no value refers to another name, so only secret names need reading.
    pairs.extend(exact_pairs(&lines, find(content, b"${").is_none())?);

    // A pair may repeat. The redactor keeps the first name it sees for each value, so a
    // repeat changes nothing, and PHP's de-duplication is not needed here.
    Ok(pairs)
}

/// `lenientEnvironmentPairs()`. A line under a name that is not secret is skipped without
/// reading its value, and never consumes the lines after it.
fn lenient_pairs(lines: &[&[u8]]) -> DotenvPairs {
    let mut pairs = Vec::new();
    let mut assignments = Vec::new();

    for (index, line) in lines.iter().enumerate() {
        let Some((name, raw)) = split_assignment(line) else {
            continue;
        };

        if !crate::is_secret_name(&name) {
            continue;
        }

        for value in tolerant_single_line(raw) {
            pairs.push((name.clone(), value));
        }

        assignments.push((index, name, raw));
    }

    let mut next = 0;

    for (index, name, raw) in assignments {
        if index < next {
            continue;
        }

        if let Some((values, consumed)) = tolerant_multiline(raw, lines, index) {
            for value in values {
                pairs.push((name.clone(), value));
            }

            next = index + consumed + 1;
        }
    }

    pairs
}

/// `exactEnvironmentPairs()`: each line, and each multi-line double-quoted value, through
/// [`parse_entry`]. The search for a start line's closing line stops at the first line with
/// a double quote, and every start line has one, so each line is searched at most once.
fn exact_pairs(lines: &[&[u8]], secret_only: bool) -> Result<DotenvPairs, DotenvError> {
    let mut pairs = Vec::new();

    for (index, line) in lines.iter().enumerate() {
        if !is_comment_or_whitespace(line) {
            push_exact(line, secret_only, &mut pairs)?;
        }

        if !looks_like_multiline_start(line) {
            continue;
        }

        if let Some(end) =
            (index + 1..lines.len()).find(|&end| looks_like_multiline_stop(lines[end], false))
        {
            let joined = lines[index..=end].join(&b'\n');

            if !is_comment_or_whitespace(&joined) {
                push_exact(&joined, secret_only, &mut pairs)?;
            }
        }
    }

    Ok(pairs)
}

fn push_exact(entry: &[u8], secret_only: bool, pairs: &mut DotenvPairs) -> Result<(), DotenvError> {
    if let Some((name, Some((chars, has_variables)))) = parse_entry_named(entry, secret_only) {
        if has_variables {
            return Err(DotenvError::Unsupported("variable interpolation"));
        }

        pairs.push((name, chars));
    }

    Ok(())
}

/// PCRE's `\s`: space, tab, line feed, vertical tab, form feed and carriage return.
fn is_pcre_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

fn skip_pcre_space(bytes: &[u8]) -> &[u8] {
    let skip = bytes
        .iter()
        .take_while(|byte| is_pcre_space(**byte))
        .count();

    &bytes[skip..]
}

/// `ltrim($value)` with PHP's default character list.
fn ltrim(value: &[u8]) -> &[u8] {
    let is_blank = |byte: &u8| matches!(*byte, b' ' | b'\n' | b'\r' | b'\t' | 0 | 0x0B);
    let start = value.iter().take_while(|byte| is_blank(byte)).count();

    &value[start..]
}

/// `splitEnvironmentAssignment()`: the name and the raw value of `[export ]NAME = value`.
fn split_assignment(line: &[u8]) -> Option<(String, &[u8])> {
    let trimmed = trim(line);

    if trimmed.is_empty() || trimmed[0] == b'#' {
        return None;
    }

    let trimmed = match trimmed.strip_prefix(b"export") {
        Some(rest) if rest.first().is_some_and(|byte| is_pcre_space(*byte)) => {
            trim(skip_pcre_space(rest))
        }
        _ => trimmed,
    };

    let name_length = trimmed
        .iter()
        .enumerate()
        .take_while(|(position, byte)| {
            byte.is_ascii_alphabetic() || **byte == b'_' || (*position > 0 && byte.is_ascii_digit())
        })
        .count();

    if name_length == 0 {
        return None;
    }

    let rest = skip_pcre_space(&trimmed[name_length..]);
    let rest = rest.strip_prefix(b"=")?;
    // The name is ASCII, so this cannot fail.
    let name = String::from_utf8_lossy(&trimmed[..name_length]).into_owned();

    Some((name, skip_pcre_space(rest)))
}

/// `parseSingleLineEnvironmentAssignment()`: every form of one value, or none when its
/// quote does not close on the line.
fn tolerant_single_line(raw: &[u8]) -> Vec<Vec<u8>> {
    static COMMENT: OnceLock<Regex> = OnceLock::new();

    if let Some(&quote) = raw.first().filter(|byte| matches!(**byte, b'"' | b'\'')) {
        let body = &raw[1..];

        return closing_quote(body, quote, 0).map_or_else(Vec::new, |closed| {
            vec![unescape(quote, &body[..closed]), body[..closed].to_vec()]
        });
    }

    if ltrim(raw).first() == Some(&b'#') {
        return vec![Vec::new()];
    }

    // `preg_replace('/\s+#.*$/', '', $raw)`.
    let comment = COMMENT.get_or_init(|| {
        RegexBuilder::new(r"\s+#.*")
            .unicode(false)
            .dot_matches_new_line(true)
            .build()
            .expect("the pattern is valid")
    });
    let kept = trim(comment.find(raw).map_or(raw, |found| &raw[..found.start()]));

    // A stray closing quote, as after a bad quote on the line before: with and without it.
    match kept.split_last() {
        Some((b'"' | b'\'', rest)) => vec![kept.to_vec(), rest.to_vec()],
        _ => vec![kept.to_vec()],
    }
}

/// `joinsASecretLine()`: whether `Lines::process()` joins a line that assigns a secret name
/// into the multi-line value of an earlier line. phpdotenv then accepts the file without
/// that line, so the caller also reads it with the tolerant fallback.
pub(crate) fn joins_a_secret_line(content: &[u8]) -> bool {
    if find(content, b"=\"").is_none() {
        return false;
    }

    let mut multiline = false;

    for line in split_lines(content) {
        if multiline {
            if line_name(line)
                .is_some_and(|name| crate::is_secret_name(&String::from_utf8_lossy(name)))
            {
                return true;
            }

            multiline = !looks_like_multiline_stop(line, false);
        } else {
            multiline = looks_like_multiline_start(line);
        }
    }

    false
}

/// `dotenvLineName()`: the text before the first `=`, trimmed, without `export` and its
/// space, and without quotes around it.
fn line_name(line: &[u8]) -> Option<&[u8]> {
    let equals = line.iter().position(|byte| *byte == b'=')?;
    let mut name = trim(&line[..equals]);

    if let Some(rest) = name.strip_prefix(b"export") {
        if rest.first().is_some_and(|byte| is_pcre_space(*byte)) {
            name = trim(skip_pcre_space(rest));
        }
    }

    if name.len() > 2 && matches!(name[0], b'"' | b'\'') && name[name.len() - 1] == name[0] {
        name = &name[1..name.len() - 1];
    }

    Some(name)
}

/// `parseMultilineQuotedAssignment()`: a quoted value that closes on a later line, its
/// forms and the lines it took.
fn tolerant_multiline(raw: &[u8], lines: &[&[u8]], index: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    let quote = *raw.first().filter(|byte| matches!(**byte, b'"' | b'\''))?;
    quoted_value(quote, &raw[1..], lines, index)
}

/// `parseQuotedEnvironmentValue()`. Each new line is scanned once, and the search gives up
/// after [`FALLBACK_QUOTE_MAX_LINES`] lines or [`FALLBACK_QUOTE_MAX_BYTES`] bytes.
fn quoted_value(
    quote: u8,
    body: &[u8],
    lines: &[&[u8]],
    index: usize,
) -> Option<(Vec<Vec<u8>>, usize)> {
    // A quote that closes on its own line is the single-line pass's to read.
    if closing_quote(body, quote, 0).is_some() {
        return None;
    }

    let mut value = body.to_vec();
    let mut bytes = body.len();
    let mut escape_pending = ends_with_unescaped_backslash(body);

    for consumed in 1..=FALLBACK_QUOTE_MAX_LINES {
        let line = *lines.get(index + consumed)?;

        bytes += 1 + line.len();

        if bytes > FALLBACK_QUOTE_MAX_BYTES {
            return None;
        }

        let closed = closing_quote(line, quote, usize::from(escape_pending));

        value.push(b'\n');
        value.extend_from_slice(line);

        if let Some(closed) = closed {
            value.truncate(value.len() - line.len() + closed);

            return Some((vec![unescape(quote, &value), value], consumed));
        }

        escape_pending = ends_with_unescaped_backslash(line);
    }

    None
}

/// `closingQuoteOffset()`: the first `quote` at or after `start` that no backslash escapes,
/// looking at most [`FALLBACK_QUOTE_MAX_BYTES`] bytes ahead.
fn closing_quote(body: &[u8], quote: u8, start: usize) -> Option<usize> {
    let limit = body
        .len()
        .min(start.saturating_add(FALLBACK_QUOTE_MAX_BYTES));
    let mut index = start;

    while index < limit {
        if body[index] == b'\\' {
            // A run of backslashes escapes the byte after it when it is odd.
            let run = body[index..limit]
                .iter()
                .take_while(|byte| **byte == b'\\')
                .count();
            index += run + run % 2;

            continue;
        }

        if body[index] == quote {
            return Some(index);
        }

        index += 1;
    }

    None
}

/// `endsWithUnescapedBackslash()`: an odd run of backslashes at the end.
fn ends_with_unescaped_backslash(body: &[u8]) -> bool {
    body.iter().rev().take_while(|byte| **byte == b'\\').count() % 2 == 1
}

/// `str_replace($search, $replace, $subject)` for one pair: left to right, no overlap.
fn replace_all(subject: &[u8], search: &[u8], replace: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(subject.len());
    let mut index = 0;

    while index < subject.len() {
        if subject[index..].starts_with(search) {
            output.extend_from_slice(replace);
            index += search.len();
        } else {
            output.push(subject[index]);
            index += 1;
        }
    }

    output
}

/// `unescapeEnvironmentValue()`: one left-to-right pass, like PHP's `strtr()`, so an
/// escaped backslash is never read again. Single quotes only unescape `\'`. Double quotes
/// unescape what phpdotenv does, `\"`, `\\`, `\$` and `\f`, `\n`, `\r`, `\t`, `\v`, and
/// keep any other backslash.
fn unescape(quote: u8, value: &[u8]) -> Vec<u8> {
    if quote == b'\'' {
        return replace_all(value, b"\\'", b"'");
    }

    let mut output = Vec::with_capacity(value.len());
    let mut index = 0;

    while index < value.len() {
        let escaped = match value.get(index + 1) {
            Some(&next) if value[index] == b'\\' => match next {
                b'"' | b'\\' | b'$' => Some(next),
                b'f' => Some(0x0C),
                b'n' => Some(b'\n'),
                b'r' => Some(b'\r'),
                b't' => Some(b'\t'),
                b'v' => Some(0x0B),
                _ => None,
            },
            _ => None,
        };

        if let Some(byte) = escaped {
            output.push(byte);
            index += 2;
        } else {
            output.push(value[index]);
            index += 1;
        }
    }

    output
}

/// `EntryParser::parse()`. `None` means the entry is invalid. The value is `None` for a
/// name written without `=`, and otherwise holds the characters and whether any `$` marks a variable.
#[allow(clippy::type_complexity)]
fn parse_entry(entry: &[u8]) -> Option<(String, Option<(Vec<u8>, bool)>)> {
    parse_entry_named(entry, false)
}

/// [`parse_entry`], or `None` early for a name that is not secret when `secret_only` is set.
#[allow(clippy::type_complexity)]
fn parse_entry_named(entry: &[u8], secret_only: bool) -> Option<(String, Option<(Vec<u8>, bool)>)> {
    let (name, value) = match entry.iter().position(|byte| *byte == b'=') {
        Some(at) => (trim(&entry[..at]), Some(trim(&entry[at + 1..]))),
        None => (entry, None),
    };

    if name.is_empty() {
        return None;
    }

    let name = parse_name(name)?;

    if secret_only && !crate::is_secret_name(&name) {
        return None;
    }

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
    static UNICODE: OnceLock<TextRegex> = OnceLock::new();

    // `~\A[a-zA-Z0-9_.]+\z~`, written out by hand.
    if !name.is_empty()
        && name
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'_' | b'.'))
    {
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

    if let Some(unescaped) = parse_simple_double_quoted(value) {
        return Some((unescaped, false));
    }

    let mut state = State::Initial;
    let mut chars = Vec::new();
    let mut variable_starts = Vec::new();

    for token in lex(value) {
        let (chunk, variable, next) = process_token(state, token)?;

        if variable {
            variable_starts.push(chars.len());
        }

        match chunk {
            Chunk::Nothing => {}
            Chunk::Token => chars.extend_from_slice(token),
            Chunk::Escaped(byte) => {
                chars.push(byte);
                push_mb_substituted(&mut chars, &token[1..]);
            }
        }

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

/// What phpdotenv keeps after an escape letter: `Str::substr($token, 1)`, which is
/// `mb_substr()` in UTF-8. mbstring writes one `?` for each maximal invalid subsequence
/// (Unicode's "best practice", as `<[u8]>::utf8_chunks()` splits them): `ff` and the
/// incomplete `e2 82` each become one `?`, and `c0 af` becomes two.
fn push_mb_substituted(chars: &mut Vec<u8>, rest: &[u8]) {
    if rest.is_ascii() {
        chars.extend_from_slice(rest);
        return;
    }
    for chunk in rest.utf8_chunks() {
        chars.extend_from_slice(chunk.valid().as_bytes());
        if !chunk.invalid().is_empty() {
            chars.push(b'?');
        }
    }
}

/// A whole double-quoted ASCII value whose every backslash starts a valid escape and that
/// holds no `$`: the lexer would only unescape it, so do that in one pass (as PHP does with
/// `strtr()`). `None` for any other value, which the lexer then reads. Bytes past ASCII go
/// to the lexer because an escape reads the bytes after it as UTF-8.
fn parse_simple_double_quoted(value: &[u8]) -> Option<Vec<u8>> {
    let inner = value.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    if !inner.is_ascii() {
        return None;
    }
    let mut output = Vec::with_capacity(inner.len());
    let mut index = 0;

    while index < inner.len() {
        match inner[index] {
            b'"' | b'$' => return None,
            b'\\' => {
                output.push(match *inner.get(index + 1)? {
                    escaped @ (b'"' | b'\\' | b'$') => escaped,
                    b'f' => 0x0C,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'v' => 0x0B,
                    _ => return None,
                });
                index += 2;
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }

    Some(output)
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

/// The literal shortcut of `EntryParser::parseValue()`,
/// `~\A(?|([^\s\\'"#$]{1,1000})|'([^']*)'|"([^"\\$]*)")\z~`, written out by hand: up to
/// 1000 bytes with no whitespace, backslash, quote, `#` or `$`, or a whole single-quoted
/// value with no `'` inside, or a whole double-quoted value with no `"`, `\` or `$` inside.
fn parse_literal(value: &[u8]) -> Option<Vec<u8>> {
    let quoted = |quote: u8, forbidden: &[u8]| {
        let inner = value.strip_prefix(&[quote])?.strip_suffix(&[quote])?;

        (!inner.iter().any(|byte| forbidden.contains(byte))).then(|| inner.to_vec())
    };

    match value.first()? {
        b'\'' => quoted(b'\'', b"'"),
        b'"' => quoted(b'"', b"\"\\$"),
        _ => (value.len() <= 1000
            && !value.iter().any(|byte| {
                is_space(*byte) || matches!(*byte, b'\\' | b'\'' | b'"' | b'#' | b'$')
            }))
        .then(|| value.to_vec()),
    }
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

/// What a token adds to the value: nothing, itself, or an escaped control character in
/// place of its first byte.
enum Chunk {
    Nothing,
    Token,
    Escaped(u8),
}

/// `EntryParser::processToken()`: what the token adds, whether it starts a variable, and the
/// next state.
fn process_token(state: State, token: &[u8]) -> Option<(Chunk, bool, State)> {
    let whitespace = || token.iter().all(|byte| is_space(*byte));

    Some(match state {
        State::Initial => match token {
            b"'" => (Chunk::Nothing, false, State::Single),
            b"\"" => (Chunk::Nothing, false, State::Double),
            b"#" => (Chunk::Nothing, false, State::Comment),
            b"$" => (Chunk::Token, true, State::Unquoted),
            _ => (Chunk::Token, false, State::Unquoted),
        },
        State::Unquoted => match token {
            b"#" => (Chunk::Nothing, false, State::Comment),
            b"$" => (Chunk::Token, true, State::Unquoted),
            _ if whitespace() => (Chunk::Nothing, false, State::Whitespace),
            _ => (Chunk::Token, false, State::Unquoted),
        },
        State::Single => match token {
            b"'" => (Chunk::Nothing, false, State::Whitespace),
            _ => (Chunk::Token, false, State::Single),
        },
        State::Double => match token {
            b"\"" => (Chunk::Nothing, false, State::Whitespace),
            b"\\" => (Chunk::Nothing, false, State::Escape),
            b"$" => (Chunk::Token, true, State::Double),
            _ => (Chunk::Token, false, State::Double),
        },
        State::Escape => match token {
            b"\"" | b"\\" | b"$" => (Chunk::Token, false, State::Double),
            _ => {
                let escaped = match token.first()? {
                    b'f' => 0x0C,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'v' => 0x0B,
                    _ => return None,
                };

                (Chunk::Escaped(escaped), false, State::Double)
            }
        },
        State::Whitespace => match token {
            b"#" => (Chunk::Nothing, false, State::Comment),
            _ if !whitespace() => return None,
            _ => (Chunk::Nothing, false, State::Whitespace),
        },
        State::Comment => (Chunk::Nothing, false, State::Comment),
    })
}
