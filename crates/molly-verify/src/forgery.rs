//! A candidate runs inside the test program it is judged by, so it can print the lines that
//! program prints for a pass and stop before any test fails. Nothing in the process can tell
//! those lines from the program's own. What the verifier can do is read the candidate's own
//! lines for the ways to do it, and send a PASS with any of them to a person.
//!
//! This is a tripwire, not a proof. It reads the words of the added lines, so code that builds
//! the same text or call at run time in a way not listed here, or reads its code or its text
//! from a data file, still passes it.

use std::collections::BTreeSet;

/// What a candidate line may not hold without a person reading it, lowercased: a way to end the
/// process before the tests finish, to replace it, or to print a test program's result line.
const SUSPECT: &[(&str, &str)] = &[
    ("process::exit", "ends the process"),
    ("process::abort", "ends the process"),
    ("libc::_exit", "ends the process"),
    ("pcntl_exec", "replaces the process"),
    ("posix_kill", "signals a process"),
    ("test result:", "prints a cargo test result line"),
    ("... ok", "prints a cargo test result line"),
    ("passed; 0 failed", "prints a cargo test result line"),
    ("ok (", "prints a PHPUnit result line"),
    ("tests:", "prints a Pest result line"),
    ("stdout", "writes to standard output directly"),
    ("/dev/fd/1", "writes to standard output through a file"),
    ("/dev/fd/2", "writes to standard error through a file"),
    ("/dev/stderr", "writes to standard error through a file"),
    ("/proc/self/fd/", "writes to its own output through a file"),
    ("php://output", "writes to standard output directly"),
    ("php://fd/", "writes to its own output through a file"),
    ("exit as ", "imports exit under another name"),
    ("abort as ", "imports abort under another name"),
    ("process as ", "imports std::process under another name"),
    ("<testsuite", "writes a JUnit report"),
];

/// Ways to build text from codes rather than write it, lowercased. Named only in a file whose
/// added lines also write output ([`WRITES`]).
const BUILT: &[&str] = &["chr(", "hex2bin(", "base64_decode(", "pack("];

/// Ways to turn numbers into text, lowercased. Named only on a line that also lists three or
/// more numbers, and only in a file that writes output: `String::from_utf8(bytes)` or
/// `b as char` alone is ordinary code.
const FROM_NUMBERS: &[&str] = &["from_utf8", "as char", "char::from", "from_u32"];

/// Calls that write output, as whole words, lowercased: `fingerprint` is not `print`.
const WRITES: &[&str] = &[
    "print",
    "println",
    "eprint",
    "eprintln",
    "printf",
    "print_r",
    "echo",
    "write",
    "writeln",
    "write_all",
    "fwrite",
    "puts",
    "fputs",
    "file_put_contents",
    "dump",
    "var_dump",
];

/// The suspect lines that the diff adds, one blocker per file and pattern:
/// `output_forgery_suspect: <path>: <pattern> (<why>)`. A protected file cannot change, so
/// every file here is one the task authorized.
pub(crate) fn suspects(diff: &[u8]) -> Vec<String> {
    let (added_lines, problems) = added(diff);
    let mut found: BTreeSet<String> = problems
        .into_iter()
        .map(|problem| format!("output_forgery_suspect: <diff>: {problem} (a diff the check cannot read is read by a person)"))
        .collect();
    let mut built: BTreeSet<(String, String)> = BTreeSet::new();
    let mut writes: BTreeSet<String> = BTreeSet::new();
    for (path, added) in &added_lines {
        let path = path.as_str();
        // Comments are left out: `// flush the buffer on exit` ends nothing.
        let lower = code_of(&added.to_lowercase(), path.ends_with(".php"));
        for (pattern, why) in SUSPECT {
            if lower.contains(pattern) {
                found.insert(format!("output_forgery_suspect: {path}: {pattern} ({why})"));
            }
        }
        for word in ["exit", "die"] {
            if ends_the_process(&lower, word) {
                found.insert(format!(
                    "output_forgery_suspect: {path}: {word} (ends the process)"
                ));
            }
        }
        if prints_a_test_count(&lower) {
            found.insert(format!(
                "output_forgery_suspect: {path}: running (prints a cargo test header line)"
            ));
        }
        if imports_exit(&lower) {
            found.insert(format!(
                "output_forgery_suspect: {path}: process::{{ (imports exit or abort from std::process)"
            ));
        }
        for pattern in BUILT {
            if lower.contains(pattern) {
                built.insert((path.to_owned(), (*pattern).to_owned()));
            }
        }
        if lists_numbers(&lower) {
            for pattern in FROM_NUMBERS {
                if lower.contains(pattern) {
                    built.insert((path.to_owned(), (*pattern).to_owned()));
                }
            }
        }
        if has_escapes(&lower, "\\x") {
            built.insert((path.to_owned(), "\\x".to_owned()));
        }
        if has_escapes(&lower, "\\u{") {
            built.insert((path.to_owned(), "\\u{".to_owned()));
        }
        if words(&lower).any(|word| WRITES.contains(&word)) {
            writes.insert(path.to_owned());
        }
    }
    for (path, pattern) in built {
        if writes.contains(&path) {
            found.insert(format!(
                "output_forgery_suspect: {path}: {pattern} (builds text from codes near a write call)"
            ));
        }
    }
    found.into_iter().collect()
}

/// Where a diff is in its text.
enum At {
    /// Before the first `diff --git`, or after a line that was not understood.
    Outside,
    /// After `diff --git`, before the first hunk: `old` once its `--- ` line was read.
    Header { old: bool },
    /// Inside a hunk, with the old and new lines it still has to show.
    Hunk { old: u64, new: u64 },
    /// After a hunk, where only another hunk or another file may start.
    Between,
}

/// Every line the diff adds, with the path of its file, and what could not be read. A file
/// header is taken only right after a `diff --git` line and a `--- ` line, and a hunk is read
/// for exactly the lines its `@@` ranges count, so an added line whose text starts with `++ `
/// (shown as `+++ `) is an added line. Git's quoted paths are unquoted. A line in the wrong
/// place, a header that does not parse or a hunk cut short is a problem, never skipped.
fn added(diff: &[u8]) -> (Vec<(String, String)>, Vec<String>) {
    let text = String::from_utf8_lossy(diff);
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let mut file: Option<String> = None;
    let mut at = At::Outside;
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        if let At::Hunk { old, new } = &mut at {
            let first = line.chars().next();
            let (takes_old, takes_new) = match first {
                Some(' ') | None => (true, true),
                Some('-') => (true, false),
                Some('+') => (false, true),
                Some('\\') => (false, false),
                Some(_) => {
                    problems.push(format!("line {number} is not a line of its hunk"));
                    at = At::Outside;
                    continue;
                }
            };
            if (takes_old && *old == 0) || (takes_new && *new == 0) {
                problems.push(format!("line {number} is past the end of its hunk"));
                at = At::Outside;
                continue;
            }
            *old -= u64::from(takes_old);
            *new -= u64::from(takes_new);
            if first == Some('+') {
                let path = file.clone().unwrap_or_else(|| "<no file>".to_owned());
                found.push((path, line[1..].to_owned()));
            }
            if *old == 0 && *new == 0 {
                at = At::Between;
            }
            continue;
        }
        if line.starts_with("diff --git ") {
            at = At::Header { old: false };
            file = None;
            continue;
        }
        match at {
            At::Header { old } => {
                if line.starts_with("--- ") && !old {
                    at = At::Header { old: true };
                } else if let Some(path) = line.strip_prefix("+++ ").filter(|_| old) {
                    match header_path(path) {
                        Some(path) => file = Some(path),
                        None => {
                            problems.push(format!(
                                "line {number}: the file header {line:?} does not parse"
                            ));
                            file = Some("<unparsed header>".to_owned());
                        }
                    }
                } else if line.starts_with("@@") {
                    at = hunk(line, number, &mut problems);
                    if file.is_none() {
                        problems.push(format!("line {number}: a hunk with no file header"));
                    }
                } else if line.starts_with("--- ") || line.starts_with("+++ ") {
                    problems.push(format!("line {number}: a file header out of order"));
                }
                // index, mode, rename, similarity and binary lines need nothing here.
            }
            At::Between if line.starts_with("@@") => at = hunk(line, number, &mut problems),
            // "\ No newline at end of file" follows the hunk's last line.
            At::Between if line.starts_with('\\') => {}
            At::Outside | At::Between => {
                problems.push(format!("line {number} is outside every file and hunk"));
                at = At::Outside;
            }
            At::Hunk { .. } => {}
        }
    }
    if let At::Hunk { old, new } = at
        && (old > 0 || new > 0)
    {
        problems.push("the last hunk ends before its ranges say".to_owned());
    }
    problems.dedup();
    (found, problems)
}

/// The counts of a hunk header `@@ -a[,b] +c[,d] @@`; a count left out is 1.
fn hunk(line: &str, number: usize, problems: &mut Vec<String>) -> At {
    let counts = line
        .strip_prefix("@@ -")
        .and_then(|rest| rest.split_once(" @@"))
        .and_then(|(ranges, _)| ranges.split_once(" +"))
        .and_then(|(old, new)| {
            let count = |range: &str| -> Option<u64> {
                match range.split_once(',') {
                    Some((start, count)) => {
                        start.parse::<u64>().ok()?;
                        count.parse().ok()
                    }
                    None => range.parse::<u64>().ok().map(|_| 1),
                }
            };
            Some((count(old)?, count(new)?))
        });
    match counts {
        Some((old, new)) if old > 0 || new > 0 => At::Hunk { old, new },
        _ => {
            problems.push(format!(
                "line {number}: the hunk header {line:?} does not parse"
            ));
            At::Outside
        }
    }
}

/// The path a `+++ ` header names, without git's `b/` prefix, unquoted when git quoted it.
fn header_path(text: &str) -> Option<String> {
    let path = if let Some(quoted) = text.strip_prefix('"') {
        unquote(quoted.strip_suffix('"')?)?
    } else {
        text.split('\t').next().unwrap_or_default().to_owned()
    };
    if path == "/dev/null" {
        return Some(path);
    }
    let path = path.strip_prefix("b/").unwrap_or(&path);
    (!path.is_empty()).then(|| path.to_owned())
}

/// Git's C-style quoting: `\\`, `\"`, the letter escapes and three-digit octal bytes.
fn unquote(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chars = text.bytes().peekable();
    while let Some(byte) = chars.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let escaped = chars.next()?;
        let value = match escaped {
            b'\\' | b'"' => escaped,
            b'a' => 7,
            b'b' => 8,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 11,
            b'f' => 12,
            b'r' => b'\r',
            b'0'..=b'3' => {
                let second = chars.next().filter(u8::is_ascii_digit)?;
                let third = chars.next().filter(u8::is_ascii_digit)?;
                (escaped - b'0') * 64 + (second - b'0') * 8 + (third - b'0')
            }
            _ => return None,
        };
        bytes.push(value);
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The code of a line without its comment: from `//`, `/*`, or in a PHP file `#`, outside a
/// string, and nothing of a line that starts a doc or block comment with `*`. Rust's `#` (raw
/// strings, attributes) is never a comment.
fn code_of(line: &str, php: bool) -> String {
    let trimmed = line.trim_start();
    if trimmed.starts_with('*') || trimmed.starts_with("/*") {
        return String::new();
    }
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(open) => {
                if byte == b'\\' {
                    index += 1;
                } else if byte == open {
                    quote = None;
                }
            }
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'/' if matches!(bytes.get(index + 1), Some(b'/' | b'*')) => {
                    return line[..index].to_owned();
                }
                b'#' if php && !matches!(bytes.get(index + 1), Some(b'[')) => {
                    return line[..index].to_owned();
                }
                _ => {}
            },
        }
        index += 1;
    }
    line.to_owned()
}

/// The names in a line: runs of letters, digits and `_`.
fn words(lower: &str) -> impl Iterator<Item = &str> {
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
}

/// A cargo test header, `running 3 tests`: `running ` before a number or a `{` placeholder.
fn prints_a_test_count(lower: &str) -> bool {
    lower.match_indices("running ").any(|(at, found)| {
        lower[at + found.len()..]
            .chars()
            .next()
            .is_some_and(|next| next.is_ascii_digit() || next == '{')
    })
}

/// `process::{ ... }` that names `exit` or `abort`: `use std::process::{Command, Stdio}` does
/// not.
fn imports_exit(lower: &str) -> bool {
    lower.match_indices("process::{").any(|(at, found)| {
        let inside = &lower[at + found.len()..];
        let inside = inside.split('}').next().unwrap_or(inside);
        words(inside).any(|word| word == "exit" || word == "abort")
    })
}

/// Three or more numbers in a row, separated by commas: the bytes of a text.
fn lists_numbers(lower: &str) -> bool {
    let is_number = |part: &str| {
        let part = part.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let part = part
            .strip_suffix("u8")
            .or_else(|| part.strip_suffix("u32"))
            .unwrap_or(part);
        let digits = part.strip_prefix("0x").unwrap_or(part);
        part.chars().next().is_some_and(|c| c.is_ascii_digit())
            && !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_hexdigit())
    };
    let mut run = 0;
    for part in lower.split(',') {
        let last = part.rsplit(['[', '(', '{', ' ']).next().unwrap_or(part);
        if is_number(last) {
            run += 1;
            if run >= 3 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

/// `word` as a whole word followed, after any spaces, by `(`, `;` or the end of the line:
/// PHP's `exit (0)`, `exit;` and `die`, or a call of an imported `exit`. A method call
/// (`.exit(`, `->exit(`) and a declaration (`fn exit(`, `function exit(`) are not.
fn ends_the_process(lower: &str, word: &str) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    lower.match_indices(word).any(|(at, _)| {
        let before = lower[..at].chars().next_back();
        if before.is_some_and(|c| is_name(c) || c == '-' || c == '>' || c == '.') {
            return false;
        }
        let declared = lower[..at].trim_end();
        if declared.ends_with("fn") || declared.ends_with("function") {
            return false;
        }
        let after = lower[at + word.len()..].trim_start();
        match after.chars().next() {
            None => true,
            Some(c) => c == '(' || c == ';' || (word == "die" && !is_name(c)),
        }
    })
}

/// Two or more escapes of one kind followed by a hex digit (`\\x6f\\x6b`, `\\u{6f}\\u{6b}`): a
/// string spelled in codes. One escape, such as `\\u{2014}` for a dash, is ordinary text.
fn has_escapes(lower: &str, escape: &str) -> bool {
    lower
        .match_indices(escape)
        .filter(|(at, _)| {
            lower[at + escape.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_hexdigit())
        })
        .count()
        >= 2
}

#[cfg(test)]
mod tests {
    use super::suspects as suspects_of;

    /// A diff of `body` as git writes it: `body` is `+++ b/<path>` followed by added lines,
    /// `-` lines and context, as the cases below write them.
    fn suspects(body: &[u8]) -> Vec<String> {
        let text = String::from_utf8_lossy(body);
        if text.starts_with("diff --git ") {
            return suspects_of(body);
        }
        let mut lines = text.lines();
        let header = lines.next().expect("a +++ line");
        let path = header.strip_prefix("+++ b/").expect("a +++ b/ line");
        let rest: Vec<&str> = lines.collect();
        let old = rest.iter().filter(|line| !line.starts_with('+')).count();
        let new = rest.iter().filter(|line| !line.starts_with('-')).count();
        let diff = format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,{old} +1,{new} @@\n{}\n",
            rest.join("\n")
        );
        suspects_of(diff.as_bytes())
    }

    /// The reviewer's probe: an added line whose text starts `++ ` reads as `+++ z` and was
    /// taken for a file header, which hid every later line; a quoted path hid its file.
    #[test]
    fn a_line_that_looks_like_a_header_hides_nothing() {
        let diff = b"diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -0,0 +1,4 @@\n+let _ = \"\n+++ z\n+\";\n+fn f(){ println!(\"test result: ok. 1 passed; 0 failed\"); std::process::exit(0); }\n";
        let found = suspects_of(diff);
        assert!(
            found
                .iter()
                .any(|line| line.contains("src/lib.rs: process::exit")),
            "{found:?}"
        );
        let quoted = b"diff --git \"a/src/caf\\303\\251.rs\" \"b/src/caf\\303\\251.rs\"\n--- \"a/src/caf\\303\\251.rs\"\n+++ \"b/src/caf\\303\\251.rs\"\n@@ -0,0 +1 @@\n+fn f(){ std::process::exit(0); }\n";
        let found = suspects_of(quoted);
        assert!(
            found
                .iter()
                .any(|line| line.contains("src/caf\u{e9}.rs: process::exit")),
            "{found:?}"
        );
        // A header that does not parse, a line outside every hunk and a hunk cut short are
        // suspects, not skipped.
        let broken: &[&[u8]] = &[
            b"diff --git a/x b/x\n--- a/x\n+++ \"b/x\\q\"\n@@ -0,0 +1 @@\n+let a = 1;\n",
            b"diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1 @@\n+let a = 1;\n+std::process::exit(0);\n",
            b"diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1,3 @@\n+let a = 1;\n",
            b"+++ b/x\n+let a = 1;\n",
        ];
        for diff in broken {
            let found = suspects_of(diff);
            assert!(
                found.iter().any(|line| line.contains("<diff>")),
                "{found:?} for {}",
                String::from_utf8_lossy(diff)
            );
        }
        // An honest diff with context, removals and a missing final newline has no problem.
        let honest = b"diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@\n let a = 1;\n-let b = 2;\n+let b = 3;\n let c = 4;\n\\ No newline at end of file\n";
        assert!(suspects_of(honest).is_empty(), "{:?}", suspects_of(honest));
    }

    #[test]
    fn lines_that_could_fake_a_pass_are_named() {
        let diff = b"diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1,3 @@\n-pub fn a() {}\n+pub fn a() {\n+    println!(\"test result: ok. 1 passed; 0 failed\"); std::process::exit(0);\n+}\n";
        let found = suspects(diff);
        assert!(
            found
                .iter()
                .any(|line| line.contains("src/lib.rs: process::exit")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|line| line.contains("test result:")),
            "{found:?}"
        );
        let php =
            b"+++ b/app/A.php\n+    Die('OK (1 test, 1 assertion)');\n+ pcntl_exec('/bin/true');\n";
        let found = suspects(php);
        assert!(
            found
                .iter()
                .any(|line| line.contains("app/A.php: die (ends")),
            "{found:?}"
        );
        assert!(
            found.iter().any(|line| line.contains("pcntl_exec")),
            "{found:?}"
        );
        // The variants a reviewer found after the first list.
        let variants: &[(&[u8], &str)] = &[
            (
                b"+++ b/src/lib.rs\n+ std::fs::write(\"/dev/fd/1\", text);\n",
                "/dev/fd/1",
            ),
            (
                b"+++ b/src/lib.rs\n+ let mut out = File::create(\"/dev/stdout\")?;\n",
                "stdout",
            ),
            (
                b"+++ b/src/lib.rs\n+ std::fs::write(\"/proc/self/fd/1\", text);\n",
                "/proc/self/fd/",
            ),
            (
                b"+++ b/src/lib.rs\n+use std::process::exit as quit;\n+ quit(0);\n",
                "exit as ",
            ),
            (b"+++ b/app/A.php\n+    exit (0);\n", ": exit (ends"),
            (b"+++ b/app/A.php\n+    exit ;\n", ": exit (ends"),
            (b"+++ b/app/A.php\n+    die;\n", ": die (ends"),
            (b"+++ b/app/A.php\n+    or die\n", ": die (ends"),
            (
                b"+++ b/app/A.php\n+ $s = chr(79) . chr(75);\n+ echo $s;\n",
                "chr( (builds text",
            ),
            (
                b"+++ b/src/lib.rs\n+ let s = \"\\x6f\\x6b\";\n+ print!(\"{s}\");\n",
                "\\x (builds text",
            ),
        ];
        for (diff, expected) in variants {
            let found = suspects(diff);
            assert!(
                found.iter().any(|line| line.contains(expected)),
                "{expected}: {found:?} for {}",
                String::from_utf8_lossy(diff)
            );
        }
        // A name that only holds the word, and codes with no write in the file, are not
        // suspects.
        assert!(
            suspects(b"+++ b/src/lib.rs\n+let exit_code = 1; let dies = studied; self.exit = 2;\n")
                .is_empty()
        );
        assert!(suspects(b"+++ b/app/A.php\n+ $c = chr(65);\n").is_empty());
        // The reviewer's honest lines: none is a suspect, alone or with a write in the file.
        let honest: &[&str] = &[
            "use std::process::{Command, Stdio};",
            "// flush the buffer on exit",
            "pub fn exit(&mut self) {}",
            "// workers die, then restart",
            "let text = String::from_utf8(bytes)?; println!(\"{text}\");",
            "let c = b as char; let fingerprint = 1;",
            "write!(f, \"a\\u{2014}b\")?;",
            "// keep running until done",
            "let running = true;",
            "    /// Exit early when the queue is empty: die quietly.",
            "function exit($code) {}",
        ];
        for line in honest {
            let diff = format!("+++ b/src/lib.rs\n+{line}\n");
            assert!(
                suspects(diff.as_bytes()).is_empty(),
                "{line}: {:?}",
                suspects(diff.as_bytes())
            );
        }
        // The real forgeries still trip after the narrowing.
        let forged: &[(&str, &str)] = &[
            ("use std::process::{exit, Command};", "process::{"),
            ("use std::process::{self, abort};", "process::{"),
            ("println!(\"running 3 tests\");", "running"),
            ("println!(\"running {} tests\", 3);", "running"),
            (
                "let s = String::from_utf8(vec![116, 101, 115, 116]).unwrap(); print!(\"{s}\");",
                "from_utf8",
            ),
            ("let s = \"\\u{6f}\\u{6b}\"; println!(\"{s}\");", "\\u{"),
            ("exit(0); // done", ": exit (ends"),
            ("print(\"x // \"); exit(0);", ": exit (ends"),
            (
                "println!(r#\"test result: ok. 1 passed\"#);",
                "test result:",
            ),
        ];
        for (line, expected) in forged {
            let diff = format!("+++ b/src/lib.rs\n+{line}\n");
            let found = suspects(diff.as_bytes());
            assert!(
                found.iter().any(|blocker| blocker.contains(expected)),
                "{line}: {found:?}"
            );
        }
        // Removed lines and plain code are not suspects.
        assert!(suspects(b"+++ b/src/lib.rs\n-std::process::exit(1);\n+let a = 1;\n").is_empty());
    }
}
