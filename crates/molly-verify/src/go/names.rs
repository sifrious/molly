//! The names of the tests in the text of a Go file. Go has no macros, so a test that is not in the
//! text is not there.

/// What the last word at the top of the file was.
enum Last {
    Other,
    Func,
}

/// A function with an example, while its body is read.
struct Example {
    name: String,
    /// The first comment of the last group of comments, and the line on which the group ends.
    group: Option<(String, usize)>,
}

/// The names of the functions that `go test` runs: tests, fuzz tests with their seeds, and the
/// examples that say what they print. Benchmarks do not run, and neither does an example whose
/// last comment is not its output.
pub(super) fn test_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut last = Last::Other;
    let mut depth = 0_usize;
    let mut line = 1;
    let mut example: Option<Example> = None;
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        let length = piece(rest, first);
        let (text, after) = rest.split_at(length);
        rest = after;
        let started = line;
        line += text.matches('\n').count();
        if first.is_whitespace() {
            continue;
        }
        if text.starts_with("//") || text.starts_with("/*") {
            if let Some(example) = &mut example {
                match &mut example.group {
                    Some((_, end)) if started <= *end + 1 => *end = line,
                    group => *group = Some((text[2..].to_owned(), line)),
                }
            }
            continue;
        }
        if let Some(Example {
            group: Some((_, end)),
            ..
        }) = &mut example
        {
            // Code after a comment begins a new group.
            *end = 0;
        }
        match first {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                if first == '}' && depth == 0 {
                    if let Some(example) = example.take() {
                        if example.group.is_some_and(|(text, _)| is_output(&text)) {
                            names.push(example.name);
                        }
                    }
                }
            }
            _ => {}
        }
        if depth == 0 && text == "func" {
            last = Last::Func;
            continue;
        }
        if matches!(last, Last::Func) && depth == 0 {
            if is_name(text, "Example") {
                example = Some(Example {
                    name: text.to_owned(),
                    group: None,
                });
            } else if is_name(text, "Fuzz")
                || (is_name(text, "Test") && !(text == "TestMain" && takes_main(rest)))
            {
                names.push(text.to_owned());
            }
        }
        last = Last::Other;
    }
    names
}

/// The length of the piece that `rest` begins with: a comment, a text, a word, or one character.
fn piece(rest: &str, first: char) -> usize {
    let until = |end: &str| {
        rest.get(2..)
            .and_then(|inner| inner.find(end))
            .map_or(rest.len(), |at| at + 2 + end.len())
    };
    if rest.starts_with("//") {
        return rest.find('\n').unwrap_or(rest.len());
    }
    if rest.starts_with("/*") {
        return until("*/");
    }
    match first {
        '`' => rest[1..].find('`').map_or(rest.len(), |at| at + 2),
        '"' | '\'' => {
            let mut escaped = false;
            for (at, letter) in rest.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if letter == '\\' {
                    escaped = true;
                } else if letter == first || letter == '\n' {
                    return at + 1;
                }
            }
            rest.len()
        }
        _ if is_letter(first) => rest.find(|c| !is_letter(c)).unwrap_or(rest.len()),
        _ => first.len_utf8(),
    }
}

fn is_letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether Go takes the function for a test of this kind: nothing or no lower case letter comes
/// after the word.
fn is_name(text: &str, kind: &str) -> bool {
    text.strip_prefix(kind)
        .is_some_and(|rest| !rest.starts_with(char::is_lowercase))
}

/// Whether the parameter in front of the first `)` is a `*testing.M`.
fn takes_main(rest: &str) -> bool {
    rest.split(')')
        .next()
        .is_some_and(|parameter| parameter.trim_end().ends_with('M'))
}

/// Whether a comment begins with `Output:` or `Unordered output:`.
fn is_output(comment: &str) -> bool {
    let text = comment.trim_start().to_ascii_lowercase();
    text.strip_prefix("unordered ")
        .unwrap_or(&text)
        .starts_with("output:")
}
