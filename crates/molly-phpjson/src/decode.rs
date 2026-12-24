//! `json_decode($text, true, $depth)`.

use crate::array::{Array, Key, Value, key_from_str};
use crate::code::ErrorCode;

/// Why a text did not decode. PHP reports the same cases as `JsonException`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Not valid JSON, or empty.
    Syntax,
    /// Nested deeper than the allowed depth.
    Depth,
    /// An unpaired UTF-16 surrogate in a `\u` escape.
    Utf16,
    /// `depth` was not at least 1.
    BadDepth,
    /// `depth` was 2147483647 (the largest C `int`) or more.
    DepthTooLarge,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            DecodeError::Syntax => "Syntax error",
            DecodeError::Depth => "Maximum stack depth exceeded",
            DecodeError::Utf16 => "Single unpaired high surrogate in Unicode escape",
            DecodeError::BadDepth => "Argument #3 ($depth) must be greater than 0",
            DecodeError::DepthTooLarge => "Argument #3 ($depth) must be less than 2147483647",
        })
    }
}

impl std::error::Error for DecodeError {}

impl DecodeError {
    /// The `json_last_error()` code PHP reports for this error.
    ///
    /// [`DecodeError::Syntax`] maps to [`ErrorCode::Syntax`], but PHP also reports some
    /// text this crate calls a syntax error as [`ErrorCode::CtrlChar`] or
    /// [`ErrorCode::StateMismatch`]. [`decode_error_code`] tells those apart.
    /// [`DecodeError::BadDepth`] and [`DecodeError::DepthTooLarge`] are `ValueError`s in
    /// PHP, which leave `json_last_error()` at [`ErrorCode::None`].
    ///
    /// ```
    /// use molly_phpjson::{DecodeError, ErrorCode, decode};
    ///
    /// let error = decode("[[1]]", 2).unwrap_err();
    /// assert_eq!(error, DecodeError::Depth);
    /// assert_eq!(error.php_error_code(), ErrorCode::Depth);
    /// ```
    #[must_use]
    pub fn php_error_code(&self) -> ErrorCode {
        match self {
            DecodeError::Syntax => ErrorCode::Syntax,
            DecodeError::Depth => ErrorCode::Depth,
            DecodeError::Utf16 => ErrorCode::Utf16,
            DecodeError::BadDepth | DecodeError::DepthTooLarge => ErrorCode::None,
        }
    }
}

/// The `json_decode` arguments other than the text. `json_decode($text, true, $depth, $flags)`
/// with `$associative` always true, so `JSON_OBJECT_AS_ARRAY` is implied.
///
/// `JSON_INVALID_UTF8_IGNORE` and `JSON_INVALID_UTF8_SUBSTITUTE` cannot apply: the text is
/// a `&str`, which is already valid UTF-8. `JSON_THROW_ON_ERROR` is the `Result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeOptions {
    /// The `$depth` argument. Defaults to PHP's 512.
    pub depth: usize,
    /// `JSON_BIGINT_AS_STRING`: an integer literal outside `i64` becomes a
    /// [`Value::Str`] holding the literal, instead of a float.
    pub bigint_as_string: bool,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        DecodeOptions {
            depth: 512,
            bigint_as_string: false,
        }
    }
}

/// Decode `text` the way `json_decode($text, true, $depth)` does.
///
/// Objects become arrays, with numeric string keys turned into integer keys. An integer
/// literal outside `i64` becomes a float. Floats are read with correct rounding.
///
/// # Errors
///
/// [`DecodeError`] for text PHP refuses.
///
/// ```
/// use molly_phpjson::{Value, decode};
///
/// assert!(matches!(decode("[1, 2.5]", 512), Ok(Value::Array(_))));
/// assert_eq!(decode("1.0", 512), Ok(Value::Float(1.0)));
/// assert!(decode("[1,]", 512).is_err());
/// ```
pub fn decode(text: &str, depth: usize) -> Result<Value, DecodeError> {
    decode_with(
        text,
        DecodeOptions {
            depth,
            ..DecodeOptions::default()
        },
    )
}

/// [`decode`] with the other `json_decode` flags.
///
/// ```
/// use molly_phpjson::{DecodeOptions, Value, decode_with};
///
/// let options = DecodeOptions {
///     bigint_as_string: true,
///     ..DecodeOptions::default()
/// };
/// let value = decode_with("12345678901234567890", options).unwrap();
/// assert_eq!(value, Value::Str("12345678901234567890".to_owned()));
/// ```
///
/// # Errors
///
/// [`DecodeError`] for text PHP refuses.
pub fn decode_with(text: &str, options: DecodeOptions) -> Result<Value, DecodeError> {
    parse(text, options).0
}

/// What `json_last_error()` returns after `json_decode($text, true, $depth)`.
///
/// [`DecodeError`] has one `Syntax` variant, because callers act on it the same way. PHP
/// splits it three ways, and this function reports which:
///
/// - [`ErrorCode::CtrlChar`]: a control character where a token must start, inside a
///   string, or an unterminated string.
/// - [`ErrorCode::StateMismatch`]: `]` closing an object or `}` closing an array.
/// - [`ErrorCode::Syntax`]: everything else.
///
/// ```
/// use molly_phpjson::{ErrorCode, decode_error_code};
///
/// assert_eq!(decode_error_code("[1}", 512), ErrorCode::StateMismatch);
/// assert_eq!(decode_error_code("\"a\tb\"", 512), ErrorCode::CtrlChar);
/// assert_eq!(decode_error_code("[1,]", 512), ErrorCode::Syntax);
/// assert_eq!(decode_error_code("[1]", 512), ErrorCode::None);
/// ```
#[must_use]
pub fn decode_error_code(text: &str, depth: usize) -> ErrorCode {
    let options = DecodeOptions {
        depth,
        ..DecodeOptions::default()
    };

    parse(text, options).1
}

fn parse(text: &str, options: DecodeOptions) -> (Result<Value, DecodeError>, ErrorCode) {
    let depth = options.depth;
    // PHP's order: empty input is a syntax error before the depth argument is checked.
    if text.is_empty() {
        return (Err(DecodeError::Syntax), ErrorCode::Syntax);
    }

    if depth == 0 {
        return (Err(DecodeError::BadDepth), ErrorCode::None);
    }

    if depth > 2_147_483_647 {
        return (Err(DecodeError::DepthTooLarge), ErrorCode::None);
    }

    let mut parser = Parser {
        bytes: text.as_bytes(),
        text,
        at: 0,
        max_depth: depth,
        bigint_as_string: options.bigint_as_string,
        syntax_code: ErrorCode::Syntax,
    };

    let result = parser.run();
    let code = match &result {
        Ok(_) => ErrorCode::None,
        Err(DecodeError::Syntax) => parser.syntax_code,
        Err(error) => error.php_error_code(),
    };

    (result, code)
}

/// PHP's JSON parser is generated by bison, whose stack holds 10,000 states by default;
/// going past it is a `Syntax error`. Measured on php84 8.4.23 with depth 2147483647:
/// 4,998 nested arrays, 2,499 nested objects and every mix tried fit a cost of 2 per array
/// and 4 per object, plus 2 more for a container that already holds an earlier element or
/// member (`[1,` costs 4, `{"a":1,"b":` costs 6), with the limit at 9,996. The extra 2 is
/// charged once per container, at its first comma, however many siblings follow.
const PHP_PARSER_STACK: usize = 9_996;
/// Extra cost of an array or object after its first comma.
const AFTER_COMMA_COST: usize = 2;
/// Parser stack cost of one nested array.
const ARRAY_COST: usize = 2;
/// Parser stack cost of one nested object that has a member.
const OBJECT_COST: usize = 4;
/// Parser stack cost of `{}`: like an array, 2. (A `{}` as the first member of an object whose
/// stack is full is still accepted by PHP, which a cost of 4 would refuse.)
const EMPTY_OBJECT_COST: usize = 2;

/// One open array or object while decoding.
enum Frame {
    List(Vec<Value>),
    Object {
        array: Array,
        /// The key of the value being read.
        key: Key,
    },
}

/// What the loop does next.
enum Step {
    /// Read the next value (the top-level value, a list item, or an object member's value).
    ReadValue,
    /// A value just finished: `None` at the end of the input, or the parsed value.
    Finished(Option<Value>),
}

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    at: usize,
    max_depth: usize,
    bigint_as_string: bool,
    /// The PHP code for a [`DecodeError::Syntax`] being returned: PHP's scanner and parser
    /// report control characters and mismatched brackets under their own codes.
    syntax_code: ErrorCode,
}

impl Parser<'_> {
    /// A syntax error at the current byte. PHP's scanner reports a control character
    /// where a token must start (whitespace is already skipped) as `JSON_ERROR_CTRL_CHAR`.
    ///
    /// A `"` starts a string token, which PHP's scanner reads before the parser sees it, so
    /// the string's own error (an unterminated string, a control character or a lone
    /// surrogate) comes first.
    fn unexpected(&mut self) -> DecodeError {
        match self.peek() {
            Some(0..=0x1f) => self.syntax_code = ErrorCode::CtrlChar,
            Some(b'"') => {
                if let Err(error) = self.string() {
                    return error;
                }
            }
            _ => {}
        }

        DecodeError::Syntax
    }

    /// A syntax error at the current byte, where PHP's parser expected a closing bracket:
    /// the wrong kind of closing bracket is `JSON_ERROR_STATE_MISMATCH`.
    fn unexpected_at_close(&mut self) -> DecodeError {
        if matches!(self.peek(), Some(b']' | b'}')) {
            self.syntax_code = ErrorCode::StateMismatch;
            return DecodeError::Syntax;
        }

        self.unexpected()
    }

    fn skip_space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// PHP accepts `true`, `false` and `null` in lower case only.
    fn word(&mut self, word: &str, value: Value) -> Result<Value, DecodeError> {
        let end = self.at + word.len();
        match self.bytes.get(self.at..end) {
            Some(found) if found == word.as_bytes() => {
                self.at = end;
                Ok(value)
            }
            _ => Err(DecodeError::Syntax),
        }
    }

    fn number(&mut self) -> Result<Value, DecodeError> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(DecodeError::Syntax),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(DecodeError::Syntax);
            }
            self.digits();
            is_float = true;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(DecodeError::Syntax);
            }
            self.digits();
            is_float = true;
        }

        let literal = &self.text[start..self.at];
        if !is_float {
            if let Ok(number) = literal.parse::<i64>() {
                return Ok(Value::Int(number));
            }
        }

        if !is_float && self.bigint_as_string {
            return Ok(Value::Str(literal.to_owned()));
        }

        // Rust's float parser rounds correctly, as PHP's `zend_strtod` does.
        literal
            .parse::<f64>()
            .map(Value::Float)
            .map_err(|_| DecodeError::Syntax)
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
    }

    fn string(&mut self) -> Result<String, DecodeError> {
        self.at += 1;
        let mut out = String::new();

        loop {
            let Some(byte) = self.peek() else {
                // PHP's scanner reads the end of an unterminated string as a NUL.
                self.syntax_code = ErrorCode::CtrlChar;
                return Err(DecodeError::Syntax);
            };
            match byte {
                b'"' => {
                    self.at += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.at += 1;
                    let escape = self.peek().ok_or(DecodeError::Syntax)?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode()?),
                        _ => return Err(DecodeError::Syntax),
                    }
                }
                0..=0x1f => {
                    self.syntax_code = ErrorCode::CtrlChar;
                    return Err(DecodeError::Syntax);
                }
                _ => {
                    // Copy one whole UTF-8 character.
                    let rest = &self.text[self.at..];
                    let character = rest.chars().next().ok_or(DecodeError::Syntax)?;
                    out.push(character);
                    self.at += character.len_utf8();
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, DecodeError> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .ok_or(DecodeError::Syntax)?;
        let mut number = 0;
        for byte in digits {
            number = number * 16 + char::from(*byte).to_digit(16).ok_or(DecodeError::Syntax)?;
        }
        self.at += 4;

        Ok(number)
    }

    fn unicode(&mut self) -> Result<char, DecodeError> {
        let first = self.hex4()?;
        match first {
            0xD800..=0xDBFF => {
                if self.bytes.get(self.at..self.at + 2) != Some(b"\\u") {
                    return Err(DecodeError::Utf16);
                }
                self.at += 2;
                // PHP's scanner takes a high surrogate that is not followed by a low
                // one as `JSON_ERROR_UTF16`, whatever comes after it.
                let second = self.hex4().map_err(|_| DecodeError::Utf16)?;
                if !(0xDC00..=0xDFFF).contains(&second) {
                    return Err(DecodeError::Utf16);
                }
                char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00))
                    .ok_or(DecodeError::Utf16)
            }
            0xDC00..=0xDFFF => Err(DecodeError::Utf16),
            other => char::from_u32(other).ok_or(DecodeError::Syntax),
        }
    }

    /// Decode with an explicit stack of open containers, so deep input cannot overflow
    /// the call stack.
    fn run(&mut self) -> Result<Value, DecodeError> {
        let mut frames: Vec<Frame> = Vec::new();
        let mut slots = 0usize;
        // Whether each open container has paid `AFTER_COMMA_COST` yet.
        let mut after_comma: Vec<bool> = Vec::new();
        let mut step = Step::ReadValue;

        loop {
            match step {
                Step::ReadValue => {
                    self.skip_space();
                    match self.peek() {
                        Some(open @ (b'[' | b'{')) => {
                            // PHP counts the arrays: `$depth` nested arrays need a depth of at least `$depth + 1`.
                            if frames.len() + 1 >= self.max_depth {
                                return Err(DecodeError::Depth);
                            }
                            slots += if open == b'[' {
                                ARRAY_COST
                            } else {
                                EMPTY_OBJECT_COST
                            };
                            if slots > PHP_PARSER_STACK {
                                return Err(DecodeError::Syntax);
                            }
                            self.at += 1;
                            self.skip_space();
                            if open == b'[' {
                                if self.peek() == Some(b'}') {
                                    // PHP's parser accepts either bracket here and reports the wrong one.
                                    return Err(self.unexpected_at_close());
                                }
                                if self.peek() == Some(b']') {
                                    self.at += 1;
                                    slots -= ARRAY_COST;
                                    step = Step::Finished(Some(Value::Array(Array::new())));
                                } else {
                                    frames.push(Frame::List(Vec::new()));
                                    after_comma.push(false);
                                }
                            } else if self.peek() == Some(b'}') {
                                self.at += 1;
                                slots -= EMPTY_OBJECT_COST;
                                step = Step::Finished(Some(Value::Array(Array::new())));
                            } else {
                                // An object with a member costs more than an empty one.
                                slots += OBJECT_COST - EMPTY_OBJECT_COST;
                                if slots > PHP_PARSER_STACK {
                                    return Err(DecodeError::Syntax);
                                }
                                let key = self.member_key(true)?;
                                frames.push(Frame::Object {
                                    array: Array::new(),
                                    key,
                                });
                                after_comma.push(false);
                            }
                        }
                        Some(b'"') => step = Step::Finished(Some(Value::Str(self.string()?))),
                        Some(b'-' | b'0'..=b'9') => step = Step::Finished(Some(self.number()?)),
                        Some(b't') => {
                            step = Step::Finished(Some(self.word("true", Value::Bool(true))?));
                        }
                        Some(b'f') => {
                            step = Step::Finished(Some(self.word("false", Value::Bool(false))?));
                        }
                        Some(b'n') => step = Step::Finished(Some(self.word("null", Value::Null)?)),
                        _ => return Err(self.unexpected()),
                    }
                }
                Step::Finished(done) => {
                    let Some(frame) = frames.last_mut() else {
                        let value = done.ok_or(DecodeError::Syntax)?;
                        self.skip_space();
                        return if self.at == self.bytes.len() {
                            Ok(value)
                        } else {
                            Err(self.unexpected())
                        };
                    };
                    let value = done.ok_or(DecodeError::Syntax)?;
                    let close = match frame {
                        Frame::List(items) => {
                            items.push(value);
                            b']'
                        }
                        Frame::Object { array, key } => {
                            array.set(key.clone(), value);
                            b'}'
                        }
                    };
                    self.skip_space();
                    match self.peek() {
                        Some(b',') => {
                            self.at += 1;
                            if let Some(paid) = after_comma.last_mut() {
                                if !*paid {
                                    *paid = true;
                                    slots += AFTER_COMMA_COST;
                                    if slots > PHP_PARSER_STACK {
                                        return Err(DecodeError::Syntax);
                                    }
                                }
                            }
                            if let Some(Frame::Object { key, .. }) = frames.last_mut() {
                                *key = self.member_key(false)?;
                            }
                            step = Step::ReadValue;
                        }
                        Some(found) if found == close => {
                            self.at += 1;
                            let closed = frames.pop().ok_or(DecodeError::Syntax)?;
                            if after_comma.pop() == Some(true) {
                                slots -= AFTER_COMMA_COST;
                            }
                            slots -= if close == b']' {
                                ARRAY_COST
                            } else {
                                OBJECT_COST
                            };
                            step = Step::Finished(Some(Value::Array(match closed {
                                Frame::List(items) => Array::from_list(items),
                                Frame::Object { array, .. } => array,
                            })));
                        }
                        _ => return Err(self.unexpected_at_close()),
                    }
                }
            }
        }
    }

    /// Read `"key" :` of an object member.
    ///
    /// `first` is true right after `{`, where PHP's parser also accepts the closing bracket
    /// (`{]` is a state mismatch, `{"a":1,]` a syntax error).
    fn member_key(&mut self, first: bool) -> Result<Key, DecodeError> {
        self.skip_space();
        if self.peek() != Some(b'"') {
            return Err(if first {
                self.unexpected_at_close()
            } else {
                self.unexpected()
            });
        }
        let key = self.string()?;
        self.skip_space();
        if self.peek() != Some(b':') {
            return Err(self.unexpected());
        }
        self.at += 1;

        Ok(key_from_str(&key))
    }
}
