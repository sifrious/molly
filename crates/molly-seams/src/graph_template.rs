//! `PreviewSeamTests::template`: the rules a pack's test template meets before any preview uses it.
//! Only the template check is ported; previews and writes stay in PHP.

use crate::SeamError;
use crate::packs::Pack;

/// `PreviewSeamTests::template`: the pack's test template once it passes the rules every preview applies.
pub fn template(pack: &Pack) -> Result<String, SeamError> {
    let template = pack.contents("templates/feature.pest.stub");
    let invalid = |message: &str| {
        SeamError::new(
            "INSTRUCTION_PACK_INVALID",
            message,
            "templates/feature.pest.stub",
        )
    };
    if template.matches("{{cases}}").count() != 1 {
        return Err(invalid(
            "The template must contain exactly one {{cases}} placeholder.",
        ));
    }
    if !only_tag_whitespace_and_comments(&template.replace("{{cases}}", "")) {
        return Err(invalid(
            "Keep PHP setup in registered handlers. Templates contain the PHP opening tag, comments and {{cases}}.",
        ));
    }
    Ok(template.to_owned())
}

/// True when `token_get_all` yields only `T_OPEN_TAG`, `T_WHITESPACE`, `T_COMMENT` and `T_DOC_COMMENT`.
fn only_tag_whitespace_and_comments(source: &str) -> bool {
    let Some(rest) = source.strip_prefix("<?php") else {
        return source.is_empty();
    };
    let bytes = rest.as_bytes();
    let mut index = 0;
    // `<?php` takes one whitespace character, or `\r\n`, into the same token. Any other next byte
    // would make the tag part of a longer word, which PHP lexes as inline HTML after a bare tag.
    if let Some(first) = bytes.first() {
        if !matches!(first, b' ' | b'\t' | b'\n' | b'\r') {
            return false;
        }
        index = 1;
    }
    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' | b'\n' | b'\r' => index += 1,
            b'#' if bytes.get(index + 1) == Some(&b'[') => return false,
            b'#' => index = line_comment_end(bytes, index),
            b'/' if bytes.get(index + 1) == Some(&b'/') => index = line_comment_end(bytes, index),
            b'/' if bytes.get(index + 1) == Some(&b'*') => match rest[index + 2..].find("*/") {
                Some(end) => index += 2 + end + 2,
                None => return true,
            },
            _ => return false,
        }
        if index == usize::MAX {
            return false;
        }
    }
    true
}

/// The end of a `//` or `#` comment. A `?>` ends it as a close tag, which is not allowed.
fn line_comment_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
        if bytes[index] == b'?' && bytes.get(index + 1) == Some(&b'>') {
            return usize::MAX;
        }
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_allow_only_the_open_tag_whitespace_and_comments() {
        assert!(only_tag_whitespace_and_comments(
            "<?php\n\n// note\n/* a */\n/** b */\n# c\n"
        ));
        assert!(only_tag_whitespace_and_comments("<?php\n"));
        assert!(!only_tag_whitespace_and_comments("\n<?php\n"));
        assert!(!only_tag_whitespace_and_comments("<?php\necho 1;\n"));
        assert!(!only_tag_whitespace_and_comments("<?php\n// done ?>\nhtml"));
        assert!(!only_tag_whitespace_and_comments("<?php\n#[Attr]\n"));
        assert!(!only_tag_whitespace_and_comments("<?phpx\n"));
        assert!(!only_tag_whitespace_and_comments("plain text"));
    }
}
