//! `TokenStream.php`: one PHP source as tokens, with every bracket paired.

use super::lexer::{self, Kind, Token};

/// Why a source could not be measured. `Malformed` is what PHP reports as a `ParseError`;
/// `Unexpected` is PHP's `UnexpectedValueException` (the file is reported unsupported).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Malformed { line: usize, message: String },
    Unexpected(String),
}

pub struct TokenStream<'a> {
    pub source: &'a [u8],
    pub all: Vec<Token>,
    pub tokens: Vec<Token>,
    pairs: Vec<Option<usize>>,
}

impl<'a> TokenStream<'a> {
    /// Tokens of `source`. Unbalanced brackets are the scanner `ParseError` PHP throws, with
    /// PHP's message, so they are reported as malformed.
    pub fn parse(source: &'a [u8]) -> Result<Self, Failure> {
        let all = lexer::tokenize(source);
        let tokens: Vec<Token> = all.iter().copied().filter(|t| !t.is_ignorable()).collect();
        let pairs = pairs(&tokens, &all, source)?;
        unterminated(&all, source)?;

        Ok(TokenStream {
            source,
            all,
            tokens,
            pairs,
        })
    }

    pub fn count(&self) -> usize {
        self.tokens.len()
    }

    pub fn is(&self, index: usize, kinds: &[Kind]) -> bool {
        self.tokens
            .get(index)
            .is_some_and(|token| kinds.contains(&token.kind))
    }

    pub fn is_char(&self, index: usize, byte: u8) -> bool {
        self.is(index, &[Kind::Char(byte)])
    }

    pub fn line(&self, index: usize) -> usize {
        self.tokens[index].line
    }

    pub fn text(&self, index: usize) -> &'a [u8] {
        self.tokens[index].text(self.source)
    }

    /// The index of the bracket closing the one at `index`, or `None` when it opens none.
    pub fn closer(&self, index: usize) -> Option<usize> {
        self.pairs
            .get(index)
            .copied()
            .flatten()
            .filter(|partner| *partner > index)
    }

    pub fn after_parentheses(&self, index: usize, reading: &str) -> Result<usize, Failure> {
        if !self.is_char(index, b'(') {
            return Err(self.unexpected(index, reading));
        }

        Ok(self.require_closer(index, reading)? + 1)
    }

    pub fn require_closer(&self, index: usize, reading: &str) -> Result<usize, Failure> {
        self.closer(index)
            .ok_or_else(|| self.unexpected(index, reading))
    }

    pub fn unexpected(&self, index: usize, reading: &str) -> Failure {
        Failure::Unexpected(match self.tokens.get(index) {
            None => format!("Unexpected end of file while {reading}."),
            Some(token) => format!(
                "Unexpected {} at line {} while {reading}.",
                token.kind.name(),
                token.line
            ),
        })
    }
}

fn opens(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Char(b'(' | b'[' | b'{') | lexer::T_CURLY_OPEN | lexer::T_DOLLAR_OPEN_CURLY_BRACES
    ) || kind == lexer::T_ATTRIBUTE
}

/// The bracket PHP's scanner records for an opening token.
fn opening_char(kind: Kind) -> u8 {
    match kind {
        Kind::Char(byte) => byte,
        kind if kind == lexer::T_ATTRIBUTE => b'[',
        _ => b'{',
    }
}

/// PHP's `report_bad_nesting()`: the message of a scanner `ParseError` for brackets.
fn bad_nesting(opening: u8, opening_line: usize, line: usize, closing: Option<u8>) -> Failure {
    let mut message = format!("Unclosed '{}'", opening as char);
    if opening_line != line {
        message.push_str(&format!(" on line {opening_line}"));
    }
    if let Some(closing) = closing {
        message.push_str(&format!(" does not match '{}'", closing as char));
    }
    Failure::Malformed { line, message }
}

/// Pair every bracket, failing as PHP's scanner does (`Unmatched '}'`, `Unclosed '{' on line 2`,
/// `Unclosed '(' does not match ']'`). The line of an end-of-file failure is the last line.
fn pairs(tokens: &[Token], all: &[Token], source: &[u8]) -> Result<Vec<Option<usize>>, Failure> {
    let mut pairs = vec![None; tokens.len()];
    let mut open: Vec<usize> = Vec::new();

    for (index, token) in tokens.iter().enumerate() {
        if opens(token.kind) {
            open.push(index);
        } else if let Kind::Char(closing @ (b')' | b']' | b'}')) = token.kind {
            let Some(start) = open.pop() else {
                return Err(Failure::Malformed {
                    line: token.line,
                    message: format!("Unmatched '{}'", closing as char),
                });
            };
            let opening = opening_char(tokens[start].kind);
            let expected = match opening {
                b'(' => b')',
                b'[' => b']',
                _ => b'}',
            };
            if closing != expected {
                return Err(bad_nesting(
                    opening,
                    tokens[start].line,
                    token.line,
                    Some(closing),
                ));
            }
            pairs[start] = Some(index);
            pairs[index] = Some(start);
        }
    }

    if let Some(last) = open.last() {
        return Err(bad_nesting(
            opening_char(tokens[*last].kind),
            tokens[*last].line,
            end_line(all, source),
            None,
        ));
    }

    Ok(pairs)
}

/// The last line of the source, where PHP reports an error at end of file.
fn end_line(all: &[Token], source: &[u8]) -> usize {
    all.last().map_or(1, |token| {
        token.line + lexer::line_breaks(&source[token.start..token.end])
    })
}

/// End of file inside a comment, string, command or heredoc. The comment is PHP's scanner error,
/// with its message; the others are parser errors, reported with PHP's opening words
/// (`syntax error, unexpected end of file`) but not always its full `expecting …` text.
fn unterminated(all: &[Token], source: &[u8]) -> Result<(), Failure> {
    let end = end_line(all, source);
    /// What the scanner is inside: a string opened by a token, or code inside `{$` / `${`.
    #[derive(Clone, Copy, PartialEq)]
    enum Context {
        Text(Kind),
        Code,
    }
    let mut stack: Vec<Context> = Vec::new();
    for token in all {
        let text = token.text(source);
        if (token.kind == lexer::T_COMMENT || token.kind == lexer::T_DOC_COMMENT)
            && text.starts_with(b"/*")
            && (text.len() < 4 || !text.ends_with(b"*/"))
        {
            return Err(Failure::Malformed {
                line: token.line,
                message: format!("Unterminated comment starting line {}", token.line),
            });
        }
        let in_code = matches!(stack.last(), None | Some(Context::Code));
        match token.kind {
            Kind::Char(b'"' | b'`') | Kind::T("T_START_HEREDOC") if in_code => {
                stack.push(Context::Text(token.kind));
            }
            Kind::Char(quote @ (b'"' | b'`')) => {
                if stack.last() == Some(&Context::Text(Kind::Char(quote))) {
                    stack.pop();
                }
            }
            Kind::T("T_END_HEREDOC") => {
                if stack.last() == Some(&Context::Text(Kind::T("T_START_HEREDOC"))) {
                    stack.pop();
                }
            }
            kind if kind == lexer::T_CURLY_OPEN || kind == lexer::T_DOLLAR_OPEN_CURLY_BRACES => {
                stack.push(Context::Code);
            }
            Kind::Char(b'{') if in_code && !stack.is_empty() => stack.push(Context::Code),
            Kind::Char(b'}') if stack.last() == Some(&Context::Code) => {
                stack.pop();
            }
            Kind::T("T_ENCAPSED_AND_WHITESPACE") if in_code => {
                // String content outside any string: an unclosed single-quoted string.
                return Err(Failure::Malformed {
                    line: token.line,
                    message: "syntax error, unexpected string content".to_owned(),
                });
            }
            _ => {}
        }
    }
    let open = stack.iter().rev().find_map(|context| match context {
        Context::Text(kind) => Some(*kind),
        Context::Code => None,
    });
    match open {
        None => Ok(()),
        Some(Kind::Char(b'`')) => Err(Failure::Malformed {
            line: end,
            message: "syntax error, unexpected end of file, expecting \"`\"".to_owned(),
        }),
        Some(_) => Err(Failure::Malformed {
            line: end,
            message: "syntax error, unexpected end of file".to_owned(),
        }),
    }
}
