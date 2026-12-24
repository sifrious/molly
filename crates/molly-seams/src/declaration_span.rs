//! `Sifrious\Molly\Seams\DeclarationSpan`: the line span of one class, interface, trait or enum
//! declaration, found from PHP tokens without running the file.
//!
//! PHP uses `PhpToken::tokenize`. This module lexes only what the span search reads: the
//! keywords `namespace`, `class`, `interface`, `trait`, `enum` and `new`, names, `::`, braces,
//! and the tokens that hide braces (comments, strings, heredocs, inline HTML). Source that this
//! lexer cannot tokenize exactly as PHP does (a short open tag, an unterminated string or comment)
//! ends in [`Unsupported`], so the graph fails closed instead of guessing a line.

/// `DeclarationSpan::RULE`.
pub const RULE: &str = "php-token-declaration-span@1";

/// The result of `DeclarationSpan::find`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub resolution: &'static str,
    pub start_line: Option<i64>,
    pub end_line: Option<i64>,
}

/// Source whose tokens this lexer does not reproduce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported(pub &'static str);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// `T_WHITESPACE`, `T_COMMENT`, `T_DOC_COMMENT` and `T_OPEN_TAG`, which `PhpToken::isIgnorable` skips.
    Ignorable,
    Namespace,
    /// `T_CLASS`, `T_INTERFACE`, `T_TRAIT` or `T_ENUM`.
    ClassLike,
    DoubleColon,
    New,
    /// `T_STRING`.
    Name(Vec<u8>),
    /// `T_NAME_QUALIFIED`.
    Qualified(Vec<u8>),
    /// `{`, `T_CURLY_OPEN` and `T_DOLLAR_OPEN_CURLY_BRACES`.
    Open,
    Close,
    Other,
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    line: i64,
}

fn label_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn label_part(byte: u8) -> bool {
    label_start(byte) || byte.is_ascii_digit()
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: i64,
    tokens: Vec<Token>,
    /// The previous token was `->` or `?->`, so the next label is a property name.
    after_arrow: bool,
}

/// How `script` ended.
enum Ended {
    CloseTag,
    Eof,
    Brace,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            tokens: Vec::new(),
            after_arrow: false,
        }
    }

    fn peek(&self, offset: usize) -> Option<u8> {
        self.src.get(self.pos + offset).copied()
    }

    fn starts_with(&self, text: &[u8]) -> bool {
        self.src[self.pos..].starts_with(text)
    }

    fn starts_with_ci(&self, text: &[u8]) -> bool {
        self.src.len() - self.pos >= text.len()
            && self.src[self.pos..self.pos + text.len()].eq_ignore_ascii_case(text)
    }

    /// Moves forward `count` bytes and counts line breaks the way the Zend lexer does:
    /// `\n` and a `\r` that no `\n` follows.
    fn consume(&mut self, count: usize) {
        for _ in 0..count {
            let Some(byte) = self.peek(0) else { return };
            if byte == b'\n' || (byte == b'\r' && self.peek(1) != Some(b'\n')) {
                self.line += 1;
            }
            self.pos += 1;
        }
    }

    fn push(&mut self, kind: Kind, line: i64) {
        self.tokens.push(Token { kind, line });
    }

    fn run(&mut self) -> Result<(), Unsupported> {
        while self.pos < self.src.len() {
            self.html()?;
            if self.pos >= self.src.len() {
                break;
            }
            self.script(None)?;
        }
        Ok(())
    }

    /// Inline HTML up to the next open tag, then the open tag itself.
    fn html(&mut self) -> Result<(), Unsupported> {
        let line = self.line;
        let start = self.pos;
        while self.pos < self.src.len() {
            if self.starts_with(b"<?") {
                break;
            }
            self.consume(1);
        }
        if self.pos > start {
            self.push(Kind::Other, line);
        }
        if self.pos >= self.src.len() {
            return Ok(());
        }
        let line = self.line;
        if self.starts_with(b"<?=") {
            self.consume(3);
        } else if self.starts_with_ci(b"<?php")
            && self
                .peek(5)
                .is_none_or(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.consume(5);
            match (self.peek(0), self.peek(1)) {
                (Some(b'\r'), Some(b'\n')) => self.consume(2),
                (Some(_), _) if self.pos < self.src.len() => self.consume(1),
                _ => {}
            }
        } else {
            return Err(Unsupported(
                "a short open tag, which depends on the short_open_tag setting",
            ));
        }
        self.push(Kind::Ignorable, line);
        Ok(())
    }

    /// Lexes PHP code. With `Some(depth)` it is the inside of `{$ ... }` or `${ ... }` in a string
    /// and stops after the brace that closes it.
    fn script(&mut self, mut nested: Option<usize>) -> Result<Ended, Unsupported> {
        while let Some(byte) = self.peek(0) {
            let line = self.line;
            if self.after_arrow && !byte.is_ascii_whitespace() && !label_start(byte) {
                self.after_arrow = false;
            }
            match byte {
                b' ' | b'\t' | b'\n' | b'\r' => {
                    while matches!(self.peek(0), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                        self.consume(1);
                    }
                    self.push(Kind::Ignorable, line);
                }
                b'?' if self.peek(1) == Some(b'>') => {
                    if nested.is_some() {
                        return Err(Unsupported("a close tag inside a string expression"));
                    }
                    self.consume(2);
                    match (self.peek(0), self.peek(1)) {
                        (Some(b'\r'), Some(b'\n')) => self.consume(2),
                        (Some(b'\n' | b'\r'), _) => self.consume(1),
                        _ => {}
                    }
                    self.push(Kind::Other, line);
                    return Ok(Ended::CloseTag);
                }
                b'#' if self.peek(1) == Some(b'[') => {
                    self.consume(2);
                    self.push(Kind::Other, line);
                }
                b'#' => self.line_comment(),
                b'/' if self.peek(1) == Some(b'/') => self.line_comment(),
                b'/' if self.peek(1) == Some(b'*') => {
                    self.consume(2);
                    loop {
                        if self.pos >= self.src.len() {
                            return Err(Unsupported("an unterminated comment"));
                        }
                        if self.starts_with(b"*/") {
                            self.consume(2);
                            break;
                        }
                        self.consume(1);
                    }
                    self.push(Kind::Ignorable, line);
                }
                b'\'' => {
                    self.consume(1);
                    loop {
                        match self.peek(0) {
                            None => return Err(Unsupported("an unterminated string")),
                            Some(b'\\') => self.consume(2),
                            Some(b'\'') => {
                                self.consume(1);
                                break;
                            }
                            Some(_) => self.consume(1),
                        }
                    }
                    self.push(Kind::Other, line);
                }
                b'"' | b'`' => self.quoted(byte)?,
                b'<' if self.starts_with(b"<<<") && self.heredoc()? => {}
                b'$' => {
                    self.consume(1);
                    while self.peek(0).is_some_and(label_part) {
                        self.consume(1);
                    }
                    self.push(Kind::Other, line);
                }
                b'-' if self.peek(1) == Some(b'>') => {
                    self.consume(2);
                    self.push(Kind::Other, line);
                    self.after_arrow = true;
                }
                b'?' if self.peek(1) == Some(b'-') && self.peek(2) == Some(b'>') => {
                    self.consume(3);
                    self.push(Kind::Other, line);
                    self.after_arrow = true;
                }
                b':' if self.peek(1) == Some(b':') => {
                    self.consume(2);
                    self.push(Kind::DoubleColon, line);
                }
                b'\\' if self.peek(1).is_some_and(label_start) => self.name(),
                byte if label_start(byte) => self.name(),
                byte if byte.is_ascii_digit() => {
                    while self
                        .peek(0)
                        .is_some_and(|next| label_part(next) || next == b'.')
                    {
                        self.consume(1);
                    }
                    self.push(Kind::Other, line);
                }
                b'{' => {
                    self.consume(1);
                    self.push(Kind::Open, line);
                    if let Some(depth) = nested.as_mut() {
                        *depth += 1;
                    }
                }
                b'}' => {
                    self.consume(1);
                    self.push(Kind::Close, line);
                    if let Some(depth) = nested.as_mut() {
                        if *depth == 0 {
                            return Ok(Ended::Brace);
                        }
                        *depth -= 1;
                    }
                }
                _ => {
                    self.consume(1);
                    self.push(Kind::Other, line);
                }
            }
        }
        if nested.is_some() {
            return Err(Unsupported("an unterminated string expression"));
        }
        Ok(Ended::Eof)
    }

    fn line_comment(&mut self) {
        let line = self.line;
        while let Some(byte) = self.peek(0) {
            if byte == b'\n' || byte == b'\r' || self.starts_with(b"?>") {
                break;
            }
            self.consume(1);
        }
        self.push(Kind::Ignorable, line);
    }

    fn label(&mut self) {
        while self.peek(0).is_some_and(label_part) {
            self.consume(1);
        }
    }

    /// A label, a qualified name, or a keyword.
    fn name(&mut self) {
        let line = self.line;
        let start = self.pos;
        let leading = self.peek(0) == Some(b'\\');
        if leading {
            self.consume(1);
        }
        self.label();
        if self.after_arrow && !leading {
            self.after_arrow = false;
            self.push(Kind::Name(self.src[start..self.pos].to_vec()), line);
            return;
        }
        self.after_arrow = false;
        let first_end = self.pos;
        let mut qualified = leading;
        while self.peek(0) == Some(b'\\') && self.peek(1).is_some_and(label_start) {
            qualified = true;
            self.consume(1);
            self.label();
        }
        let text = self.src[start..self.pos].to_vec();
        if qualified {
            let relative =
                !leading && self.src[start..first_end].eq_ignore_ascii_case(b"namespace");
            let kind = if leading || relative {
                Kind::Other
            } else {
                Kind::Qualified(text)
            };
            self.push(kind, line);
            return;
        }
        let word = text.to_ascii_lowercase();
        let kind = match word.as_slice() {
            b"namespace" => Kind::Namespace,
            b"class" | b"interface" | b"trait" => Kind::ClassLike,
            b"enum" if self.enum_follows() => Kind::ClassLike,
            b"new" => Kind::New,
            _ => Kind::Name(text),
        };
        self.push(kind, line);
    }

    /// The lexer rules for `enum`: it is a keyword when a label follows, except `extends` and `implements`.
    fn enum_follows(&self) -> bool {
        let mut index = self.pos;
        let src = self.src;
        let mut skipped = false;
        loop {
            match src.get(index) {
                Some(b' ' | b'\t' | b'\n' | b'\r') => index += 1,
                Some(b'/') if src.get(index + 1) == Some(&b'*') => {
                    let Some(end) = src[index + 2..].windows(2).position(|pair| pair == b"*/")
                    else {
                        return false;
                    };
                    index += 2 + end + 2;
                }
                Some(b'#') if src.get(index + 1) != Some(&b'[') => {
                    while src
                        .get(index)
                        .is_some_and(|byte| !matches!(byte, b'\n' | b'\r'))
                    {
                        index += 1;
                    }
                }
                Some(b'/') if src.get(index + 1) == Some(&b'/') => {
                    while src
                        .get(index)
                        .is_some_and(|byte| !matches!(byte, b'\n' | b'\r'))
                    {
                        index += 1;
                    }
                }
                _ => break,
            }
            skipped = true;
        }
        if !skipped {
            return false;
        }
        let rest = &src[index..];
        let lower =
            |text: &[u8]| rest.len() >= text.len() && rest[..text.len()].eq_ignore_ascii_case(text);
        if lower(b"extends") || lower(b"implements") {
            return false;
        }
        rest.first().is_some_and(|byte| label_start(*byte))
    }

    /// A double-quoted or backtick string. Interpolated `{$ ... }` and `${ ... }` hold braces.
    fn quoted(&mut self, quote: u8) -> Result<(), Unsupported> {
        let line = self.line;
        self.consume(1);
        self.interpolated(Some(quote), None)?;
        self.push(Kind::Other, line);
        Ok(())
    }

    /// The body of a double-quoted string (up to `quote`) or of a heredoc (up to its closing label).
    fn interpolated(
        &mut self,
        quote: Option<u8>,
        heredoc: Option<&[u8]>,
    ) -> Result<(), Unsupported> {
        let mut line_start = heredoc.is_some();
        loop {
            if let (Some(label), true) = (heredoc, line_start) {
                if let Some(length) = self.heredoc_end(label) {
                    self.consume(length);
                    return Ok(());
                }
            }
            line_start = false;
            let Some(byte) = self.peek(0) else {
                return Err(Unsupported("an unterminated string"));
            };
            match byte {
                b'\\' => {
                    self.consume(1);
                    if let Some(next) = self.peek(0) {
                        self.consume(1);
                        line_start = matches!(next, b'\n' | b'\r');
                    }
                }
                byte if Some(byte) == quote => {
                    self.consume(1);
                    return Ok(());
                }
                b'{' if self.peek(1) == Some(b'$') => {
                    let line = self.line;
                    self.consume(1);
                    self.push(Kind::Open, line);
                    self.script(Some(0))?;
                }
                b'$' if self.peek(1) == Some(b'{') => {
                    let line = self.line;
                    self.consume(2);
                    self.push(Kind::Open, line);
                    self.script(Some(0))?;
                }
                b'$' if self.peek(1).is_some_and(label_start) => {
                    self.consume(1);
                    self.label();
                }
                b'\n' | b'\r' => {
                    self.consume(1);
                    line_start = true;
                }
                _ => self.consume(1),
            }
        }
    }

    /// The length of a closing heredoc label at the cursor: optional indentation, the label, then a non-label byte.
    fn heredoc_end(&self, label: &[u8]) -> Option<usize> {
        let mut index = self.pos;
        while matches!(self.src.get(index), Some(b' ' | b'\t')) {
            index += 1;
        }
        if !self.src[index..].starts_with(label) {
            return None;
        }
        index += label.len();
        if self.src.get(index).is_some_and(|byte| label_part(*byte)) {
            return None;
        }
        Some(index - self.pos)
    }

    /// `<<<ID`, `<<<"ID"` or `<<<'ID'` at the cursor. Returns false when it is the shift operator.
    fn heredoc(&mut self) -> Result<bool, Unsupported> {
        let line = self.line;
        let mut index = self.pos + 3;
        while matches!(self.src.get(index), Some(b' ' | b'\t')) {
            index += 1;
        }
        let quote = match self.src.get(index) {
            Some(b'\'') => Some(b'\''),
            Some(b'"') => Some(b'"'),
            _ => None,
        };
        if quote.is_some() {
            index += 1;
        }
        let start = index;
        if !self.src.get(index).is_some_and(|byte| label_start(*byte)) {
            return Ok(false);
        }
        while self.src.get(index).is_some_and(|byte| label_part(*byte)) {
            index += 1;
        }
        let label = self.src[start..index].to_vec();
        if let Some(quote) = quote {
            if self.src.get(index) != Some(&quote) {
                return Ok(false);
            }
            index += 1;
        }
        let newline = match (self.src.get(index), self.src.get(index + 1)) {
            (Some(b'\r'), Some(b'\n')) => 2,
            (Some(b'\n' | b'\r'), _) => 1,
            _ => return Ok(false),
        };
        self.consume(index + newline - self.pos);
        if quote == Some(b'\'') {
            // A nowdoc has no escapes or interpolation.
            let mut line_start = true;
            loop {
                if line_start {
                    if let Some(length) = self.heredoc_end(&label) {
                        self.consume(length);
                        break;
                    }
                }
                let Some(byte) = self.peek(0) else {
                    return Err(Unsupported("an unterminated nowdoc"));
                };
                line_start = matches!(byte, b'\n' | b'\r');
                self.consume(1);
            }
        } else {
            self.interpolated(None, Some(&label))?;
        }
        self.push(Kind::Other, line);
        Ok(true)
    }
}

fn significant(tokens: &[Token], index: usize, forward: bool) -> Option<&Token> {
    let mut at = index;
    loop {
        at = if forward {
            at.checked_add(1)?
        } else {
            at.checked_sub(1)?
        };
        let token = tokens.get(at)?;
        if token.kind != Kind::Ignorable {
            return Some(token);
        }
    }
}

fn closing_line(tokens: &[Token], start: usize) -> Option<i64> {
    let mut depth: i64 = 0;
    for token in &tokens[start..] {
        match token.kind {
            Kind::Open => depth += 1,
            Kind::Close => {
                depth -= 1;
                if depth == 0 {
                    return Some(token.line);
                }
            }
            _ => {}
        }
    }
    None
}

/// `DeclarationSpan::find`.
pub fn find(contents: &[u8], symbol: &str) -> Result<Span, Unsupported> {
    let mut lexer = Lexer::new(contents);
    lexer.run()?;
    let tokens = lexer.tokens;
    let wanted = symbol
        .trim_start_matches('\\')
        .as_bytes()
        .to_ascii_lowercase();
    let mut namespace: Vec<u8> = Vec::new();
    let mut matches: Vec<(i64, Option<i64>)> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.kind == Kind::Namespace {
            namespace = match significant(&tokens, index, true).map(|next| &next.kind) {
                Some(Kind::Name(text) | Kind::Qualified(text)) => text.clone(),
                _ => Vec::new(),
            };
        }
        if token.kind != Kind::ClassLike {
            continue;
        }
        if matches!(
            significant(&tokens, index, false).map(|previous| &previous.kind),
            Some(Kind::DoubleColon | Kind::New)
        ) {
            continue;
        }
        if let Some(Kind::Name(name)) = significant(&tokens, index, true).map(|next| &next.kind) {
            let mut full = namespace.clone();
            full.push(b'\\');
            full.extend_from_slice(name);
            let start = full
                .iter()
                .position(|byte| *byte != b'\\')
                .unwrap_or(full.len());
            if full[start..].eq_ignore_ascii_case(&wanted) {
                matches.push((token.line, closing_line(&tokens, index)));
            }
        }
    }
    Ok(match matches.as_slice() {
        [] => Span {
            resolution: "unresolved",
            start_line: None,
            end_line: None,
        },
        [(start, end)] => Span {
            resolution: if end.is_none() {
                "unterminated"
            } else {
                "resolved"
            },
            start_line: Some(*start),
            end_line: *end,
        },
        _ => Span {
            resolution: "ambiguous",
            start_line: None,
            end_line: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(source: &str, symbol: &str) -> (&'static str, Option<i64>, Option<i64>) {
        let span = find(source.as_bytes(), symbol).expect("lexes");
        (span.resolution, span.start_line, span.end_line)
    }

    #[test]
    fn finds_a_class_by_namespace_and_name() {
        let source =
            "<?php\n\nnamespace App\\Http;\n\nfinal class Home\n{\n    public function a() {}\n}\n";
        assert_eq!(
            span(source, "App\\Http\\Home"),
            ("resolved", Some(5), Some(8))
        );
        assert_eq!(
            span(source, "\\app\\http\\HOME"),
            ("resolved", Some(5), Some(8))
        );
        assert_eq!(span(source, "App\\Home"), ("unresolved", None, None));
    }

    #[test]
    fn braces_in_strings_and_comments_do_not_count() {
        let source = "<?php\nclass A {\n  // }\n  /* } */\n  public $a = '}';\n  public $b = \"{$x[1]} }\";\n  #[Attr]\n  public function f() { return <<<EOT\n}\nEOT; }\n}\n";
        assert_eq!(span(source, "A"), ("resolved", Some(2), Some(11)));
    }

    #[test]
    fn class_constants_and_anonymous_classes_are_not_declarations() {
        let source = "<?php\nnamespace N;\n$a = Foo::class;\n$b = new class {};\n$c->class;\nclass Real {}\n";
        assert_eq!(span(source, "N\\Real"), ("resolved", Some(6), Some(6)));
        assert_eq!(span(source, "Foo"), ("unresolved", None, None));
    }

    #[test]
    fn two_declarations_are_ambiguous_and_an_open_one_unterminated() {
        assert_eq!(span("<?php\nclass A {}\nclass A {}\n", "A").0, "ambiguous");
        assert_eq!(
            span("<?php\nclass A {\n", "A"),
            ("unterminated", Some(2), None)
        );
    }

    #[test]
    fn enums_and_namespace_braces_resolve() {
        let source = "<?php\nnamespace P {\n enum Kind: string\n {\n case A = 'a';\n }\n}\n";
        assert_eq!(span(source, "P\\Kind"), ("resolved", Some(3), Some(6)));
    }

    #[test]
    fn unsupported_source_is_refused() {
        assert!(find(b"<?php\n$a = 'open", "A").is_err());
        assert!(find(b"<?php\n/* open", "A").is_err());
        assert!(find(b"<? echo 1;", "A").is_err());
    }
}
