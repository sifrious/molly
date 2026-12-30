//! Opt-in single-file candidate expansion. Verification and writes stay in the regular runner.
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

const LOCAL_BOUNDED_MODELS: [&str; 2] = [
    "nemotron-3.5-super:120b-a12b-nvfp4",
    "inkling-2-mini:26b-a5b-nvfp4",
];

const DEFAULT_OUTPUT_TOKENS: u16 = 512;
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

impl Bounds {
    pub(crate) fn output_tokens(&self) -> u16 {
        self.max_output_tokens.unwrap_or(DEFAULT_OUTPUT_TOKENS)
    }
}

pub(crate) fn check_mode(task: &Task, workflow: &Workflow) -> Result<(), String> {
    let Some(bounds) = &task.bounded_edit else {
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
    if !OUTPUT_TOKENS.contains(&bounds.output_tokens()) {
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
        .as_ref()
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
    let bounds = task.bounded_edit.as_ref()?;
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
            omitted.bounded_edit.as_ref().map(Bounds::output_tokens),
            Some(512)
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
                parsed.bounded_edit.as_ref().map(Bounds::output_tokens),
                Some(cap)
            );
        }
    }
}
