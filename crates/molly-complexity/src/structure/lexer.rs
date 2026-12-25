//! A PHP lexer that produces the tokens `PhpToken::tokenize($source, TOKEN_PARSE)` does for
//! valid source: the same token names, the same text and the same line numbers.
//!
//! It follows `Zend/zend_language_scanner.l` (PHP 8.5): the inline HTML, scripting, double
//! quote, backquote, heredoc, nowdoc, property, variable-name and offset states, with a state
//! stack for `{`, `}`, `{$` and `${`. `short_open_tag` is on, PHP's built-in default.
//!
//! `TOKEN_PARSE` runs PHP's parser, which turns a keyword in an identifier position into
//! `T_STRING` (`Foo::class`, `function list()`, `const LIST = 1`, enum `case Default`, named
//! arguments, trait aliases). [`rewrite_identifiers`] repeats that for those positions. PHP's
//! parser also rejects invalid syntax; this lexer does not parse, so the callers treat
//! unbalanced brackets and statements the walker cannot read as the only syntax errors it
//! can see (see `docs/rust/wave1/decisions/r4.md`).

/// One token kind: a single character, or a named token such as `T_STRING`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Char(u8),
    T(&'static str),
}

impl Kind {
    /// The name `PhpToken::getTokenName()` returns: the character itself, or the `T_` name.
    pub fn name(self) -> String {
        match self {
            Kind::Char(byte) => (byte as char).to_string(),
            Kind::T(name) => name.to_owned(),
        }
    }
}

pub const T_OPEN_TAG: Kind = Kind::T("T_OPEN_TAG");
pub const T_OPEN_TAG_WITH_ECHO: Kind = Kind::T("T_OPEN_TAG_WITH_ECHO");
pub const T_CLOSE_TAG: Kind = Kind::T("T_CLOSE_TAG");
pub const T_INLINE_HTML: Kind = Kind::T("T_INLINE_HTML");
pub const T_WHITESPACE: Kind = Kind::T("T_WHITESPACE");
pub const T_COMMENT: Kind = Kind::T("T_COMMENT");
pub const T_DOC_COMMENT: Kind = Kind::T("T_DOC_COMMENT");
pub const T_VARIABLE: Kind = Kind::T("T_VARIABLE");
pub const T_STRING: Kind = Kind::T("T_STRING");
pub const T_ATTRIBUTE: Kind = Kind::T("T_ATTRIBUTE");
pub const T_CURLY_OPEN: Kind = Kind::T("T_CURLY_OPEN");
pub const T_DOLLAR_OPEN_CURLY_BRACES: Kind = Kind::T("T_DOLLAR_OPEN_CURLY_BRACES");
pub const T_DOUBLE_ARROW: Kind = Kind::T("T_DOUBLE_ARROW");
pub const T_DOUBLE_COLON: Kind = Kind::T("T_DOUBLE_COLON");
pub const T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG: Kind =
    Kind::T("T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG");
pub const T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG: Kind =
    Kind::T("T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG");
pub const T_HALT_COMPILER: Kind = Kind::T("T_HALT_COMPILER");

pub const T_ABSTRACT: Kind = Kind::T("T_ABSTRACT");
pub const T_AS: Kind = Kind::T("T_AS");
pub const T_CASE: Kind = Kind::T("T_CASE");
pub const T_CATCH: Kind = Kind::T("T_CATCH");
pub const T_CLASS: Kind = Kind::T("T_CLASS");
pub const T_CONST: Kind = Kind::T("T_CONST");
pub const T_DECLARE: Kind = Kind::T("T_DECLARE");
pub const T_DEFAULT: Kind = Kind::T("T_DEFAULT");
pub const T_DO: Kind = Kind::T("T_DO");
pub const T_ELSE: Kind = Kind::T("T_ELSE");
pub const T_ELSEIF: Kind = Kind::T("T_ELSEIF");
pub const T_ENDDECLARE: Kind = Kind::T("T_ENDDECLARE");
pub const T_ENDFOR: Kind = Kind::T("T_ENDFOR");
pub const T_ENDFOREACH: Kind = Kind::T("T_ENDFOREACH");
pub const T_ENDIF: Kind = Kind::T("T_ENDIF");
pub const T_ENDSWITCH: Kind = Kind::T("T_ENDSWITCH");
pub const T_ENDWHILE: Kind = Kind::T("T_ENDWHILE");
pub const T_ENUM: Kind = Kind::T("T_ENUM");
pub const T_FINAL: Kind = Kind::T("T_FINAL");
pub const T_FINALLY: Kind = Kind::T("T_FINALLY");
pub const T_FN: Kind = Kind::T("T_FN");
pub const T_FOR: Kind = Kind::T("T_FOR");
pub const T_FOREACH: Kind = Kind::T("T_FOREACH");
pub const T_FUNCTION: Kind = Kind::T("T_FUNCTION");
pub const T_IF: Kind = Kind::T("T_IF");
pub const T_INSTEADOF: Kind = Kind::T("T_INSTEADOF");
pub const T_INTERFACE: Kind = Kind::T("T_INTERFACE");
pub const T_NAMESPACE: Kind = Kind::T("T_NAMESPACE");
pub const T_READONLY: Kind = Kind::T("T_READONLY");
pub const T_SWITCH: Kind = Kind::T("T_SWITCH");
pub const T_TRAIT: Kind = Kind::T("T_TRAIT");
pub const T_TRY: Kind = Kind::T("T_TRY");
pub const T_USE: Kind = Kind::T("T_USE");
pub const T_WHILE: Kind = Kind::T("T_WHILE");

/// Keywords, lower-cased, with the token PHP's lexer gives them.
const KEYWORDS: &[(&str, &str)] = &[
    ("abstract", "T_ABSTRACT"),
    ("and", "T_LOGICAL_AND"),
    ("array", "T_ARRAY"),
    ("as", "T_AS"),
    ("break", "T_BREAK"),
    ("callable", "T_CALLABLE"),
    ("case", "T_CASE"),
    ("catch", "T_CATCH"),
    ("class", "T_CLASS"),
    ("clone", "T_CLONE"),
    ("const", "T_CONST"),
    ("continue", "T_CONTINUE"),
    ("declare", "T_DECLARE"),
    ("default", "T_DEFAULT"),
    ("do", "T_DO"),
    ("echo", "T_ECHO"),
    ("else", "T_ELSE"),
    ("elseif", "T_ELSEIF"),
    ("empty", "T_EMPTY"),
    ("enddeclare", "T_ENDDECLARE"),
    ("endfor", "T_ENDFOR"),
    ("endforeach", "T_ENDFOREACH"),
    ("endif", "T_ENDIF"),
    ("endswitch", "T_ENDSWITCH"),
    ("endwhile", "T_ENDWHILE"),
    ("eval", "T_EVAL"),
    ("exit", "T_EXIT"),
    ("die", "T_EXIT"),
    ("extends", "T_EXTENDS"),
    ("final", "T_FINAL"),
    ("finally", "T_FINALLY"),
    ("fn", "T_FN"),
    ("for", "T_FOR"),
    ("foreach", "T_FOREACH"),
    ("function", "T_FUNCTION"),
    ("global", "T_GLOBAL"),
    ("goto", "T_GOTO"),
    ("if", "T_IF"),
    ("implements", "T_IMPLEMENTS"),
    ("include", "T_INCLUDE"),
    ("include_once", "T_INCLUDE_ONCE"),
    ("instanceof", "T_INSTANCEOF"),
    ("insteadof", "T_INSTEADOF"),
    ("interface", "T_INTERFACE"),
    ("isset", "T_ISSET"),
    ("list", "T_LIST"),
    ("match", "T_MATCH"),
    ("namespace", "T_NAMESPACE"),
    ("new", "T_NEW"),
    ("or", "T_LOGICAL_OR"),
    ("print", "T_PRINT"),
    ("private", "T_PRIVATE"),
    ("protected", "T_PROTECTED"),
    ("public", "T_PUBLIC"),
    ("readonly", "T_READONLY"),
    ("require", "T_REQUIRE"),
    ("require_once", "T_REQUIRE_ONCE"),
    ("return", "T_RETURN"),
    ("static", "T_STATIC"),
    ("switch", "T_SWITCH"),
    ("throw", "T_THROW"),
    ("trait", "T_TRAIT"),
    ("try", "T_TRY"),
    ("unset", "T_UNSET"),
    ("use", "T_USE"),
    ("var", "T_VAR"),
    ("while", "T_WHILE"),
    ("xor", "T_LOGICAL_XOR"),
    ("yield", "T_YIELD"),
    ("__class__", "T_CLASS_C"),
    ("__dir__", "T_DIR"),
    ("__file__", "T_FILE"),
    ("__function__", "T_FUNC_C"),
    ("__line__", "T_LINE"),
    ("__method__", "T_METHOD_C"),
    ("__namespace__", "T_NS_C"),
    ("__trait__", "T_TRAIT_C"),
    ("__property__", "T_PROPERTY_C"),
    ("__halt_compiler", "T_HALT_COMPILER"),
];

/// Multi-character operators, longest first within each leading character.
const OPERATORS: &[(&str, &str)] = &[
    ("<<=", "T_SL_EQUAL"),
    (">>=", "T_SR_EQUAL"),
    ("**=", "T_POW_EQUAL"),
    ("??=", "T_COALESCE_EQUAL"),
    ("===", "T_IS_IDENTICAL"),
    ("!==", "T_IS_NOT_IDENTICAL"),
    ("<=>", "T_SPACESHIP"),
    ("...", "T_ELLIPSIS"),
    ("?->", "T_NULLSAFE_OBJECT_OPERATOR"),
    ("=>", "T_DOUBLE_ARROW"),
    ("++", "T_INC"),
    ("--", "T_DEC"),
    ("==", "T_IS_EQUAL"),
    ("!=", "T_IS_NOT_EQUAL"),
    ("<>", "T_IS_NOT_EQUAL"),
    ("<=", "T_IS_SMALLER_OR_EQUAL"),
    (">=", "T_IS_GREATER_OR_EQUAL"),
    ("+=", "T_PLUS_EQUAL"),
    ("-=", "T_MINUS_EQUAL"),
    ("*=", "T_MUL_EQUAL"),
    ("**", "T_POW"),
    ("/=", "T_DIV_EQUAL"),
    (".=", "T_CONCAT_EQUAL"),
    ("%=", "T_MOD_EQUAL"),
    ("&=", "T_AND_EQUAL"),
    ("|=", "T_OR_EQUAL"),
    ("^=", "T_XOR_EQUAL"),
    ("||", "T_BOOLEAN_OR"),
    ("&&", "T_BOOLEAN_AND"),
    ("??", "T_COALESCE"),
    ("<<", "T_SL"),
    (">>", "T_SR"),
    ("|>", "T_PIPE"),
    ("->", "T_OBJECT_OPERATOR"),
    ("::", "T_DOUBLE_COLON"),
];

const CASTS: &[(&str, &str)] = &[
    ("int", "T_INT_CAST"),
    ("integer", "T_INT_CAST"),
    ("bool", "T_BOOL_CAST"),
    ("boolean", "T_BOOL_CAST"),
    ("float", "T_DOUBLE_CAST"),
    ("double", "T_DOUBLE_CAST"),
    ("real", "T_DOUBLE_CAST"),
    ("string", "T_STRING_CAST"),
    ("binary", "T_STRING_CAST"),
    ("array", "T_ARRAY_CAST"),
    ("object", "T_OBJECT_CAST"),
    ("unset", "T_UNSET_CAST"),
    ("void", "T_VOID_CAST"),
];

/// One token: its kind, its byte range in the source and the line it starts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub line: usize,
}

impl Token {
    pub fn text<'a>(&self, source: &'a [u8]) -> &'a [u8] {
        &source[self.start..self.end]
    }

    /// `PhpToken::isIgnorable()`.
    pub fn is_ignorable(&self) -> bool {
        matches!(
            self.kind,
            T_WHITESPACE | T_COMMENT | T_DOC_COMMENT | T_OPEN_TAG
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Initial,
    Scripting,
    LookingForProperty,
    DoubleQuotes,
    Backquote,
    Heredoc(Vec<u8>),
    Nowdoc(Vec<u8>),
    EndHeredoc(Vec<u8>),
    LookingForVarname,
    VarOffset,
}

fn is_label_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn is_label_char(byte: u8) -> bool {
    is_label_start(byte) || byte.is_ascii_digit()
}

fn starts_with_ci(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len() && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn keyword(word: &[u8]) -> Option<&'static str> {
    KEYWORDS
        .iter()
        .find(|(name, _)| name.as_bytes().eq_ignore_ascii_case(word))
        .map(|(_, kind)| *kind)
}

/// Whether `kind` is a keyword PHP's parser accepts as an identifier (`semi_reserved`).
pub fn is_keyword(kind: Kind) -> bool {
    match kind {
        Kind::T(name) => KEYWORDS.iter().any(|(_, kind)| *kind == name),
        Kind::Char(_) => false,
    }
}

/// Number of line breaks in `text`: `\r\n`, `\r` or `\n`, as PHP counts lines.
pub fn line_breaks(text: &[u8]) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < text.len() {
        match text[index] {
            b'\n' => count += 1,
            b'\r' => {
                count += 1;
                if text.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    count
}

struct Lexer<'a> {
    source: &'a [u8],
    position: usize,
    line: usize,
    state: State,
    stack: Vec<State>,
    tokens: Vec<Token>,
    /// Set after `__halt_compiler`: how many of `(`, `)`, `;` are still to come.
    halt: Option<u8>,
}

/// Every token of `source`, whitespace and comments included.
pub fn tokenize(source: &[u8]) -> Vec<Token> {
    let mut lexer = Lexer {
        source,
        position: 0,
        line: 1,
        state: State::Initial,
        stack: Vec::new(),
        tokens: Vec::new(),
        halt: None,
    };
    lexer.run();
    rewrite_identifiers(&mut lexer.tokens);
    lexer.tokens
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a [u8] {
        &self.source[self.position..]
    }

    fn peek(&self, offset: usize) -> Option<u8> {
        self.source.get(self.position + offset).copied()
    }

    fn emit(&mut self, kind: Kind, length: usize) {
        let start = self.position;
        let end = (start + length).min(self.source.len());
        self.tokens.push(Token {
            kind,
            start,
            end,
            line: self.line,
        });
        self.line += line_breaks(&self.source[start..end]);
        self.position = end;
        // tokenizer.c: after __halt_compiler, three more significant tokens, then the rest is
        // one T_INLINE_HTML.
        if let Some(remaining) = self.halt
            && kind != T_HALT_COMPILER
            && !matches!(kind, T_WHITESPACE | T_COMMENT | T_DOC_COMMENT | T_OPEN_TAG)
        {
            self.halt = Some(remaining.saturating_sub(1));
        }
    }

    fn push_state(&mut self, state: State) {
        let previous = std::mem::replace(&mut self.state, state);
        self.stack.push(previous);
    }

    fn pop_state(&mut self) {
        if let Some(previous) = self.stack.pop() {
            self.state = previous;
        }
    }

    fn run(&mut self) {
        while self.position < self.source.len() {
            if self.halt == Some(0) {
                let length = self.source.len() - self.position;
                self.emit(T_INLINE_HTML, length);
                break;
            }
            match self.state.clone() {
                State::Initial => self.initial(),
                State::Scripting => self.scripting(),
                State::LookingForProperty => self.looking_for_property(),
                State::DoubleQuotes => self.encapsed(Quote::Double),
                State::Backquote => self.encapsed(Quote::Back),
                State::Heredoc(label) => self.encapsed(Quote::Heredoc(label)),
                State::Nowdoc(label) => self.nowdoc(&label),
                State::EndHeredoc(label) => self.end_heredoc(&label),
                State::LookingForVarname => self.looking_for_varname(),
                State::VarOffset => self.var_offset(),
            }
        }
    }

    fn initial(&mut self) {
        let rest = self.rest();
        if rest.starts_with(b"<?=") {
            self.emit(T_OPEN_TAG_WITH_ECHO, 3);
            self.state = State::Scripting;
            return;
        }
        if starts_with_ci(rest, b"<?php") {
            let length = match rest.get(5) {
                None => Some(5),
                Some(b' ' | b'\t' | b'\n') => Some(6),
                Some(b'\r') => Some(if rest.get(6) == Some(&b'\n') { 7 } else { 6 }),
                Some(_) => None,
            };
            if let Some(length) = length {
                self.emit(T_OPEN_TAG, length);
                self.state = State::Scripting;
                return;
            }
        }
        if rest.starts_with(b"<?") {
            self.emit(T_OPEN_TAG, 2);
            self.state = State::Scripting;
            return;
        }
        let mut end = 1;
        while end < rest.len() && !(rest[end] == b'<' && rest.get(end + 1) == Some(&b'?')) {
            end += 1;
        }
        self.emit(T_INLINE_HTML, end);
    }

    /// Length of whitespace and comments at `offset` from the cursor.
    fn skip_whitespace_or_comments(&self, mut offset: usize) -> usize {
        let start = offset;
        loop {
            match self.peek(offset) {
                Some(b' ' | b'\t' | b'\n' | b'\r') => offset += 1,
                Some(b'#') if self.peek(offset + 1) != Some(b'[') => {
                    offset += self.line_comment_length(offset);
                }
                Some(b'/') if self.peek(offset + 1) == Some(b'/') => {
                    offset += self.line_comment_length(offset);
                }
                Some(b'/') if self.peek(offset + 1) == Some(b'*') => {
                    offset += self.block_comment_length(offset);
                }
                _ => return offset - start,
            }
        }
    }

    fn line_comment_length(&self, offset: usize) -> usize {
        let rest = &self.source[self.position + offset..];
        let mut end = 0;
        while end < rest.len() {
            match rest[end] {
                b'\n' | b'\r' => break,
                b'?' if rest.get(end + 1) == Some(&b'>') => break,
                _ => end += 1,
            }
        }
        end
    }

    fn block_comment_length(&self, offset: usize) -> usize {
        let rest = &self.source[self.position + offset..];
        let mut end = 2;
        while end < rest.len() {
            if rest[end] == b'*' && rest.get(end + 1) == Some(&b'/') {
                return end + 2;
            }
            end += 1;
        }
        rest.len()
    }

    fn label_length(&self, offset: usize) -> usize {
        let rest = &self.source[self.position + offset..];
        if rest.first().is_none_or(|byte| !is_label_start(*byte)) {
            return 0;
        }
        rest.iter().take_while(|byte| is_label_char(**byte)).count()
    }

    fn comment(&mut self) -> bool {
        let rest = self.rest();
        if rest.starts_with(b"#[") {
            return false;
        }
        if rest.starts_with(b"#") || rest.starts_with(b"//") {
            let length = self.line_comment_length(0);
            self.emit(T_COMMENT, length);
            return true;
        }
        if rest.starts_with(b"/*") {
            let length = self.block_comment_length(0);
            let doc = rest.starts_with(b"/**")
                && matches!(rest.get(3), Some(b' ' | b'\t' | b'\n' | b'\r'))
                && length > 4;
            self.emit(if doc { T_DOC_COMMENT } else { T_COMMENT }, length);
            return true;
        }
        false
    }

    fn whitespace(&mut self) -> bool {
        let length = self
            .rest()
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
            .count();
        if length == 0 {
            return false;
        }
        self.emit(T_WHITESPACE, length);
        true
    }

    fn scripting(&mut self) {
        if self.whitespace() || self.comment() {
            return;
        }
        let rest = self.rest();
        let byte = rest[0];

        if rest.starts_with(b"?>") {
            let length = match rest.get(2) {
                Some(b'\n') => 3,
                Some(b'\r') if rest.get(3) == Some(&b'\n') => 4,
                Some(b'\r') => 3,
                _ => 2,
            };
            self.emit(T_CLOSE_TAG, length);
            self.state = State::Initial;
            return;
        }
        if rest.starts_with(b"#[") {
            self.emit(T_ATTRIBUTE, 2);
            return;
        }
        if byte == b'$' && rest.get(1).is_some_and(|next| is_label_start(*next)) {
            let length = 1 + self.label_length(1);
            self.emit(T_VARIABLE, length);
            return;
        }
        if (byte == b'b' || byte == b'B') && matches!(rest.get(1), Some(b'\'' | b'"')) {
            if rest[1] == b'\'' {
                self.single_quoted(1);
            } else {
                self.double_quoted(1);
            }
            return;
        }
        if (byte == b'b' || byte == b'B') && rest[1..].starts_with(b"<<<") && self.heredoc_start(1)
        {
            return;
        }
        if is_label_start(byte) {
            self.label();
            return;
        }
        if byte.is_ascii_digit() || (byte == b'.' && rest.get(1).is_some_and(u8::is_ascii_digit)) {
            let (length, kind) = number(rest);
            self.emit(kind, length);
            return;
        }
        match byte {
            b'\'' => return self.single_quoted(0),
            b'"' => return self.double_quoted(0),
            b'`' => {
                self.emit(Kind::Char(b'`'), 1);
                self.state = State::Backquote;
                return;
            }
            b'<' if rest.starts_with(b"<<<") && self.heredoc_start(0) => return,
            b'(' => {
                if let Some((length, kind)) = cast(rest) {
                    self.emit(Kind::T(kind), length);
                } else {
                    self.emit(Kind::Char(b'('), 1);
                }
                return;
            }
            b'{' => {
                self.emit(Kind::Char(b'{'), 1);
                self.push_state(State::Scripting);
                return;
            }
            b'}' => {
                self.emit(Kind::Char(b'}'), 1);
                self.pop_state();
                return;
            }
            b'\\' => {
                if rest.get(1).is_some_and(|next| is_label_start(*next)) {
                    let length = 1 + self.qualified_length(1);
                    self.emit(Kind::T("T_NAME_FULLY_QUALIFIED"), length);
                } else {
                    self.emit(Kind::T("T_NS_SEPARATOR"), 1);
                }
                return;
            }
            _ => {}
        }
        if byte == b'&' && !rest.starts_with(b"&&") && !rest.starts_with(b"&=") {
            let after = 1 + self.skip_whitespace_or_comments(1);
            let followed = self.peek(after) == Some(b'$')
                || self.source[self.position + after..].starts_with(b"...");
            self.emit(
                if followed {
                    T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG
                } else {
                    T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG
                },
                1,
            );
            return;
        }
        for (text, kind) in OPERATORS {
            if rest.starts_with(text.as_bytes()) {
                self.emit(Kind::T(kind), text.len());
                if *kind == "T_OBJECT_OPERATOR" || *kind == "T_NULLSAFE_OBJECT_OPERATOR" {
                    self.push_state(State::LookingForProperty);
                }
                return;
            }
        }
        // Any other byte is a single-character token (T_BAD_CHARACTER is not modelled).
        self.emit(Kind::Char(byte), 1);
    }

    /// Length of `Label(\Label)*` at `offset`.
    fn qualified_length(&self, offset: usize) -> usize {
        let mut length = self.label_length(offset);
        while self.peek(offset + length) == Some(b'\\') {
            let next = self.label_length(offset + length + 1);
            if next == 0 {
                break;
            }
            length += 1 + next;
        }
        length
    }

    fn label(&mut self) {
        let word_length = self.label_length(0);
        let qualified = self.qualified_length(0);
        let rest = self.rest();
        let word = &rest[..word_length];
        if qualified > word_length {
            let kind = if word.eq_ignore_ascii_case(b"namespace") {
                "T_NAME_RELATIVE"
            } else {
                "T_NAME_QUALIFIED"
            };
            self.emit(Kind::T(kind), qualified);
            return;
        }
        let lower = word.to_ascii_lowercase();
        match lower.as_slice() {
            b"yield" => {
                let gap = rest[5..]
                    .iter()
                    .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
                    .count();
                if gap > 0
                    && starts_with_ci(&rest[5 + gap..], b"from")
                    && rest.get(9 + gap).is_none_or(|byte| !is_label_char(*byte))
                {
                    self.emit(Kind::T("T_YIELD_FROM"), 9 + gap);
                    return;
                }
            }
            b"enum" => {
                let gap = self.skip_whitespace_or_comments(4);
                let after = &rest[4 + gap..];
                let is_enum = gap > 0
                    && after.first().is_some_and(|byte| is_label_start(*byte))
                    && !starts_with_ci(after, b"extends")
                    && !starts_with_ci(after, b"implements");
                self.emit(if is_enum { T_ENUM } else { T_STRING }, 4);
                return;
            }
            b"public" | b"protected" | b"private"
                if starts_with_ci(&rest[word_length..], b"(set)") =>
            {
                let kind = match lower.as_slice() {
                    b"public" => "T_PUBLIC_SET",
                    b"protected" => "T_PROTECTED_SET",
                    _ => "T_PRIVATE_SET",
                };
                self.emit(Kind::T(kind), word_length + 5);
                return;
            }
            _ => {}
        }
        match keyword(word) {
            Some(kind) => {
                if kind == "T_HALT_COMPILER" {
                    self.halt = Some(3);
                }
                self.emit(Kind::T(kind), word_length);
            }
            None => self.emit(T_STRING, word_length),
        }
    }

    fn single_quoted(&mut self, prefix: usize) {
        let rest = self.rest();
        let mut end = prefix + 1;
        while end < rest.len() {
            match rest[end] {
                b'\\' => end += 2,
                b'\'' => {
                    end += 1;
                    break;
                }
                _ => end += 1,
            }
        }
        let end = end.min(rest.len());
        let terminated = end > prefix + 1 && rest[end - 1] == b'\'';
        let kind = if terminated {
            Kind::T("T_CONSTANT_ENCAPSED_STRING")
        } else {
            Kind::T("T_ENCAPSED_AND_WHITESPACE")
        };
        self.emit(kind, end);
    }

    fn double_quoted(&mut self, prefix: usize) {
        let rest = self.rest();
        let mut end = prefix + 1;
        while end < rest.len() {
            match rest[end] {
                b'"' => {
                    self.emit(Kind::T("T_CONSTANT_ENCAPSED_STRING"), end + 1);
                    return;
                }
                b'$' if rest
                    .get(end + 1)
                    .is_some_and(|next| is_label_start(*next) || *next == b'{') =>
                {
                    break;
                }
                b'{' if rest.get(end + 1) == Some(&b'$') => break,
                b'\\' => end += 2,
                _ => end += 1,
            }
        }
        self.emit(Kind::Char(b'"'), prefix + 1);
        self.state = State::DoubleQuotes;
    }

    /// `<<<` at `offset`: a heredoc or nowdoc start, or false when it is `<<` and `<`.
    fn heredoc_start(&mut self, offset: usize) -> bool {
        let rest = &self.rest()[offset..];
        let mut index = 3;
        while matches!(rest.get(index), Some(b' ' | b'\t')) {
            index += 1;
        }
        let quote = match rest.get(index) {
            Some(b'\'') => Some(b'\''),
            Some(b'"') => Some(b'"'),
            _ => None,
        };
        if quote.is_some() {
            index += 1;
        }
        let label_start = index;
        if rest.get(index).is_none_or(|byte| !is_label_start(*byte)) {
            return false;
        }
        while rest.get(index).is_some_and(|byte| is_label_char(*byte)) {
            index += 1;
        }
        let label = rest[label_start..index].to_vec();
        if let Some(quote) = quote {
            if rest.get(index) != Some(&quote) {
                return false;
            }
            index += 1;
        }
        let newline = match rest.get(index) {
            Some(b'\n') => 1,
            Some(b'\r') if rest.get(index + 1) == Some(&b'\n') => 2,
            Some(b'\r') => 1,
            _ => return false,
        };
        let length = offset + index + newline;
        self.emit(Kind::T("T_START_HEREDOC"), length);
        let nowdoc = quote == Some(b'\'');
        self.state = if closing_marker(self.rest(), &label).is_some() {
            State::EndHeredoc(label)
        } else if nowdoc {
            State::Nowdoc(label)
        } else {
            State::Heredoc(label)
        };
        true
    }

    fn end_heredoc(&mut self, label: &[u8]) {
        let length = closing_marker(self.rest(), label).unwrap_or(self.rest().len());
        self.emit(Kind::T("T_END_HEREDOC"), length);
        self.state = State::Scripting;
    }

    fn nowdoc(&mut self, label: &[u8]) {
        let rest = self.rest();
        let mut end = 0;
        while end < rest.len() {
            let byte = rest[end];
            end += 1;
            if byte == b'\n' || byte == b'\r' {
                if byte == b'\r' && rest.get(end) == Some(&b'\n') {
                    end += 1;
                }
                if closing_marker(&rest[end..], label).is_some() {
                    break;
                }
            }
        }
        self.emit(Kind::T("T_ENCAPSED_AND_WHITESPACE"), end);
        self.state = State::EndHeredoc(label.to_vec());
    }

    fn encapsed(&mut self, quote: Quote) {
        let rest = self.rest();
        let byte = rest[0];
        match (&quote, byte) {
            (Quote::Double, b'"') | (Quote::Back, b'`') => {
                self.emit(Kind::Char(byte), 1);
                self.state = State::Scripting;
                return;
            }
            _ => {}
        }
        if byte == b'$' && rest.get(1).is_some_and(|next| is_label_start(*next)) {
            let length = 1 + self.label_length(1);
            let after = &rest[length..];
            self.emit(T_VARIABLE, length);
            if after.starts_with(b"[") {
                self.push_state(State::VarOffset);
            } else if (after.starts_with(b"->") && after.get(2).is_some_and(|b| is_label_start(*b)))
                || (after.starts_with(b"?->") && after.get(3).is_some_and(|b| is_label_start(*b)))
            {
                self.push_state(State::LookingForProperty);
            }
            return;
        }
        if rest.starts_with(b"${") {
            self.emit(T_DOLLAR_OPEN_CURLY_BRACES, 2);
            self.push_state(State::LookingForVarname);
            return;
        }
        if rest.starts_with(b"{$") {
            self.emit(T_CURLY_OPEN, 1);
            self.push_state(State::Scripting);
            return;
        }
        let heredoc = match &quote {
            Quote::Heredoc(label) => Some(label.clone()),
            _ => None,
        };
        let mut end = 0;
        while end < rest.len() {
            let byte = rest[end];
            match byte {
                b'"' if quote == Quote::Double => break,
                b'`' if quote == Quote::Back => break,
                b'$' if rest
                    .get(end + 1)
                    .is_some_and(|next| is_label_start(*next) || *next == b'{') =>
                {
                    break;
                }
                b'{' if rest.get(end + 1) == Some(&b'$') => break,
                b'\\' => {
                    let next = rest.get(end + 1);
                    if heredoc.is_some() && matches!(next, Some(b'\n' | b'\r')) {
                        end += 1;
                    } else {
                        end += 2;
                    }
                }
                b'\n' | b'\r' if heredoc.is_some() => {
                    end += 1;
                    if byte == b'\r' && rest.get(end) == Some(&b'\n') {
                        end += 1;
                    }
                    if let Some(label) = &heredoc
                        && closing_marker(&rest[end.min(rest.len())..], label).is_some()
                    {
                        let end = end.min(rest.len());
                        self.emit(Kind::T("T_ENCAPSED_AND_WHITESPACE"), end);
                        self.state = State::EndHeredoc(label.clone());
                        return;
                    }
                }
                _ => end += 1,
            }
        }
        let end = end.min(rest.len());
        self.emit(Kind::T("T_ENCAPSED_AND_WHITESPACE"), end);
    }

    fn looking_for_property(&mut self) {
        if self.whitespace() || self.comment() {
            return;
        }
        let rest = self.rest();
        if rest.starts_with(b"->") {
            self.emit(Kind::T("T_OBJECT_OPERATOR"), 2);
            return;
        }
        if rest.starts_with(b"?->") {
            self.emit(Kind::T("T_NULLSAFE_OBJECT_OPERATOR"), 3);
            return;
        }
        let length = self.label_length(0);
        self.pop_state();
        if length > 0 {
            self.emit(T_STRING, length);
        }
    }

    fn looking_for_varname(&mut self) {
        let length = self.label_length(0);
        self.pop_state();
        self.push_state(State::Scripting);
        if length > 0 && matches!(self.peek(length), Some(b'[' | b'}')) {
            self.emit(Kind::T("T_STRING_VARNAME"), length);
        }
    }

    fn var_offset(&mut self) {
        let rest = self.rest();
        let byte = rest[0];
        if byte.is_ascii_digit() {
            let length = offset_number_length(rest);
            self.emit(Kind::T("T_NUM_STRING"), length);
            return;
        }
        if byte == b'$' && rest.get(1).is_some_and(|next| is_label_start(*next)) {
            let length = 1 + self.label_length(1);
            self.emit(T_VARIABLE, length);
            return;
        }
        if byte == b']' {
            self.emit(Kind::Char(b']'), 1);
            self.pop_state();
            return;
        }
        if is_label_start(byte) {
            let length = self.label_length(0);
            self.emit(T_STRING, length);
            return;
        }
        if b";:,.|^&+-/*=%!~$<>?@[(){}\"`".contains(&byte) {
            self.emit(Kind::Char(byte), 1);
            return;
        }
        // Whitespace, a quote, `\` or `#` in an offset: PHP reports a syntax error.
        self.pop_state();
        self.emit(Kind::T("T_ENCAPSED_AND_WHITESPACE"), 1);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Quote {
    Double,
    Back,
    Heredoc(Vec<u8>),
}

/// Length of the closing marker at the start of `text`: indentation, the label, and no label
/// character after it.
fn closing_marker(text: &[u8], label: &[u8]) -> Option<usize> {
    let indent = text
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count();
    let rest = &text[indent..];
    if rest.starts_with(label)
        && rest
            .get(label.len())
            .is_none_or(|byte| !is_label_char(*byte))
    {
        Some(indent + label.len())
    } else {
        None
    }
}

fn cast(rest: &[u8]) -> Option<(usize, &'static str)> {
    let mut index = 1;
    while matches!(rest.get(index), Some(b' ' | b'\t')) {
        index += 1;
    }
    let start = index;
    while rest.get(index).is_some_and(u8::is_ascii_alphabetic) {
        index += 1;
    }
    let word = &rest[start..index];
    let kind = CASTS
        .iter()
        .find(|(name, _)| name.as_bytes().eq_ignore_ascii_case(word))?
        .1;
    while matches!(rest.get(index), Some(b' ' | b'\t')) {
        index += 1;
    }
    (rest.get(index) == Some(&b')')).then_some((index + 1, kind))
}

fn digits(rest: &[u8], start: usize, valid: fn(u8) -> bool) -> usize {
    let mut index = start;
    while index < rest.len() {
        if valid(rest[index])
            || (rest[index] == b'_' && rest.get(index + 1).is_some_and(|byte| valid(*byte)))
        {
            index += 1;
        } else {
            break;
        }
    }
    index
}

/// A number literal: its length and `T_LNUMBER` or `T_DNUMBER`.
fn number(rest: &[u8]) -> (usize, Kind) {
    let lnumber = Kind::T("T_LNUMBER");
    let dnumber = Kind::T("T_DNUMBER");
    if rest[0] == b'0' {
        let prefixed: Option<fn(u8) -> bool> = match rest.get(1) {
            Some(b'x' | b'X') => Some(|byte: u8| byte.is_ascii_hexdigit()),
            Some(b'b' | b'B') => Some(|byte: u8| byte == b'0' || byte == b'1'),
            Some(b'o' | b'O') => Some(|byte: u8| (b'0'..=b'7').contains(&byte)),
            _ => None,
        };
        if let Some(valid) = prefixed
            && rest.get(2).is_some_and(|byte| valid(*byte))
        {
            let end = digits(rest, 2, valid);
            return (end, integer_kind(&rest[..end]));
        }
    }
    let decimal = |byte: u8| byte.is_ascii_digit();
    let mut end = digits(rest, 0, decimal);
    let mut float = false;
    if rest.get(end) == Some(&b'.')
        && (end > 0 || rest.get(end + 1).is_some_and(u8::is_ascii_digit))
    {
        float = true;
        end = digits(rest, end + 1, decimal);
    }
    if matches!(rest.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(rest.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        if rest.get(exponent).is_some_and(u8::is_ascii_digit) {
            float = true;
            end = digits(rest, exponent, decimal);
        }
    }
    if float {
        (end, dnumber)
    } else {
        (
            end,
            if integer_kind(&rest[..end]) == lnumber {
                lnumber
            } else {
                dnumber
            },
        )
    }
}

/// `T_LNUMBER` when the literal fits a PHP integer, `T_DNUMBER` when it overflows.
fn integer_kind(text: &[u8]) -> Kind {
    let clean: String = text
        .iter()
        .filter(|byte| **byte != b'_')
        .map(|byte| *byte as char)
        .collect();
    let lower = clean.to_ascii_lowercase();
    let fits = if let Some(hex) = lower.strip_prefix("0x") {
        i64::from_str_radix(hex, 16).is_ok()
    } else if let Some(binary) = lower.strip_prefix("0b") {
        i64::from_str_radix(binary, 2).is_ok()
    } else if let Some(octal) = lower.strip_prefix("0o") {
        i64::from_str_radix(octal, 8).is_ok()
    } else if lower.len() > 1 && lower.starts_with('0') {
        i64::from_str_radix(&lower[1..], 8).is_ok() || lower[1..].bytes().any(|b| b > b'7')
    } else {
        lower.parse::<i64>().is_ok()
    };
    if fits {
        Kind::T("T_LNUMBER")
    } else {
        Kind::T("T_DNUMBER")
    }
}

fn offset_number_length(rest: &[u8]) -> usize {
    if rest[0] == b'0'
        && let Some(b'x' | b'X' | b'b' | b'B' | b'o' | b'O') = rest.get(1)
    {
        return 2 + rest[2..]
            .iter()
            .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
            .count();
    }
    rest.iter()
        .take_while(|byte| byte.is_ascii_digit() || **byte == b'_')
        .count()
}

/// What `TOKEN_PARSE` changes: a keyword the parser reads as an identifier becomes `T_STRING`.
fn rewrite_identifiers(tokens: &mut [Token]) {
    let significant: Vec<usize> = (0..tokens.len())
        .filter(|index| !tokens[*index].is_ignorable())
        .collect();
    let kind_at = |tokens: &[Token], position: Option<usize>| -> Option<Kind> {
        position
            .and_then(|position| significant.get(position))
            .map(|index| tokens[*index].kind)
    };

    for (position, &index) in significant.iter().enumerate() {
        let kind = tokens[index].kind;
        if !is_keyword(kind) {
            continue;
        }
        let previous = kind_at(tokens, position.checked_sub(1));
        let before_previous = kind_at(tokens, position.checked_sub(2));
        let next = kind_at(tokens, Some(position + 1));

        let semicolon = next == Some(Kind::Char(b';'));
        let identifier =
            // Foo::class, Foo::list(), static::DEFAULT
            previous == Some(T_DOUBLE_COLON)
            // function list(), function &print()
            || previous == Some(T_FUNCTION)
            || (previous == Some(T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG)
                && before_previous == Some(T_FUNCTION))
            // const LIST = 1, enum case Default = 1
            || next == Some(Kind::Char(b'='))
            || (previous == Some(T_CASE) && semicolon)
            // named arguments: f(array: 1, default: 2)
            || (matches!(previous, Some(Kind::Char(b'(' | b','))) && next == Some(Kind::Char(b':')))
            // trait adaptations: list as protected; print insteadof B; a as list; a as public list;
            || (matches!(previous, Some(Kind::Char(b'{' | b';')))
                && matches!(next, Some(T_AS | T_INSTEADOF)))
            || (semicolon && previous == Some(T_AS) && !is_modifier(kind))
            || (semicolon && before_previous == Some(T_AS) && previous.is_some_and(is_modifier));
        if identifier {
            tokens[index].kind = T_STRING;
        }
    }
}

fn is_modifier(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::T(
            "T_PUBLIC"
                | "T_PROTECTED"
                | "T_PRIVATE"
                | "T_STATIC"
                | "T_ABSTRACT"
                | "T_FINAL"
                | "T_READONLY"
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(source: &str) -> Vec<(usize, String, String)> {
        tokenize(source.as_bytes())
            .into_iter()
            .filter(|token| token.kind != T_WHITESPACE)
            .map(|token| {
                (
                    token.line,
                    token.kind.name(),
                    String::from_utf8_lossy(token.text(source.as_bytes())).into_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn reads_class_constant_names_as_strings() {
        let tokens = names("<?php A::class; function list() {}");
        assert_eq!(tokens[3], (1, "T_STRING".to_owned(), "class".to_owned()));
        assert_eq!(tokens[6], (1, "T_STRING".to_owned(), "list".to_owned()));
    }

    #[test]
    fn splits_interpolated_strings() {
        let tokens = names("<?php \"a{$b}c\";");
        let kinds: Vec<&str> = tokens.iter().map(|token| token.1.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "T_OPEN_TAG",
                "\"",
                "T_ENCAPSED_AND_WHITESPACE",
                "T_CURLY_OPEN",
                "T_VARIABLE",
                "}",
                "T_ENCAPSED_AND_WHITESPACE",
                "\"",
                ";"
            ]
        );
    }

    #[test]
    fn counts_lines_through_heredocs() {
        let tokens = names("<?php\n$a = <<<EOT\n  x\n  EOT;\n$b;");
        assert_eq!(tokens.last().map(|token| token.0), Some(5));
    }
}
