//! Splits a Blade file into the parts that hold links: PHP expressions, directives, and tags.

use super::{Token, tokenize_php};

/// A PHP expression from `{{ }}`, a directive, or a bound attribute. Token lines are file lines.
pub(super) type Expression = Vec<Token>;

#[derive(Debug)]
pub(super) struct Directive {
    pub name: String,
    pub arguments: Expression,
    pub line: usize,
}

#[derive(Debug)]
pub(super) struct Attribute {
    pub name: String,
    pub value: String,
    pub line: usize,
}

#[derive(Debug)]
pub(super) struct Tag {
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub line: usize,
}

impl Tag {
    pub(super) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name == name && !a.value.is_empty())
            .map(|a| a.value.as_str())
    }
}

#[derive(Debug, Default)]
pub(super) struct Template {
    pub expressions: Vec<Expression>,
    pub directives: Vec<Directive>,
    pub tags: Vec<Tag>,
}

/// Tokenizes PHP that starts on `line` of the Blade file.
pub(super) fn expression(source: &str, line: usize) -> Expression {
    let mut tokens = tokenize_php(source);
    for token in &mut tokens {
        token.start_line += line - 1;
        token.end_line += line - 1;
    }
    tokens
}

/// Reads the template that follows the first `skipped` bytes, which hold a leading PHP block.
pub(super) fn parse(source: &str, skipped: usize) -> Template {
    let mut template = Template::default();
    let line = 1 + newlines(source.as_bytes(), 0, skipped);
    scan(&source[skipped..], line, &mut template);
    template
}

fn scan(source: &str, first_line: usize, template: &mut Template) {
    let bytes = source.as_bytes();
    let mut line = first_line;
    let mut at = 0usize;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let mut end = at + 1;
        if rest.starts_with(b"{{--") {
            end = find(bytes, at + 4, b"--}}");
        } else if rest.starts_with(b"{!!") {
            end = find(bytes, at + 3, b"!!}");
            push_expression(source, at + 3, end.saturating_sub(3), line, template);
        } else if rest.starts_with(b"{{") {
            end = find(bytes, at + 2, b"}}");
            push_expression(source, at + 2, end.saturating_sub(2), line, template);
        } else if rest.starts_with(b"<?") {
            end = find(bytes, at + 2, b"?>");
            push_expression(source, at, end.saturating_sub(2), line, template);
        } else if rest[0] == b'@' && !(at > 0 && is_name(bytes[at - 1])) {
            end = scan_directive(source, at, line, template);
        } else if rest[0] == b'<' && rest.get(1).is_some_and(u8::is_ascii_alphabetic) {
            end = scan_tag(source, at, line, template);
        }
        line += newlines(bytes, at, end);
        at = end;
    }
}

fn scan_directive(source: &str, at: usize, line: usize, template: &mut Template) -> usize {
    let bytes = source.as_bytes();
    let mut end = at + 1;
    while bytes.get(end).is_some_and(u8::is_ascii_alphanumeric) {
        end += 1;
    }
    let name = &source[at + 1..end];
    if name.is_empty() {
        // `@@name` prints the text `@name`.
        return (at + 1..bytes.len())
            .find(|&idx| bytes[idx] != b'@' && !bytes[idx].is_ascii_alphanumeric())
            .unwrap_or(bytes.len());
    }
    let mut open = end;
    while bytes.get(open).is_some_and(|b| matches!(b, b' ' | b'\t')) {
        open += 1;
    }
    if bytes.get(open) != Some(&b'(') {
        if name == "php" {
            let close = find(bytes, end, b"@endphp");
            push_expression(source, end, close.saturating_sub(7), line, template);
            return close;
        }
        return end;
    }
    let close = matching_parenthesis(bytes, open);
    let Some(arguments) = source.get(open + 1..close) else {
        return end;
    };
    template.directives.push(Directive {
        name: name.to_string(),
        arguments: expression(arguments, line + newlines(bytes, at, open)),
        line,
    });
    (close + 1).min(bytes.len())
}

fn scan_tag(source: &str, at: usize, line: usize, template: &mut Template) -> usize {
    let bytes = source.as_bytes();
    let mut idx = at + 1;
    while bytes.get(idx).is_some_and(|b| is_name(*b) || *b == b':') {
        idx += 1;
    }
    let mut tag = Tag {
        name: source[at + 1..idx].to_string(),
        attributes: Vec::new(),
        line,
    };
    while idx < bytes.len() && bytes[idx] != b'>' {
        let here = line + newlines(bytes, at, idx);
        if bytes[idx..].starts_with(b"{{") {
            let end = find(bytes, idx + 2, b"}}");
            if !bytes[idx..].starts_with(b"{{--") {
                push_expression(source, idx + 2, end.saturating_sub(2), here, template);
            }
            idx = end;
            continue;
        }
        if bytes[idx] == b'@' {
            // `@click="..."` is an Alpine listener; `@class([...])` is a Blade directive.
            let mut end = idx + 1;
            while bytes
                .get(end)
                .is_some_and(|b| is_name(*b) || matches!(b, b':'))
            {
                end += 1;
            }
            if bytes.get(end) != Some(&b'=') {
                idx = scan_directive(source, idx, here, template).max(idx + 1);
                continue;
            }
        }
        if !(is_name(bytes[idx]) || matches!(bytes[idx], b':' | b'@' | b'$')) {
            idx += 1;
            continue;
        }
        let start = idx;
        while bytes
            .get(idx)
            .is_some_and(|b| is_name(*b) || matches!(b, b':' | b'@' | b'$'))
        {
            idx += 1;
        }
        let mut attribute = Attribute {
            name: source[start..idx].to_string(),
            value: String::new(),
            line: here,
        };
        if bytes.get(idx) == Some(&b'=')
            && let Some(quote) = bytes.get(idx + 1).filter(|b| matches!(b, b'"' | b'\''))
        {
            let end = find(bytes, idx + 2, &[*quote]);
            let value = source
                .get(idx + 2..end.saturating_sub(1).max(idx + 2))
                .unwrap_or_default();
            let value_line = line + newlines(bytes, at, idx);
            if attribute.name.starts_with(':') && !attribute.name.starts_with("::") {
                template.expressions.push(expression(value, value_line));
            } else {
                // Text inside a value can hold `{{ }}` but never opens a tag of its own.
                let mut inner = Template::default();
                scan(value, value_line, &mut inner);
                template.expressions.append(&mut inner.expressions);
            }
            attribute.value = value.to_string();
            idx = end;
        }
        tag.attributes.push(attribute);
    }
    template.tags.push(tag);
    (idx + 1).min(bytes.len())
}

fn push_expression(source: &str, start: usize, end: usize, line: usize, template: &mut Template) {
    if let Some(text) = source.get(start..end) {
        template.expressions.push(expression(text, line));
    }
}

fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
}

fn newlines(bytes: &[u8], start: usize, end: usize) -> usize {
    bytes[start..end.min(bytes.len())]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
}

/// Index just past the next `needle`, or the end of the file.
fn find(bytes: &[u8], from: usize, needle: &[u8]) -> usize {
    bytes
        .get(from..)
        .and_then(|rest| rest.windows(needle.len()).position(|w| w == needle))
        .map_or(bytes.len(), |found| from + found + needle.len())
}

fn matching_parenthesis(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut quote = None;
    let mut idx = open;
    while idx < bytes.len() {
        let byte = bytes[idx];
        match quote {
            Some(_) if byte == b'\\' => idx += 1,
            Some(q) if byte == q => quote = None,
            Some(_) => {}
            None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
            None if byte == b'(' => depth += 1,
            None if byte == b')' => {
                depth -= 1;
                if depth == 0 {
                    return idx;
                }
            }
            None => {}
        }
        idx += 1;
    }
    bytes.len()
}
