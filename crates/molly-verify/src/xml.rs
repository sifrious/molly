//! The XML that PHPUnit and Pest write, as far as the verifier needs it. Everything that these
//! two programs do not write is an error.

/// One element of a document.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    /// The element that it is in, as an index into the list of all elements.
    pub parent: Option<usize>,
}

impl Element {
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The elements of a document in their order, or why it cannot be read. `known` are the names
/// that an element can have.
pub(crate) fn elements(document: &[u8], known: &[&str]) -> Result<Vec<Element>, String> {
    let mut text = std::str::from_utf8(document)
        .map_err(|_| "it is not UTF-8".to_owned())?
        .trim_start();
    if text.is_empty() {
        return Err("it is empty".to_owned());
    }
    if text.starts_with("<?xml ") {
        text = match text.find("?>") {
            Some(i) => &text[i + 2..],
            None => return Err("it ends inside of a tag".to_owned()),
        };
    }
    let mut found: Vec<Element> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        check_text(before, !open.is_empty())?;
        let (tag, after_gt) = match after.split_once('>') {
            Some(p) => p,
            None => return Err("it ends inside of a tag".to_owned()),
        };
        rest = after_gt;
        apply_tag(tag, &mut found, &mut open, known)?;
    }
    check_text(rest, !open.is_empty())?;
    if let Some(&idx) = open.last() {
        return Err(format!("it ends inside of <{}>", found[idx].name));
    }
    if found.is_empty() {
        return Err("it has no element".to_owned());
    }
    Ok(found)
}

fn check_text(text: &str, in_element: bool) -> Result<(), String> {
    if in_element {
        decode(text)?;
    } else if text.chars().any(|c| !c.is_whitespace()) {
        return Err("it has something outside of its first element".to_owned());
    }
    Ok(())
}

fn apply_tag(
    tag: &str,
    found: &mut Vec<Element>,
    open: &mut Vec<usize>,
    known: &[&str],
) -> Result<(), String> {
    if let Some(name) = tag.strip_prefix('/') {
        let idx = open.last().copied();
        match idx {
            None => return Err(format!("</{}> closes nothing", name)),
            Some(idx) if found[idx].name == name => {
                open.pop();
            }
            Some(idx) => {
                return Err(format!("</{}> closes <{}>", name, found[idx].name));
            }
        }
        return Ok(());
    }
    let (tag, self_closing) = match tag.strip_suffix('/') {
        Some(stripped) => (stripped, true),
        None => (tag, false),
    };
    if open.is_empty() && !found.is_empty() {
        return Err("it has something outside of its first element".to_owned());
    }
    let idx = found.len();
    found.push(element(tag, open.last().copied(), known)?);
    if !self_closing {
        open.push(idx);
    }
    Ok(())
}

fn element(tag: &str, parent: Option<usize>, known: &[&str]) -> Result<Element, String> {
    let (name, mut rest) = match tag.find(|c: char| c.is_whitespace()) {
        Some(i) => (&tag[..i], &tag[i..]),
        None => (tag, ""),
    };
    if !known.contains(&name) {
        return Err(format!("unknown element <{}>", name));
    }
    let mut attributes: Vec<(String, String)> = Vec::new();
    while !rest.trim_start().is_empty() {
        let (key_part, after_eq) = match rest.split_once("=\"") {
            Some(p) => p,
            None => return Err(format!("the attributes of <{}> cannot be read", name)),
        };
        let key = key_part.trim_start();
        if key.is_empty() || key.contains('"') || key.chars().any(|c| c.is_whitespace()) {
            return Err(format!("the attributes of <{}> cannot be read", name));
        }
        let (value, rest_after) = match after_eq.split_once('"') {
            Some(p) => p,
            None => return Err(format!("the attributes of <{}> cannot be read", name)),
        };
        attributes.push((key.to_owned(), decode(value)?));
        rest = rest_after;
    }
    Ok(Element {
        name: name.to_owned(),
        attributes,
        parent,
    })
}

fn decode(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 1..];
        let semi = match after.find(';') {
            Some(s) => s,
            None => return Err("an entity has no end".to_owned()),
        };
        let entity = &after[..semi];
        rest = &after[semi + 1..];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            s if s.starts_with('#') => {
                let num = &s[1..];
                let (radix, digits) = if let Some(hex) = num.strip_prefix('x') {
                    (16, hex)
                } else {
                    (10, num)
                };
                if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                    return Err(format!("unknown entity &{};", entity));
                }
                match u32::from_str_radix(digits, radix)
                    .ok()
                    .and_then(char::from_u32)
                {
                    Some(c) => out.push(c),
                    None => return Err(format!("unknown entity &{};", entity)),
                }
            }
            _ => return Err(format!("unknown entity &{};", entity)),
        }
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests;
