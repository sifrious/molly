//! Just enough of PHP's tokenizer to answer one question the RED classifier asks: does a test
//! file name a database trait outside comments, strings and top-level `use` imports?
//!
//! `RecordRedBaseline::namesDatabaseTrait` walks `token_get_all()`. This lexer produces the
//! tokens that walk looks at: names (`T_STRING`, `T_NAME_QUALIFIED`, `T_NAME_FULLY_QUALIFIED`),
//! `use` (`T_USE`), braces, including the `{$` and `${` that open code inside a string, and
//! every other piece of code as an opaque token. Comments, whitespace and string text are left
//! out, so `RefreshDatabase` in a comment or a string never counts. Names inside string
//! interpolation (`"{$a->RefreshDatabase}"`, `"$a->RefreshDatabase"`) are names, as in PHP.

/// The trait names that migrate a test database.
const DATABASE_TRAITS: &[&str] = &[
    "RefreshDatabase",
    "LazilyRefreshDatabase",
    "DatabaseMigrations",
    "DatabaseTruncation",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A name: `Foo`, `A\B` or `\A\B`. Keywords other than `use` are `Other`.
    Name(String),
    /// The `use` keyword, in any case.
    Use,
    Open,
    Close,
    /// Any other token, with its text.
    Other(String),
}

/// Whether the code names a database trait as `namesDatabaseTrait` decides.
pub fn names_database_trait(source: &[u8]) -> bool {
    let tokens = tokenize(source);
    let mut depth: i64 = 0;
    let mut importing = false;
    for (index, token) in tokens.iter().enumerate() {
        if importing {
            importing = *token != Token::Other(";".to_owned());
            continue;
        }
        match token {
            Token::Open => depth += 1,
            Token::Close => depth -= 1,
            Token::Use
                if depth == 0 && tokens.get(index + 1) != Some(&Token::Other("(".into())) =>
            {
                importing = true;
            }
            Token::Name(name) => {
                let last = name.rsplit('\\').next().unwrap_or(name);
                if DATABASE_TRAITS.contains(&last) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn is_name_byte(byte: u8) -> bool {
    is_name_start(byte) || byte.is_ascii_digit()
}

/// PHP keywords that are never `T_STRING`. Only the ones a test file plausibly holds matter,
/// and none of them is a database trait name, so the list only has to recognize `use`.
fn keyword_token(word: &str) -> Token {
    if word.eq_ignore_ascii_case("use") {
        Token::Use
    } else {
        Token::Name(word.to_owned())
    }
}

struct Lexer<'a> {
    source: &'a [u8],
    at: usize,
    tokens: Vec<Token>,
}

fn tokenize(source: &[u8]) -> Vec<Token> {
    let mut lexer = Lexer {
        source,
        at: 0,
        tokens: Vec::new(),
    };
    lexer.html();
    lexer.tokens
}

impl Lexer<'_> {
    fn peek(&self, offset: usize) -> Option<u8> {
        self.source.get(self.at + offset).copied()
    }

    fn starts_with(&self, text: &[u8]) -> bool {
        self.source[self.at..].starts_with(text)
    }

    fn starts_with_ignore_case(&self, text: &[u8]) -> bool {
        self.source.len() >= self.at + text.len()
            && self.source[self.at..self.at + text.len()].eq_ignore_ascii_case(text)
    }

    /// Inline HTML until an open tag, then code until a close tag, and so on.
    fn html(&mut self) {
        while self.at < self.source.len() {
            if self.starts_with_ignore_case(b"<?php")
                && self.peek(5).is_none_or(|byte| byte.is_ascii_whitespace())
            {
                self.at += 5;
                self.code(false);
            } else if self.starts_with(b"<?=") {
                self.at += 3;
                self.tokens.push(Token::Other("echo".into()));
                self.code(false);
            } else {
                self.at += 1;
            }
        }
    }

    /// Code until `?>`, the end, or (inside a string) the `}` that closes `{$`.
    fn code(&mut self, in_string: bool) {
        let mut braces = 0usize;
        while let Some(byte) = self.peek(0) {
            if !in_string && self.starts_with(b"?>") {
                self.at += 2;
                self.tokens.push(Token::Other("?>".into()));
                return;
            }
            match byte {
                b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c => self.at += 1,
                b'#' if self.peek(1) == Some(b'[') => {
                    self.at += 2;
                    self.tokens.push(Token::Other("#[".into()));
                }
                b'#' => self.line_comment(),
                b'/' if self.peek(1) == Some(b'/') => self.line_comment(),
                b'/' if self.peek(1) == Some(b'*') => self.block_comment(),
                b'\'' => self.single_quoted(),
                b'"' => {
                    self.at += 1;
                    self.interpolated(Terminator::Quote);
                }
                b'`' => {
                    self.at += 1;
                    self.interpolated(Terminator::Backtick);
                }
                b'<' if self.starts_with(b"<<<") => self.heredoc(),
                b'{' => {
                    self.at += 1;
                    braces += 1;
                    self.tokens.push(Token::Open);
                }
                b'}' => {
                    self.at += 1;
                    self.tokens.push(Token::Close);
                    if in_string {
                        if braces == 0 {
                            return;
                        }
                        braces -= 1;
                    }
                }
                b'$' if self.peek(1).is_some_and(is_name_start) => {
                    self.at += 1;
                    let name = self.name_bytes();
                    self.tokens.push(Token::Other(format!("${name}")));
                }
                b'\\' if self.peek(1).is_some_and(is_name_start) => {
                    self.at += 1;
                    let name = self.qualified();
                    self.tokens.push(Token::Name(format!("\\{name}")));
                }
                byte if is_name_start(byte) => {
                    let name = self.qualified();
                    if name.contains('\\') {
                        self.tokens.push(Token::Name(name));
                    } else {
                        self.tokens.push(keyword_token(&name));
                    }
                }
                byte if byte.is_ascii_digit() => {
                    while self.peek(0).is_some_and(is_name_byte) {
                        self.at += 1;
                    }
                    self.tokens.push(Token::Other("0".into()));
                }
                _ => {
                    self.at += 1;
                    self.tokens.push(Token::Other((byte as char).to_string()));
                }
            }
        }
    }

    fn name_bytes(&mut self) -> String {
        let start = self.at;
        while self.peek(0).is_some_and(is_name_byte) {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.source[start..self.at]).into_owned()
    }

    /// A name with `\` separators, as PHP 8 lexes `A\B\C` into one token.
    fn qualified(&mut self) -> String {
        let mut name = self.name_bytes();
        while self.peek(0) == Some(b'\\') && self.peek(1).is_some_and(is_name_start) {
            self.at += 1;
            name.push('\\');
            name.push_str(&self.name_bytes());
        }
        name
    }

    fn line_comment(&mut self) {
        while let Some(byte) = self.peek(0) {
            if byte == b'\n' || self.starts_with(b"?>") {
                return;
            }
            self.at += 1;
        }
    }

    fn block_comment(&mut self) {
        self.at += 2;
        while self.at < self.source.len() && !self.starts_with(b"*/") {
            self.at += 1;
        }
        self.at = (self.at + 2).min(self.source.len());
    }

    fn single_quoted(&mut self) {
        self.at += 1;
        while let Some(byte) = self.peek(0) {
            self.at += 1;
            match byte {
                b'\\' => self.at += 1,
                b'\'' => break,
                _ => {}
            }
        }
        self.tokens.push(Token::Other("'string'".into()));
    }

    /// The text of a `"..."`, `` `...` `` or heredoc body, with its interpolated code.
    fn interpolated(&mut self, end: Terminator<'_>) {
        loop {
            if self.at >= self.source.len() {
                return;
            }
            match &end {
                Terminator::Quote if self.peek(0) == Some(b'"') => {
                    self.at += 1;
                    return;
                }
                Terminator::Backtick if self.peek(0) == Some(b'`') => {
                    self.at += 1;
                    return;
                }
                Terminator::Heredoc(label) if self.at_heredoc_end(label) => return,
                _ => {}
            }
            match self.peek(0) {
                Some(b'\\') => self.at += 2,
                Some(b'{') if self.peek(1) == Some(b'$') => {
                    self.at += 1;
                    self.tokens.push(Token::Open);
                    self.code(true);
                }
                Some(b'$') if self.peek(1) == Some(b'{') => {
                    self.at += 2;
                    self.tokens.push(Token::Open);
                    self.code(true);
                }
                Some(b'$') if self.peek(1).is_some_and(is_name_start) => {
                    self.at += 1;
                    self.name_bytes();
                    self.simple_interpolation();
                }
                _ => self.at += 1,
            }
        }
    }

    /// After `$name` in a string: `->prop`, `?->prop` or `[key]` are tokens of their own.
    fn simple_interpolation(&mut self) {
        if self.starts_with(b"->") && self.peek(2).is_some_and(is_name_start) {
            self.at += 2;
            let name = self.name_bytes();
            self.tokens.push(Token::Name(name));
        } else if self.starts_with(b"?->") && self.peek(3).is_some_and(is_name_start) {
            self.at += 3;
            let name = self.name_bytes();
            self.tokens.push(Token::Name(name));
        } else if self.peek(0) == Some(b'[') {
            self.at += 1;
            if self.peek(0).is_some_and(is_name_start) {
                let name = self.name_bytes();
                self.tokens.push(Token::Name(name));
            }
            while let Some(byte) = self.peek(0) {
                self.at += 1;
                if byte == b']' {
                    break;
                }
            }
        }
    }

    fn heredoc(&mut self) {
        let start = self.at;
        self.at += 3;
        while matches!(self.peek(0), Some(b' ' | b'\t')) {
            self.at += 1;
        }
        let quote = match self.peek(0) {
            Some(quote @ (b'\'' | b'"')) => {
                self.at += 1;
                Some(quote)
            }
            _ => None,
        };
        if !self.peek(0).is_some_and(is_name_start) {
            // `<<<` with no label is not a heredoc; treat `<` as an operator.
            self.at = start + 1;
            self.tokens.push(Token::Other("<".into()));
            return;
        }
        let label = self.name_bytes();
        if quote.is_some() {
            self.at += 1;
        }
        // The body starts on the next line.
        while let Some(byte) = self.peek(0) {
            self.at += 1;
            if byte == b'\n' {
                break;
            }
        }
        if quote == Some(b'\'') {
            while self.at < self.source.len() && !self.at_heredoc_end(&label) {
                self.at += 1;
            }
        } else {
            self.interpolated(Terminator::Heredoc(&label));
        }
        // Skip the closing label.
        while matches!(self.peek(0), Some(b' ' | b'\t')) {
            self.at += 1;
        }
        self.at = (self.at + label.len()).min(self.source.len());
        self.tokens.push(Token::Other("heredoc".into()));
    }

    /// Whether the cursor is at the start of a line (after indentation) that closes the heredoc.
    fn at_heredoc_end(&self, label: &str) -> bool {
        let line_start = self.at == 0 || self.source[self.at - 1] == b'\n';
        if !line_start {
            return false;
        }
        let mut at = self.at;
        while matches!(self.source.get(at), Some(b' ' | b'\t')) {
            at += 1;
        }
        self.source[at..].starts_with(label.as_bytes())
            && !self
                .source
                .get(at + label.len())
                .copied()
                .is_some_and(is_name_byte)
    }
}

enum Terminator<'a> {
    Quote,
    Backtick,
    Heredoc(&'a str),
}

#[cfg(test)]
mod tests {
    use super::names_database_trait;

    fn names(source: &str) -> bool {
        names_database_trait(source.as_bytes())
    }

    #[test]
    fn counts_applied_traits_only() {
        assert!(names("<?php uses(RefreshDatabase::class);"));
        assert!(!names(
            "<?php use Illuminate\\Foundation\\Testing\\RefreshDatabase;"
        ));
        assert!(!names("<?php // RefreshDatabase\n/* RefreshDatabase */"));
        assert!(!names(
            "<?php $a = 'RefreshDatabase'; $b = \"RefreshDatabase\";"
        ));
        assert!(names("<?php class A { use DatabaseMigrations; }"));
        assert!(names(
            "<?php $f = function () use ($x) {}; uses(DatabaseTruncation::class);"
        ));
        assert!(names("<?php $s = \"{$a->RefreshDatabase}\";"));
        assert!(names("<?php $s = \"$a->RefreshDatabase\";"));
        assert!(!names("<?php $RefreshDatabase = 1;"));
        assert!(!names("RefreshDatabase <?php echo 1;"));
        assert!(!names("<?php $x = <<<EOT\n  RefreshDatabase\n  EOT;\n"));
        assert!(names("<?php $x = <<<EOT\n{$a->RefreshDatabase}\nEOT;\n"));
        assert!(!names("<?php $x = <<<'EOT'\n{$a->RefreshDatabase}\nEOT;\n"));
    }
}
