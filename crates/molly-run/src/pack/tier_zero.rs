//! The tier-zero patch step: a change small enough to apply without a model.
//!
//! The lifecycle page sends "most changes" away before any code is written, and the router
//! (`routing-config.json` `local`, rule `local.tier_zero`) names the smallest change kinds
//! as the ones a local step may take. This module is that step when the change is already
//! written down as exact text replacements: nothing is generated, so nothing is asked of a
//! provider, no tokens are spent and the attempt is recorded with tier `local` and model
//! `tier-zero` (`accounting::tier_zero_usage`).
//!
//! It declines, and the run goes on to a model, whenever any of these holds:
//!
//! - an edit names a file that is not authorized, that is protected, or that the patch
//!   stage's profile may not write (`Profile::may_write`);
//! - an edit's `find` text is missing from the file as it stands, or occurs more than once
//!   (a replacement must be unambiguous, so no edit can land somewhere unintended);
//! - the edits change nothing, or more than the limits allow.
//!
//! It never applies half of a patch: the result is every file or none. The caller writes
//! the files and the independent verifier decides, as for any other candidate.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::workflow::{Profile, glob_matches};

/// The file a tier-zero patch is written in, as `edits` of `{path, find, replace}`.
pub const SCHEMA_VERSION: &str = "molly.tier_zero.v1";

/// One exact replacement in one file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiteralEdit {
    pub path: String,
    /// Text that occurs exactly once in the file as it stands when this edit is applied.
    pub find: String,
    pub replace: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EditFile {
    schema_version: String,
    edits: Vec<LiteralEdit>,
}

/// Parse a tier-zero patch file.
///
/// # Errors
///
/// A message naming what is wrong: bad JSON, an unknown key or another `schema_version`.
pub fn parse_edits(text: &str) -> Result<Vec<LiteralEdit>, String> {
    let file: EditFile = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(format!("schema_version must be {SCHEMA_VERSION}"));
    }
    Ok(file.edits)
}

/// How much a tier-zero patch may change. Past either number a model is better placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_edits: usize,
    /// Per edit, the larger of the lines it removes and the lines it adds; summed.
    pub max_changed_lines: usize,
    /// Bytes of `find` plus `replace` over all edits.
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_edits: 8,
            max_changed_lines: 24,
            max_bytes: 16 * 1024,
        }
    }
}

/// The files a tier-zero patch writes, whole, in path order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub files: BTreeMap<String, String>,
    pub edits: usize,
}

/// Why the step did not apply: the run goes on to a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Declined {
    NoEdits,
    TooManyEdits {
        edits: usize,
        max: usize,
    },
    TooManyLines {
        lines: usize,
        max: usize,
    },
    TooManyBytes {
        bytes: usize,
        max: usize,
    },
    NotAuthorized {
        path: String,
    },
    Protected {
        path: String,
    },
    NotWritable {
        path: String,
    },
    Unreadable {
        path: String,
    },
    NotFound {
        path: String,
        edit: usize,
    },
    Ambiguous {
        path: String,
        edit: usize,
        count: usize,
    },
    NoChange,
}

impl Declined {
    /// A short stable code for the journal.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Declined::NoEdits => "no_edits",
            Declined::TooManyEdits { .. } => "too_many_edits",
            Declined::TooManyLines { .. } => "too_many_lines",
            Declined::TooManyBytes { .. } => "too_many_bytes",
            Declined::NotAuthorized { .. } => "not_authorized",
            Declined::Protected { .. } => "protected",
            Declined::NotWritable { .. } => "not_writable",
            Declined::Unreadable { .. } => "unreadable",
            Declined::NotFound { .. } => "not_found",
            Declined::Ambiguous { .. } => "ambiguous",
            Declined::NoChange => "no_change",
        }
    }
}

impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Declined::NoEdits => write!(f, "tier zero: the patch has no edits"),
            Declined::TooManyEdits { edits, max } => {
                write!(f, "tier zero: {edits} edits, at most {max}")
            }
            Declined::TooManyLines { lines, max } => {
                write!(f, "tier zero: {lines} changed lines, at most {max}")
            }
            Declined::TooManyBytes { bytes, max } => {
                write!(f, "tier zero: {bytes} bytes of edits, at most {max}")
            }
            Declined::NotAuthorized { path } => {
                write!(f, "tier zero: {path} is not an authorized file")
            }
            Declined::Protected { path } => write!(f, "tier zero: {path} is protected"),
            Declined::NotWritable { path } => {
                write!(
                    f,
                    "tier zero: the patch stage's profile may not write {path}"
                )
            }
            Declined::Unreadable { path } => write!(f, "tier zero: {path} cannot be read"),
            Declined::NotFound { path, edit } => {
                write!(f, "tier zero: edit {edit} finds nothing in {path}")
            }
            Declined::Ambiguous { path, edit, count } => {
                write!(f, "tier zero: edit {edit} finds {count} places in {path}")
            }
            Declined::NoChange => write!(f, "tier zero: the edits change nothing"),
        }
    }
}

impl std::error::Error for Declined {}

/// Apply `edits`, in order, to the files `read` returns (`None` for a file that cannot be
/// read as text; an authorized file that does not exist yet is `Some("")`, as the model's
/// pack also starts it empty).
///
/// # Errors
///
/// [`Declined`] with the first reason the step does not apply. Nothing is applied then.
pub fn apply(
    edits: &[LiteralEdit],
    profile: &Profile,
    authorized_files: &[String],
    protected: &[String],
    read: impl Fn(&str) -> Option<String>,
    limits: Limits,
) -> Result<Patch, Declined> {
    if edits.is_empty() {
        return Err(Declined::NoEdits);
    }
    if edits.len() > limits.max_edits {
        return Err(Declined::TooManyEdits {
            edits: edits.len(),
            max: limits.max_edits,
        });
    }
    let lines: usize = edits
        .iter()
        .map(|edit| line_count(&edit.find).max(line_count(&edit.replace)))
        .sum();
    if lines > limits.max_changed_lines {
        return Err(Declined::TooManyLines {
            lines,
            max: limits.max_changed_lines,
        });
    }

    let bytes: usize = edits
        .iter()
        .map(|edit| edit.find.len() + edit.replace.len())
        .sum();
    if bytes > limits.max_bytes {
        return Err(Declined::TooManyBytes {
            bytes,
            max: limits.max_bytes,
        });
    }

    // Each file is read once: (the text as read, the text with the edits so far).
    let mut files: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (index, edit) in edits.iter().enumerate() {
        let path = edit.path.as_str();
        if !authorized_files.iter().any(|file| file == path) {
            return Err(Declined::NotAuthorized {
                path: edit.path.clone(),
            });
        }
        if protected.iter().any(|entry| glob_matches(entry, path)) {
            return Err(Declined::Protected {
                path: edit.path.clone(),
            });
        }
        if !profile.may_write(path, authorized_files) {
            return Err(Declined::NotWritable {
                path: edit.path.clone(),
            });
        }
        if !files.contains_key(path) {
            let text = read(path).ok_or_else(|| Declined::Unreadable {
                path: edit.path.clone(),
            })?;
            files.insert(edit.path.clone(), (text.clone(), text));
        }
        let (_, text) = files.get_mut(path).expect("inserted above");
        let count = occurrences(text, &edit.find);
        match count {
            0 => {
                return Err(Declined::NotFound {
                    path: edit.path.clone(),
                    edit: index + 1,
                });
            }
            1 => *text = text.replacen(edit.find.as_str(), &edit.replace, 1),
            count => {
                return Err(Declined::Ambiguous {
                    path: edit.path.clone(),
                    edit: index + 1,
                    count,
                });
            }
        }
    }

    let files: BTreeMap<String, String> = files
        .into_iter()
        .filter(|(_, (before, after))| before != after)
        .map(|(path, (_, after))| (path, after))
        .collect();
    if files.is_empty() {
        return Err(Declined::NoChange);
    }
    Ok(Patch {
        files,
        edits: edits.len(),
    })
}

/// How many places `find` starts in `text`, overlapping ones included (`aa` is in `aaa` twice).
/// Stops counting at two: that is already ambiguous.
pub(crate) fn occurrences(text: &str, find: &str) -> usize {
    if find.is_empty() {
        return 0;
    }
    let mut count = 0;
    let mut from = 0;
    while let Some(at) = text[from..].find(find) {
        count += 1;
        if count == 2 {
            break;
        }
        // One character past the hit, so a start inside it is not skipped.
        from += at + text[from + at..].chars().next().map_or(1, char::len_utf8);
    }
    count
}

fn line_count(text: &str) -> usize {
    text.lines().count().max(usize::from(!text.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|path| (*path).to_owned()).collect()
    }

    fn edit(path: &str, find: &str, replace: &str) -> LiteralEdit {
        LiteralEdit {
            path: path.to_owned(),
            find: find.to_owned(),
            replace: replace.to_owned(),
        }
    }

    fn files(text: &'static str) -> impl Fn(&str) -> Option<String> {
        move |path| match path {
            "a.txt" | "src/b.txt" | "tests/t.txt" | "empty.txt" => Some(if path == "empty.txt" {
                String::new()
            } else {
                text.to_owned()
            }),
            _ => None,
        }
    }

    fn run(edits: &[LiteralEdit]) -> Result<Patch, Declined> {
        apply(
            edits,
            &Profile::legacy_patch(),
            &paths(&["a.txt", "src/b.txt", "tests/t.txt", "empty.txt", "new.txt"]),
            &paths(&["tests/**"]),
            files("one\ntwo\nthree\n"),
            Limits::default(),
        )
    }

    #[test]
    fn a_unique_replacement_is_applied_and_nothing_else_changes() {
        let patch = run(&[edit("a.txt", "two", "2")]).expect("applies");
        assert_eq!(patch.files["a.txt"], "one\n2\nthree\n");
        assert_eq!(patch.files.len(), 1);
        assert_eq!(patch.edits, 1);
    }

    #[test]
    fn edits_apply_in_order_and_may_span_files() {
        let patch = run(&[
            edit("a.txt", "one", "uno"),
            edit("a.txt", "uno\n", "uno\nuno-bis\n"),
            edit("src/b.txt", "three", "tres"),
        ])
        .expect("applies");
        assert_eq!(patch.files["a.txt"], "uno\nuno-bis\ntwo\nthree\n");
        assert_eq!(patch.files["src/b.txt"], "one\ntwo\ntres\n");
    }

    #[test]
    fn a_missing_or_repeated_find_declines() {
        assert_eq!(
            run(&[edit("a.txt", "four", "4")]),
            Err(Declined::NotFound {
                path: "a.txt".into(),
                edit: 1
            })
        );
        assert_eq!(
            run(&[edit("a.txt", "o", "0")]),
            Err(Declined::Ambiguous {
                path: "a.txt".into(),
                edit: 1,
                count: 2
            })
        );
        assert_eq!(
            run(&[edit("a.txt", "", "x")]),
            Err(Declined::NotFound {
                path: "a.txt".into(),
                edit: 1
            })
        );
    }

    #[test]
    fn a_later_failure_applies_nothing() {
        let result = run(&[edit("a.txt", "one", "1"), edit("src/b.txt", "zzz", "z")]);
        assert_eq!(
            result,
            Err(Declined::NotFound {
                path: "src/b.txt".into(),
                edit: 2
            })
        );
    }

    #[test]
    fn scope_and_protection_are_checked_first() {
        assert!(matches!(
            run(&[edit("other.txt", "x", "y")]),
            Err(Declined::NotAuthorized { .. })
        ));
        assert!(matches!(
            run(&[edit("tests/t.txt", "one", "1")]),
            Err(Declined::Protected { .. })
        ));
        let mut profile = Profile::legacy_patch();
        profile.write_paths = vec!["src/**".to_owned()];
        let result = apply(
            &[edit("a.txt", "one", "1")],
            &profile,
            &paths(&["a.txt"]),
            &[],
            files("one"),
            Limits::default(),
        );
        assert!(matches!(result, Err(Declined::NotWritable { .. })));
    }

    #[test]
    fn a_file_that_cannot_be_read_declines_and_a_new_file_is_empty() {
        let result = apply(
            &[edit("a.txt", "x", "y")],
            &Profile::legacy_patch(),
            &paths(&["a.txt"]),
            &[],
            |_| None,
            Limits::default(),
        );
        assert!(matches!(result, Err(Declined::Unreadable { .. })));
        // The pack reads an authorized file that does not exist as "", so there is nothing
        // to find in it: tier zero cannot create a file.
        assert!(matches!(
            run(&[edit("empty.txt", "x", "y")]),
            Err(Declined::NotFound { .. })
        ));
    }

    #[test]
    fn overlapping_matches_are_ambiguous() {
        let read = |_: &str| Some("xaaay".to_owned());
        let result = apply(
            &[edit("a.txt", "aa", "b")],
            &Profile::legacy_patch(),
            &paths(&["a.txt"]),
            &[],
            read,
            Limits::default(),
        );
        assert!(matches!(result, Err(Declined::Ambiguous { count: 2, .. })));
        let multibyte = |_: &str| Some("éééx".to_owned());
        let result = apply(
            &[edit("a.txt", "éé", "b")],
            &Profile::legacy_patch(),
            &paths(&["a.txt"]),
            &[],
            multibyte,
            Limits::default(),
        );
        assert!(matches!(result, Err(Declined::Ambiguous { count: 2, .. })));
    }

    #[test]
    fn each_file_is_read_once_and_the_byte_cap_holds() {
        let reads = std::cell::Cell::new(0);
        let read = |_: &str| {
            reads.set(reads.get() + 1);
            Some("one two".to_owned())
        };
        apply(
            &[edit("a.txt", "one", "1"), edit("a.txt", "two", "2")],
            &Profile::legacy_patch(),
            &paths(&["a.txt"]),
            &[],
            read,
            Limits::default(),
        )
        .expect("applies");
        assert_eq!(reads.get(), 1);
        let big = "x".repeat(20_000);
        assert!(matches!(
            run(&[edit("a.txt", "one", &big)]),
            Err(Declined::TooManyBytes { .. })
        ));
    }

    #[test]
    fn limits_and_no_op_edits_decline() {
        assert_eq!(run(&[]), Err(Declined::NoEdits));
        assert_eq!(run(&[edit("a.txt", "two", "two")]), Err(Declined::NoChange));
        let many: Vec<LiteralEdit> = (0..9).map(|_| edit("a.txt", "one", "1")).collect();
        assert!(matches!(
            run(&many),
            Err(Declined::TooManyEdits { edits: 9, max: 8 })
        ));
        let long = "x\n".repeat(30);
        assert!(matches!(
            run(&[edit("a.txt", "one", &long)]),
            Err(Declined::TooManyLines { lines: 30, max: 24 })
        ));
    }

    #[test]
    fn the_patch_file_has_one_schema_and_no_other_keys() {
        let ok = r#"{"schema_version":"molly.tier_zero.v1","edits":[{"path":"a","find":"b","replace":"c"}]}"#;
        assert_eq!(parse_edits(ok).expect("parses"), [edit("a", "b", "c")]);
        assert!(parse_edits(&ok.replace("v1", "v2")).is_err());
        assert!(parse_edits(&ok.replace("\"edits\"", "\"extra\":1,\"edits\"")).is_err());
        assert!(parse_edits("[]").is_err());
    }

    #[test]
    fn every_decline_has_a_code_and_a_sentence() {
        let all = [
            Declined::NoEdits,
            Declined::TooManyEdits { edits: 2, max: 1 },
            Declined::TooManyLines { lines: 2, max: 1 },
            Declined::TooManyBytes { bytes: 2, max: 1 },
            Declined::NotAuthorized { path: "p".into() },
            Declined::Protected { path: "p".into() },
            Declined::NotWritable { path: "p".into() },
            Declined::Unreadable { path: "p".into() },
            Declined::NotFound {
                path: "p".into(),
                edit: 1,
            },
            Declined::Ambiguous {
                path: "p".into(),
                edit: 1,
                count: 2,
            },
            Declined::NoChange,
        ];
        let codes: std::collections::HashSet<_> = all.iter().map(Declined::code).collect();
        assert_eq!(codes.len(), all.len());
        assert!(
            all.iter()
                .all(|reason| reason.to_string().starts_with("tier zero: "))
        );
    }
}
