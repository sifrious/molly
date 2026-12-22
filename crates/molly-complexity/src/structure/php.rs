//! `PhpStructure.php`: physical and logical lines, every function's span and nesting, and
//! the normalized code lines duplicate detection compares.

use std::collections::{BTreeMap, BTreeSet};

use super::lexer::{self, Kind};
use super::nesting;
use super::scopes::{self, FunctionKind, Scope, ScopeKind};
use super::stream::{Failure, TokenStream};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionMeasure {
    pub symbol: String,
    pub kind: FunctionKind,
    pub start: usize,
    pub end: usize,
    pub lines: usize,
    pub nesting: Option<usize>,
    pub nesting_line: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLine {
    pub line: usize,
    pub text: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measured {
    pub physical_lines: usize,
    pub logical_lines: usize,
    pub functions: Vec<FunctionMeasure>,
    pub main_nesting: usize,
    pub main_nesting_line: Option<usize>,
    pub code_lines: Vec<CodeLine>,
    pub gaps: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Measure {
    Measured(Measured),
    Malformed {
        physical_lines: usize,
        reason: String,
    },
    Unsupported {
        physical_lines: usize,
        reason: String,
    },
}

/// Measure one PHP source.
pub fn measure(source: &[u8]) -> Measure {
    let physical = physical_lines(source);

    match measure_tokens(source, physical) {
        Ok(measured) => Measure::Measured(measured),
        Err(Failure::Malformed { line, message }) => Measure::Malformed {
            physical_lines: physical,
            reason: format!("Line {line}: {message}"),
        },
        Err(Failure::Unexpected(reason)) => Measure::Unsupported {
            physical_lines: physical,
            reason,
        },
    }
}

fn measure_tokens(source: &[u8], physical: usize) -> Result<Measured, Failure> {
    let stream = TokenStream::parse(source)?;
    let scopes = scopes::all(&stream)?;
    let main = nesting::measure(&stream, 0, stream.count())?;

    Ok(Measured {
        physical_lines: physical,
        logical_lines: logical_lines(&stream),
        functions: functions(&stream, &scopes)?,
        main_nesting: main.depth,
        main_nesting_line: main.line,
        code_lines: code_lines(&stream),
        gaps: gaps(&stream, &scopes),
        warnings: Vec::new(),
    })
}

/// Line terminators (CRLF, CR or LF), plus one for a last line without one.
pub fn physical_lines(source: &[u8]) -> usize {
    if source.is_empty() {
        return 0;
    }
    let breaks = lexer::line_breaks(source);
    let terminated = matches!(source.last(), Some(b'\n' | b'\r'));

    breaks + usize::from(!terminated)
}

/// Segments of `text` split at `\r\n`, `\r` or `\n`, as `preg_split('/\r\n|\r|\n/')`.
fn split_lines(text: &[u8]) -> Vec<&[u8]> {
    let mut segments = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < text.len() {
        match text[index] {
            b'\r' if text.get(index + 1) == Some(&b'\n') => {
                segments.push(&text[start..index]);
                index += 2;
                start = index;
            }
            b'\r' | b'\n' => {
                segments.push(&text[start..index]);
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }
    segments.push(&text[start..]);
    segments
}

/// PHP's `trim()` characters.
fn is_trim(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0 | 0x0b)
}

fn logical_lines(stream: &TokenStream<'_>) -> usize {
    let mut lines = BTreeSet::new();
    for token in &stream.all {
        if matches!(
            token.kind,
            lexer::T_WHITESPACE | lexer::T_COMMENT | lexer::T_DOC_COMMENT
        ) {
            continue;
        }
        for (offset, segment) in split_lines(token.text(stream.source)).iter().enumerate() {
            if segment.iter().any(|byte| !is_trim(*byte)) {
                lines.insert(token.line + offset);
            }
        }
    }
    lines.len()
}

fn functions(stream: &TokenStream<'_>, scopes: &[Scope]) -> Result<Vec<FunctionMeasure>, Failure> {
    let mut functions = Vec::new();
    for scope in scopes {
        let Some(kind) = scope.function else {
            continue;
        };
        let nesting = if kind == FunctionKind::ArrowFunction {
            None
        } else {
            Some(nesting::measure(stream, scope.open + 1, scope.close)?)
        };
        let start = stream.line(scope.keyword);
        let end = last_line(stream, scope.close);
        functions.push(FunctionMeasure {
            symbol: scope.symbol.clone(),
            kind,
            start,
            end,
            lines: end + 1 - start,
            nesting: nesting.map(|depth| depth.depth),
            nesting_line: nesting.and_then(|depth| depth.line),
        });
    }
    Ok(functions)
}

fn last_line(stream: &TokenStream<'_>, index: usize) -> usize {
    stream.tokens[index].line + lexer::line_breaks(stream.text(index))
}

fn starts_preamble(stream: &TokenStream<'_>, index: usize) -> bool {
    stream.is(index, &[lexer::T_USE, lexer::T_NAMESPACE, lexer::T_DECLARE])
        && !(stream.is(index, &[lexer::T_USE]) && stream.is_char(index + 1, b'('))
}

fn code_lines(stream: &TokenStream<'_>) -> Vec<CodeLine> {
    let mut lines: BTreeMap<usize, Vec<&[u8]>> = BTreeMap::new();
    let mut skipped = BTreeSet::new();
    let mut ends: Option<&[Kind]> = None;
    const USE_ENDS: [Kind; 1] = [Kind::Char(b';')];
    const BLOCK_ENDS: [Kind; 2] = [Kind::Char(b';'), Kind::Char(b'{')];

    for (index, token) in stream.tokens.iter().enumerate() {
        if ends.is_none() && !lines.contains_key(&token.line) && starts_preamble(stream, index) {
            ends = Some(if token.kind == lexer::T_USE {
                &USE_ENDS
            } else {
                &BLOCK_ENDS
            });
        }
        if let Some(stops) = ends {
            skipped.insert(token.line);
            if stops.contains(&token.kind) {
                ends = None;
            }
            continue;
        }
        if !skipped.contains(&token.line) {
            lines
                .entry(token.line)
                .or_default()
                .push(token.text(stream.source));
        }
    }

    lines
        .into_iter()
        .map(|(line, texts)| CodeLine {
            line,
            text: texts.join(&b' '),
        })
        .collect()
}

fn gaps(stream: &TokenStream<'_>, scopes: &[Scope]) -> Vec<String> {
    for scope in scopes {
        if scope.kind != ScopeKind::Class {
            continue;
        }
        let mut index = scope.open + 1;
        while index < scope.close {
            if stream.is(index, &[lexer::T_VARIABLE]) && stream.is_char(index + 1, b'{') {
                return vec![
                    "Property hook bodies are not measured for length or nesting.".to_owned(),
                ];
            }
            index = stream.closer(index).unwrap_or(index) + 1;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_physical_lines_like_wc_plus_one() {
        assert_eq!(physical_lines(b""), 0);
        assert_eq!(physical_lines(b"a"), 1);
        assert_eq!(physical_lines(b"a\n"), 1);
        assert_eq!(physical_lines(b"a\r\nb"), 2);
        assert_eq!(physical_lines(b"a\rb\r"), 2);
    }

    #[test]
    fn measures_a_method() {
        let source = b"<?php\nnamespace App;\nclass A {\n    public function b() {\n        if ($x) {\n            foreach ($y as $z) {}\n        }\n    }\n}\n";
        let Measure::Measured(measured) = measure(source) else {
            panic!("measured");
        };
        assert_eq!(measured.functions[0].symbol, "App\\A::b");
        assert_eq!(measured.functions[0].lines, 5);
        assert_eq!(measured.functions[0].nesting, Some(2));
        assert_eq!(measured.functions[0].nesting_line, Some(6));
    }
}
