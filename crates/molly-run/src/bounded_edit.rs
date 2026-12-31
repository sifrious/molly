//! How a task wants its reply: exact find/replace edits (the default), whole files (an explicit
//! opt-out), or the pinned single-file mode. This file also holds the pinned mode's candidate
//! expansion. Verification and writes stay in the regular runner.
use std::{collections::HashSet, path::Path};

use molly_verify::sha256_hex;
use serde::Deserialize;

use crate::{
    Task,
    pack::{PackItem, tier_zero},
    reply::{FileEdit, MAX_FILE_BYTES},
    workflow::Workflow,
    workspace::scope,
};

pub(crate) const LOCAL_BOUNDED_MODELS: [&str; 2] = [
    "nemotron-3.5-super:120b-a12b-nvfp4",
    "inkling-2-mini:26b-a5b-nvfp4",
];

/// The `num_predict` of a pinned request whose task sets no `max_output_tokens`: the tokens of
/// the largest reply this mode accepts ([`MAX_REPLY_BYTES`], four bytes to a token). Both
/// accepted models are reasoning models. The request asks for no thinking, but Ollama does not
/// promise that a model obeys, and thinking counts against `num_predict` before the edit does.
const DEFAULT_OUTPUT_TOKENS: u16 = 4096;
const OUTPUT_TOKENS: std::ops::RangeInclusive<u16> = 128..=1024;

const MAX_EXCERPT_BYTES: usize = 4096;
const MAX_EXCERPT_LINES: usize = 80;
const MAX_REPLY_BYTES: usize = 16_384;
const MAX_EDIT_LINES: usize = 24;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub source_sha256: String,
    pub first_line: usize,
    pub last_line: usize,
    #[serde(default)]
    pub max_output_tokens: Option<u16>,
    #[serde(skip)]
    pub writer_context: Option<crate::private_step3::WriterContext>,
}

/// What `bounded_edit` in a task says about the reply.
///
/// - Left out, or `true`: [`EditMode::Exact`]. The model returns exact find/replace edits for
///   files that exist and whole contents only for files that do not exist yet
///   (`crate::reply`).
/// - `false`: [`EditMode::WholeFile`]. The model returns the complete contents of each file it
///   changes, as every task did before the default changed.
/// - An object: [`EditMode::Pinned`], the strict single-file mode with a source digest, a line
///   range and its own output limit.
#[derive(Debug, Clone, Default)]
pub enum EditMode {
    #[default]
    Exact,
    WholeFile,
    Pinned(Box<Bounds>),
}

impl EditMode {
    /// The bounds of the strict pinned mode, when the task supplies them.
    #[must_use]
    pub fn pinned(&self) -> Option<&Bounds> {
        match self {
            EditMode::Pinned(bounds) => Some(bounds),
            _ => None,
        }
    }

    pub(crate) fn pinned_mut(&mut self) -> Option<&mut Bounds> {
        match self {
            EditMode::Pinned(bounds) => Some(bounds),
            _ => None,
        }
    }

    /// Keep the reply format that the run of this journal started with. A `started` entry that
    /// names no `reply_format` is from a run that asked for whole files: one from before exact
    /// edits were the default, or one that opted out. Such a run goes on in that format, so its
    /// recorded prompts and replies still match and nothing recorded is asked again. A journal
    /// that has not started changes nothing.
    pub fn keep_recorded(&mut self, entries: &[serde_json::Value]) {
        let recorded = crate::view::started(entries).map(|started| &started["reply_format"]);
        if self.exact() && recorded.is_some_and(serde_json::Value::is_null) {
            *self = EditMode::WholeFile;
        }
    }

    /// Whether the reply is the default find/replace edits ([`REPLY_FORMAT`]).
    #[must_use]
    pub fn exact(&self) -> bool {
        matches!(self, EditMode::Exact)
    }
}

impl<'de> Deserialize<'de> for EditMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            // `null` was "left out" while the field was optional, and still is.
            serde_json::Value::Null | serde_json::Value::Bool(true) => Ok(EditMode::Exact),
            serde_json::Value::Bool(false) => Ok(EditMode::WholeFile),
            object @ serde_json::Value::Object(_) => Bounds::deserialize(object)
                .map(|bounds| EditMode::Pinned(Box::new(bounds)))
                .map_err(serde::de::Error::custom),
            _ => Err(serde::de::Error::custom(
                "bounded_edit must be true, false, or the pinned object with source_sha256, first_line and last_line",
            )),
        }
    }
}

/// The name of the default reply format, as a run's `started` journal entry records it. An
/// entry without `reply_format` belongs to a run that asked for whole files or pinned edits.
pub const REPLY_FORMAT: &str = "molly.edits.v1";

impl Bounds {
    pub(crate) fn output_tokens(&self) -> u16 {
        self.max_output_tokens.unwrap_or(DEFAULT_OUTPUT_TOKENS)
    }
}

pub(crate) fn check_mode(task: &Task, workflow: &Workflow) -> Result<(), String> {
    let Some(bounds) = task.bounded_edit.pinned() else {
        return Ok(());
    };
    if task.revision.is_none()
        || task.authorized_files.len() != 1
        || task.workflow.is_some()
        || !task.references.is_empty()
        || workflow.retrieval.strategy != "lexical"
        || workflow.stage("route.select").is_some()
    {
        return Err("bounded_edit requires a pinned, non-atomic, single-file lexical local run without references or routing".into());
    }
    if !LOCAL_BOUNDED_MODELS.contains(&workflow.model()) {
        return Err("bounded_edit requires a supported, pinned local Ollama model".into());
    }
    // The range is for a limit that the task sets. The default is above it on purpose.
    if bounds
        .max_output_tokens
        .is_some_and(|limit| !OUTPUT_TOKENS.contains(&limit))
    {
        return Err("bounded_edit max_output_tokens must be between 128 and 1024".into());
    }
    if bounds.first_line == 0
        || bounds
            .last_line
            .checked_sub(bounds.first_line)
            .is_none_or(|span| span >= MAX_EXCERPT_LINES)
        || bounds.source_sha256.len() != 64
        || !bounds
            .source_sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("bounded_edit range or source digest is invalid".into());
    }
    Ok(())
}

fn excerpt<'a>(source: &'a str, bounds: &Bounds) -> Option<&'a str> {
    let mut lines = source.split_inclusive('\n');
    let start = lines
        .by_ref()
        .take(bounds.first_line.checked_sub(1)?)
        .map(str::len)
        .sum::<usize>();
    let count = bounds
        .last_line
        .checked_sub(bounds.first_line)?
        .checked_add(1)?;
    let mut len = 0;
    for _ in 0..count {
        len += lines.next()?.len();
    }
    (len <= MAX_EXCERPT_BYTES).then(|| &source[start..start + len])
}

pub(crate) fn frozen(task: &Task, root: &Path) -> Result<PackItem, String> {
    let path = &task.authorized_files[0];
    let edits = [FileEdit {
        path: path.clone(),
        content: String::new(),
    }];
    if !scope::refusals(task, &edits).is_empty()
        || !scope::on_disk(root, path, &HashSet::new()).is_empty()
    {
        return Err("bounded_edit target outside write scope".into());
    }
    let content = std::fs::read_to_string(root.join(path))
        .map_err(|_| "bounded_edit requires an existing UTF-8 target")?;
    let bounds = task
        .bounded_edit
        .pinned()
        .ok_or("bounded_edit bounds missing")?;
    if content.len() > MAX_FILE_BYTES
        || sha256_hex(content.as_bytes()) != bounds.source_sha256
        || excerpt(&content, bounds).is_none()
    {
        return Err("bounded_edit target changed or excerpt exceeds limits".into());
    }
    Ok(PackItem {
        path: path.clone(),
        lines: None,
        reason: "pinned bounded edit base".into(),
        content,
    })
}

pub(crate) fn prompt_excerpt<'a>(task: &Task, pack: &'a [PackItem]) -> Option<&'a str> {
    let bounds = task.bounded_edit.pinned()?;
    excerpt(&pack.first()?.content, bounds)
}

pub(crate) fn expand(
    task: &Task,
    pack: &[PackItem],
    response: &str,
) -> Result<String, &'static str> {
    let item = pack.first().ok_or("missing base")?;
    let excerpt = prompt_excerpt(task, pack).ok_or("missing excerpt")?;
    if response.len() > MAX_REPLY_BYTES {
        return Err("response too large");
    }
    let edits = tier_zero::parse_edits(response).map_err(|reason| typed_edit_error(&reason))?;
    let [edit] = edits.as_slice() else {
        return Err("expected exactly one edit");
    };
    if edit.path != item.path {
        return Err("path outside scope");
    }
    if edit.find.is_empty() || edit.find == edit.replace {
        return Err("empty anchor or no change");
    }
    if edit.find.lines().count().max(edit.replace.lines().count()) > MAX_EDIT_LINES {
        return Err("edit exceeds line limit");
    }
    if !excerpt.contains(&edit.find) {
        return Err("anchor outside excerpt");
    }
    let mut matches = item.content.match_indices(&edit.find);
    let Some((start, _)) = matches.next() else {
        return Err("stale anchor");
    };
    // match_indices skips overlaps; also look after the first UTF-8 character.
    let first_width = edit.find.chars().next().ok_or("empty anchor")?.len_utf8();
    if item.content[start + first_width..].contains(&edit.find) {
        return Err("duplicate anchor");
    }
    let mut candidate = item.content.clone();
    candidate.replace_range(start..start + edit.find.len(), &edit.replace);
    if candidate.len() > MAX_FILE_BYTES {
        return Err("candidate exceeds file limit");
    }
    Ok(candidate)
}

/// Only carry allowlisted parser feedback into repair prompts and evidence.
fn typed_edit_error(reason: &str) -> &'static str {
    for (prefix, safe) in [
        ("missing field `replace`", "missing required replace field"),
        ("missing field `find`", "missing required find field"),
        ("missing field `path`", "missing required path field"),
        ("missing field `edits`", "missing required edits field"),
        (
            "missing field `schema_version`",
            "missing required schema_version field",
        ),
        ("EOF while parsing", "incomplete JSON object"),
    ] {
        if reason.starts_with(prefix) {
            return safe;
        }
    }
    "invalid typed edit"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn malformed_edits_yield_specific_safe_repair_evidence() {
        let missing = tier_zero::parse_edits(
            r#"{"schema_version":"molly.tier_zero.v1","edits":[{"path":"a","find":"b"}]}"#,
        )
        .unwrap_err();
        assert_eq!(typed_edit_error(&missing), "missing required replace field");
        assert_eq!(
            typed_edit_error("EOF while parsing an object"),
            "incomplete JSON object"
        );
        assert_eq!(
            typed_edit_error("unknown field `payload from model`"),
            "invalid typed edit"
        );
    }

    #[test]
    fn bounded_output_defaults_overrides_and_rejects_out_of_range() {
        let task = json!({
            "id": "t", "title": "T", "description": "D", "repo": "repo",
            "revision": "1".repeat(40), "authorized_files": ["src/lib.rs"],
            "protected": [], "symbols": [], "acceptance": [], "verification": [],
            "bounded_edit": {"source_sha256": "a".repeat(64), "first_line": 1, "last_line": 1},
        });
        let workflow = crate::testing::workflow("", "");
        let omitted: Task = serde_json::from_value(task.clone()).expect("default");
        assert_eq!(check_mode(&omitted, &workflow), Ok(()));
        let inkling = crate::testing::workflow(LOCAL_BOUNDED_MODELS[0], LOCAL_BOUNDED_MODELS[1]);
        assert_eq!(check_mode(&omitted, &inkling), Ok(()));
        let unreviewed = crate::testing::workflow(LOCAL_BOUNDED_MODELS[0], "unreviewed:cloud");
        assert!(check_mode(&omitted, &unreviewed).is_err());
        assert_eq!(
            omitted.bounded_edit.pinned().map(Bounds::output_tokens),
            Some(4096),
            "the default leaves a reasoning model room for the largest reply"
        );
        for (cap, allowed) in [
            (0, false),
            (127, false),
            (128, true),
            (768, true),
            (1024, true),
            (1025, false),
        ] {
            let mut input = task.clone();
            input["bounded_edit"]["max_output_tokens"] = json!(cap);
            let parsed: Task = serde_json::from_value(input).expect("typed cap");
            assert_eq!(check_mode(&parsed, &workflow).is_ok(), allowed, "cap {cap}");
            assert_eq!(
                parsed.bounded_edit.pinned().map(Bounds::output_tokens),
                Some(cap)
            );
        }
    }
}
