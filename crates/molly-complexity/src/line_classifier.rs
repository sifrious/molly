//! Port of `src/Complexity/Support/LineClassifier.php`.
//!
//! Classifies lines as blank, comment or code with a per-line state machine. It is
//! a heuristic, not a parser, and keeps the PHP class's semantics exactly:
//!
//! * Lines split on `\r\n`, `\r` or `\n`; one trailing empty line is dropped.
//! * A line is blank when PHP's `trim()` leaves nothing. That trims only space,
//!   tab, `\n`, `\r`, NUL and vertical tab, so a form feed or a non-breaking space
//!   makes a line code. Input is handled as bytes, so invalid UTF-8 is counted too.
//! * A mixed code and comment line counts as code; a blank line inside a block
//!   comment counts as blank; `#` always opens a PHP comment, so attributes count
//!   as comments.
//! * Comment markers inside strings and heredocs are misread, the same documented
//!   blind spot the PHP class has.

type Token = &'static [u8];

/// Blank, comment and code line counts, the array `LineClassifier::count()` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineCounts {
    pub code: u64,
    pub comment: u64,
    pub blank: u64,
}

impl LineCounts {
    /// The JSON PHP's `json_encode()` produces for the same counts, keys in the same order.
    #[must_use]
    pub fn to_json(&self) -> String {
        format!(
            "{{\"code\":{},\"comment\":{},\"blank\":{}}}",
            self.code, self.comment, self.blank
        )
    }
}

struct Rules {
    line: &'static [Token],
    blocks: &'static [(Token, Token)],
}

const PHP_LINE: &[Token] = &[b"//", b"#"];
const SLASH_LINE: &[Token] = &[b"//"];
const SLASH_STAR: (Token, Token) = (b"/*", b"*/");
const BLADE_COMMENT: (Token, Token) = (b"{{--", b"--}}");
const HTML_COMMENT: (Token, Token) = (b"<!--", b"-->");

/// The comment rules for a profile. `json` and unknown profiles have none, so every
/// non-blank line is code.
fn rules(profile: &str) -> Rules {
    match profile {
        "php" => Rules {
            line: PHP_LINE,
            blocks: &[SLASH_STAR],
        },
        "blade.php" => Rules {
            line: PHP_LINE,
            blocks: &[SLASH_STAR, BLADE_COMMENT],
        },
        "js" | "ts" | "jsx" | "tsx" => Rules {
            line: SLASH_LINE,
            blocks: &[SLASH_STAR],
        },
        "vue" => Rules {
            line: SLASH_LINE,
            blocks: &[SLASH_STAR, HTML_COMMENT],
        },
        "css" => Rules {
            line: &[],
            blocks: &[SLASH_STAR],
        },
        _ => Rules {
            line: &[],
            blocks: &[],
        },
    }
}

enum Kind {
    Blank,
    Comment,
    Code,
}

/// Count blank, comment and code lines in `contents` for a file profile such as
/// `php`, `blade.php`, `js` or `vue`.
#[must_use]
pub fn count_lines(contents: &[u8], profile: &str) -> LineCounts {
    let rules = rules(profile);
    let mut lines = split_lines(contents);

    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }

    let mut counts = LineCounts::default();
    let mut open_block_closer: Option<Token> = None;

    for line in lines {
        match classify_line(line, &mut open_block_closer, &rules) {
            Kind::Blank => counts.blank += 1,
            Kind::Comment => counts.comment += 1,
            Kind::Code => counts.code += 1,
        }
    }

    counts
}

/// `preg_split('/\r\n|\r|\n/', $contents)`.
fn split_lines(contents: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;

    while index < contents.len() {
        match contents[index] {
            b'\n' => {
                lines.push(&contents[start..index]);
                index += 1;
                start = index;
            }
            b'\r' => {
                lines.push(&contents[start..index]);
                index += if contents.get(index + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = index;
            }
            _ => index += 1,
        }
    }

    lines.push(&contents[start..]);

    lines
}

fn classify_line(line: &[u8], open_block_closer: &mut Option<Token>, rules: &Rules) -> Kind {
    let mut rest = php_trim(line);

    if rest.is_empty() {
        return Kind::Blank;
    }

    let mut has_code = false;

    loop {
        if let Some(closer) = *open_block_closer {
            let Some(position) = find(rest, closer) else {
                break;
            };

            rest = php_ltrim(&rest[position + closer.len()..]);
            *open_block_closer = None;

            if rest.is_empty() {
                break;
            }

            continue;
        }

        let Some(opener) = earliest_opener(rest, rules) else {
            has_code = true;

            break;
        };

        if opener.offset > 0 {
            has_code = true;
        }

        let Some(closer) = opener.closer else {
            break;
        };

        *open_block_closer = Some(closer);
        rest = &rest[opener.offset + opener.token.len()..];
    }

    if has_code { Kind::Code } else { Kind::Comment }
}

struct Opener {
    offset: usize,
    token: Token,
    closer: Option<Token>,
}

/// The earliest comment opener in `rest`; at equal offsets the longer token wins.
fn earliest_opener(rest: &[u8], rules: &Rules) -> Option<Opener> {
    let mut best = None;

    for &token in rules.line {
        best = better(best, rest, token, None);
    }

    for &(open, close) in rules.blocks {
        best = better(best, rest, open, Some(close));
    }

    best
}

fn better(
    best: Option<Opener>,
    rest: &[u8],
    token: Token,
    closer: Option<Token>,
) -> Option<Opener> {
    let Some(offset) = find(rest, token) else {
        return best;
    };

    match best {
        Some(current)
            if offset > current.offset
                || (offset == current.offset && token.len() <= current.token.len()) =>
        {
            Some(current)
        }
        _ => Some(Opener {
            offset,
            token,
            closer,
        }),
    }
}

/// `strpos()` on bytes.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// The characters PHP's `trim()` removes by default: " \t\n\r\0\x0B".
fn is_php_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0 | 0x0B)
}

fn php_ltrim(value: &[u8]) -> &[u8] {
    let leading = value
        .iter()
        .take_while(|byte| is_php_whitespace(**byte))
        .count();

    &value[leading..]
}

fn php_trim(value: &[u8]) -> &[u8] {
    let value = php_ltrim(value);
    let trailing = value
        .iter()
        .rev()
        .take_while(|byte| is_php_whitespace(**byte))
        .count();

    &value[..value.len() - trailing]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(code: u64, comment: u64, blank: u64) -> LineCounts {
        LineCounts {
            code,
            comment,
            blank,
        }
    }

    #[test]
    fn empty_input_has_no_lines() {
        assert_eq!(count_lines(b"", "php"), counts(0, 0, 0));
    }

    #[test]
    fn mixed_code_and_comment_counts_as_code() {
        assert_eq!(count_lines(b"$a = 1; // set a\n", "php"), counts(1, 0, 0));
    }

    #[test]
    fn blank_line_inside_a_block_comment_is_blank() {
        assert_eq!(count_lines(b"/*\n\n*/\n", "php"), counts(0, 2, 1));
    }

    #[test]
    fn form_feed_is_not_php_whitespace() {
        assert_eq!(count_lines(b"\x0c\n\x0b\n", "php"), counts(1, 0, 1));
    }

    #[test]
    fn unknown_profile_has_no_comments() {
        assert_eq!(count_lines(b"# note\nputs 1\n", "rb"), counts(2, 0, 0));
    }

    #[test]
    fn json_matches_php_json_encode() {
        assert_eq!(
            counts(3, 2, 1).to_json(),
            "{\"code\":3,\"comment\":2,\"blank\":1}"
        );
    }
}
