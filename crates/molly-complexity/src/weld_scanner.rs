//! Port of `src/Complexity/Support/WeldScanner.php`.
//!
//! Exact ports of the talk's C2 grep patterns, applied to raw file contents including comments.
//! grep counts them, so the scanner does too. The facade split is a regex over `use` statements
//! plus Laravel's global alias list, deliberately not a parser, and never alters the grep totals.
//!
//! PHP runs the patterns without `/u`, over bytes. The patterns here are byte patterns with
//! Unicode off (`(?-u)`), so `\b`, `\s` and the `i` flag are ASCII only, as in PHP.

use std::collections::HashSet;

use regex::bytes::Regex;

/// Laravel's global facade aliases, valid without an import.
pub const DEFAULT_FACADE_ALIASES: [&str; 42] = [
    "App",
    "Artisan",
    "Auth",
    "Blade",
    "Broadcast",
    "Bus",
    "Cache",
    "Concurrency",
    "Config",
    "Context",
    "Cookie",
    "Crypt",
    "Date",
    "DB",
    "Event",
    "Exceptions",
    "File",
    "Gate",
    "Hash",
    "Http",
    "Lang",
    "Log",
    "Mail",
    "Notification",
    "Password",
    "Pipeline",
    "Process",
    "Queue",
    "RateLimiter",
    "Redirect",
    "Redis",
    "Request",
    "Response",
    "Route",
    "Schedule",
    "Schema",
    "Session",
    "Storage",
    "URL",
    "Validator",
    "View",
    "Vite",
];

/// One `new ClassName(` match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeldedNew {
    pub line: usize,
    pub matched: String,
}

/// Whether a static call's class is a recognized facade or still a candidate for injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticKind {
    Candidate,
    Facade,
}

impl StaticKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            StaticKind::Candidate => "candidate",
            StaticKind::Facade => "facade",
        }
    }
}

/// One `Class::method(` match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BareStatic {
    pub line: usize,
    pub matched: String,
    pub class: String,
    pub kind: StaticKind,
}

/// Everything one file contributes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeldScan {
    pub welded_new: Vec<WeldedNew>,
    pub bare_static: Vec<BareStatic>,
}

pub struct WeldScanner {
    welded_new: Regex,
    bare_static: Regex,
    facade_use: Regex,
    facade_group: Regex,
    as_separator: Regex,
}

impl WeldScanner {
    /// Compile the patterns.
    ///
    /// # Errors
    ///
    /// A pattern that does not compile, which the tests rule out.
    pub fn new() -> Result<Self, regex::Error> {
        Ok(WeldScanner {
            // grep -o 'new [A-Z][A-Za-z0-9_\\]*\('
            welded_new: Regex::new(r"(?-u)new [A-Z][A-Za-z0-9_\\]*\(")?,
            // grep -o '\b[A-Z][A-Za-z0-9_]*::[a-zA-Z_]+\('
            bare_static: Regex::new(r"(?-u)\b([A-Z][A-Za-z0-9_]*)::[a-zA-Z_]+\(")?,
            facade_use: Regex::new(
                r"(?mi-u)^use\s+([A-Za-z0-9_\\]*\\Facades\\[A-Za-z0-9_]+)(?:\s+as\s+([A-Za-z0-9_]+))?\s*;",
            )?,
            facade_group: Regex::new(r"(?mi-u)^use\s+[A-Za-z0-9_\\]*\\Facades\\\{([^}]*)\}")?,
            as_separator: Regex::new(r"(?i-u)\s+as\s+")?,
        })
    }

    /// Scan one file's contents. `extra_facades` are added to Laravel's aliases.
    #[must_use]
    pub fn scan(&self, contents: &[u8], extra_facades: &[String]) -> WeldScan {
        let aliases = self.facade_aliases(contents, extra_facades);
        let mut scan = WeldScan::default();

        for (index, line) in split_lines(contents).into_iter().enumerate() {
            let line_number = index + 1;

            for found in self.welded_new.find_iter(line) {
                scan.welded_new.push(WeldedNew {
                    line: line_number,
                    matched: ascii(found.as_bytes()),
                });
            }

            for captures in self.bare_static.captures_iter(line) {
                let (Some(whole), Some(class)) = (captures.get(0), captures.get(1)) else {
                    continue;
                };
                let class = ascii(class.as_bytes());

                // The grep exclusion is case sensitive and a no-op given the leading [A-Z],
                // kept so the count equals the printed hand-verify pipeline.
                if matches!(class.as_str(), "self" | "static" | "parent") {
                    continue;
                }

                let kind = if aliases.contains(class.as_str()) {
                    StaticKind::Facade
                } else {
                    StaticKind::Candidate
                };

                scan.bare_static.push(BareStatic {
                    line: line_number,
                    matched: ascii(whole.as_bytes()),
                    class,
                    kind,
                });
            }
        }

        scan
    }

    /// Class basenames that resolve from the container in this file: imported facades (plain,
    /// aliased and group use, any namespace containing `\Facades\`), Laravel's global aliases and
    /// the configured extras.
    fn facade_aliases(&self, contents: &[u8], extra_facades: &[String]) -> HashSet<String> {
        let mut aliases: HashSet<String> = DEFAULT_FACADE_ALIASES
            .iter()
            .map(|alias| (*alias).to_owned())
            .chain(extra_facades.iter().cloned())
            .collect();

        for captures in self.facade_use.captures_iter(contents) {
            let alias = captures.get(2).filter(|alias| !alias.as_bytes().is_empty());
            let chosen = match (alias, captures.get(1)) {
                (Some(alias), _) => alias.as_bytes(),
                (None, Some(path)) => last_segment(path.as_bytes()),
                (None, None) => continue,
            };
            aliases.insert(ascii(chosen));
        }

        for captures in self.facade_group.captures_iter(contents) {
            let Some(group) = captures.get(1) else {
                continue;
            };

            for item in group.as_bytes().split(|byte| *byte == b',') {
                let item = crate::php_text::trim(item);
                let name = match self.as_separator.split(item).last() {
                    Some(last) => crate::php_text::trim(last),
                    None => continue,
                };
                if item.is_empty() {
                    continue;
                }
                let name = last_segment(name);
                if !name.is_empty() {
                    aliases.insert(String::from_utf8_lossy(name).into_owned());
                }
            }
        }

        aliases
    }
}

/// The part after the last backslash, or the whole value when there is none.
fn last_segment(value: &[u8]) -> &[u8] {
    match value.iter().rposition(|byte| *byte == b'\\') {
        Some(position) => value.get(position + 1..).unwrap_or_default(),
        None => value,
    }
}

/// The matched bytes as text. Every pattern here matches ASCII only, so nothing is lost.
fn ascii(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `preg_split('/\r\n|\r|\n/', $contents)`: one more element than there are line breaks.
fn split_lines(contents: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;

    while let Some(byte) = contents.get(index) {
        match byte {
            b'\r' => {
                lines.push(contents.get(start..index).unwrap_or_default());
                index += if contents.get(index + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = index;
            }
            b'\n' => {
                lines.push(contents.get(start..index).unwrap_or_default());
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }
    lines.push(contents.get(start..).unwrap_or_default());

    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(contents: &str) -> WeldScan {
        WeldScanner::new()
            .expect("the patterns compile")
            .scan(contents.as_bytes(), &[])
    }

    #[test]
    fn welded_new_needs_a_capital_and_a_single_space() {
        let found =
            scan("new Foo(1); new \\App\\Foo(); new static(); new $x(); new  Two(); renew Bar(1);");
        let matches: Vec<&str> = found
            .welded_new
            .iter()
            .map(|site| site.matched.as_str())
            .collect();

        assert_eq!(matches, ["new Foo(", "new Bar("]);
    }

    #[test]
    fn static_calls_split_into_facades_and_candidates() {
        let found = scan(
            "<?php\nuse Illuminate\\Support\\Facades\\Http as Client;\nuse Illuminate\\Support\\Facades\\{Mail, Log as Logger};\n\
             Cache::get(); Client::get(); Logger::info(); Mail::to(); Invoice::query(); self::a(); Foo::bar_(",
        );
        let kinds: Vec<(&str, StaticKind)> = found
            .bare_static
            .iter()
            .map(|site| (site.class.as_str(), site.kind))
            .collect();

        assert_eq!(
            kinds,
            [
                ("Cache", StaticKind::Facade),
                ("Client", StaticKind::Facade),
                ("Logger", StaticKind::Facade),
                ("Mail", StaticKind::Facade),
                ("Invoice", StaticKind::Candidate),
                ("Foo", StaticKind::Candidate),
            ]
        );
    }

    #[test]
    fn lines_split_on_crlf_cr_and_lf() {
        let found = scan("a\r\nnew A(\rnew B(\nnew C(");
        let lines: Vec<usize> = found.welded_new.iter().map(|site| site.line).collect();

        assert_eq!(lines, [2, 3, 4]);
    }

    #[test]
    fn bytes_that_are_not_utf8_do_not_stop_the_scan() {
        let found = WeldScanner::new()
            .expect("the patterns compile")
            .scan(b"\xFF\xFE new Foo(\n", &[]);

        assert_eq!(found.welded_new.len(), 1);
    }
}
