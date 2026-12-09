//! `json_decode($text, true, $depth)`.

use crate::array::{Array, Value, key_from_str};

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
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            DecodeError::Syntax => "Syntax error",
            DecodeError::Depth => "Maximum stack depth exceeded",
            DecodeError::Utf16 => "Single unpaired high surrogate in Unicode escape",
            DecodeError::BadDepth => "Argument #3 ($depth) must be greater than 0",
        })
    }
}

impl std::error::Error for DecodeError {}

/// Decode `text` the way `json_decode($text, true, $depth)` does.
///
/// Objects become arrays, with numeric string keys turned into integer keys. An integer
/// literal outside `i64` becomes a float. Floats are read with correct rounding.
///
/// # Errors
///
/// [`DecodeError`] for text PHP refuses.
pub fn decode(text: &str, depth: usize) -> Result<Value, DecodeError> {
    if depth == 0 {
        return Err(DecodeError::BadDepth);
    }

    let mut parser = Parser {
        bytes: text.as_bytes(),
        text,
        at: 0,
        max_depth: depth,
    };
    parser.skip_space();
    let value = parser.value(0)?;
    parser.skip_space();

    if parser.at == parser.bytes.len() {
        Ok(value)
    } else {
        Err(DecodeError::Syntax)
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    at: usize,
    max_depth: usize,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn value(&mut self, depth: usize) -> Result<Value, DecodeError> {
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.list(depth),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            _ => Err(DecodeError::Syntax),
        }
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

    fn enter(&self, depth: usize) -> Result<usize, DecodeError> {
        // PHP counts the arrays: `$depth` nested arrays need a depth of at least `$depth + 1`.
        if depth + 1 >= self.max_depth {
            Err(DecodeError::Depth)
        } else {
            Ok(depth + 1)
        }
    }

    fn list(&mut self, depth: usize) -> Result<Value, DecodeError> {
        let inner = self.enter(depth)?;
        self.at += 1;
        let mut items = Vec::new();
        self.skip_space();

        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Value::Array(Array::new()));
        }

        loop {
            self.skip_space();
            items.push(self.value(inner)?);
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Value::Array(Array::from_list(items)));
                }
                _ => return Err(DecodeError::Syntax),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, DecodeError> {
        let inner = self.enter(depth)?;
        self.at += 1;
        let mut array = Array::new();
        self.skip_space();

        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Value::Array(array));
        }

        loop {
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(DecodeError::Syntax);
            }
            let key = self.string()?;
            self.skip_space();
            if self.peek() != Some(b':') {
                return Err(DecodeError::Syntax);
            }
            self.at += 1;
            self.skip_space();
            let value = self.value(inner)?;
            array.set(key_from_str(&key), value);
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Value::Array(array));
                }
                _ => return Err(DecodeError::Syntax),
            }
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
                0..=0x1f => return Err(DecodeError::Syntax),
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
                let second = self.hex4()?;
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
}
