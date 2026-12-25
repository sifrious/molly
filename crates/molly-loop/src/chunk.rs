//! Chunks: the smallest pieces that a citation, a search result or a cache entry points to.
//!
//! The program that reads the source decides where a unit starts and ends. This module only
//! holds the result, so a chunk is one whole unit unless [`split_long`] cut it between two of
//! its own blocks. Neighbors are named by id and title, and their text is never copied.

use crate::claim::is_repo_path;
use crate::digest;
use crate::gaps::Gaps;
use molly_verify::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The material that a chunk was cut from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChunkKind {
    /// One method, class header, route, component, configuration key or test case.
    Code,
    /// One heading and its text.
    Documentation,
    /// One description or comment.
    Ticket,
    /// One request, or one span.
    Trace,
    Story,
}

/// Another chunk, without its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbor {
    /// The id of the chunk. For a unit that was split, the id of the whole unit.
    pub id: String,
    pub title: String,
}

/// The chunks next to this one in the code graph.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Neighbors {
    pub callers: Vec<Neighbor>,
    pub calls: Vec<Neighbor>,
    pub tests: Vec<Neighbor>,
}

/// What makes a chunk readable without its file. A field that does not apply is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Header {
    pub namespace: Option<String>,
    pub class: Option<String>,
    /// Required for code.
    pub signature: Option<String>,
    /// The kind of seam, such as `listener`, when the unit is one.
    pub seam: Option<String>,
    pub neighbors: Neighbors,
}

/// One whole unit of code, documentation, a ticket, a trace or a story.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chunk {
    /// The path from the top of the repository, or a path of the same form for a ticket or
    /// a trace, such as `tickets/SHOP-7`.
    pub path: String,
    /// The method, class, heading or entry at that path.
    pub symbol: String,
    pub kind: ChunkKind,
    #[serde(default)]
    pub header: Header,
    /// One line, such as `Queue::add(): stores a job`.
    pub title: String,
    /// What a program computed about the unit.
    pub summary: String,
    /// The exact text of the unit.
    pub body: String,
    /// The ids of the stories that the unit serves.
    #[serde(default)]
    pub stories: Vec<String>,
}

/// How much of a chunk a step gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Title,
    Signature,
    Body,
}

/// The size to ask for when this one was not enough. The body is the last one.
#[must_use]
pub fn next_size(size: Size) -> Option<Size> {
    match size {
        Size::Title => Some(Size::Signature),
        Size::Signature => Some(Size::Body),
        Size::Body => None,
    }
}

/// A chunk without its body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub path: String,
    pub symbol: String,
    pub kind: ChunkKind,
    /// The digest of the body, which a citation of this chunk pins.
    pub sha256: String,
    pub header: Header,
    pub summary: String,
    pub stories: Vec<String>,
}

/// A chunk at one size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChunkView {
    pub id: String,
    pub size: Size,
    pub title: String,
    /// Present from [`Size::Signature`] on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    /// Present at [`Size::Body`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

impl Chunk {
    /// The id, computed from the path and the symbol. It stays the same when the unit moves
    /// inside its file or its text changes.
    #[must_use]
    pub fn id(&self) -> String {
        digest::of(&(&self.path, &self.symbol))
    }

    /// The SHA-256 of the body, the same digest that a citation of the text holds.
    #[must_use]
    pub fn content_sha256(&self) -> String {
        sha256_hex(self.body.as_bytes())
    }

    /// The chunk at one size. A signature that the body already shows is left out there.
    #[must_use]
    pub fn at(&self, size: Size) -> ChunkView {
        ChunkView {
            id: self.id(),
            size,
            title: self.title.clone(),
            outline: (size >= Size::Signature).then(|| self.outline(size)),
            body: (size == Size::Body).then(|| self.body.clone()),
        }
    }

    fn outline(&self, size: Size) -> Outline {
        let mut header = self.header.clone();
        if size == Size::Body {
            header.signature = header.signature.filter(|text| !self.body.contains(text));
        }
        Outline {
            path: self.path.clone(),
            symbol: self.symbol.clone(),
            kind: self.kind,
            sha256: self.content_sha256(),
            header,
            summary: self.summary.clone(),
            stories: self.stories.clone(),
        }
    }

    /// Lists what the chunk lacks.
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let path = is_repo_path(&self.path);
        gaps.need(path, format!("{field}.path"), "not a path from the top");
        gaps.text(format!("{field}.symbol"), &self.symbol);
        title(format!("{field}.title"), &self.title, gaps);
        gaps.text(format!("{field}.summary"), &self.summary);
        gaps.text(format!("{field}.body"), &self.body);
        for (i, story) in self.stories.iter().enumerate() {
            gaps.text(format!("{field}.stories[{i}]"), story);
        }
        let signed = self.kind != ChunkKind::Code || self.header.signature.is_some();
        let why = "code needs a signature";
        gaps.need(signed, format!("{field}.header.signature"), why);
        self.header.check(&format!("{field}.header"), gaps);
    }
}

impl Header {
    fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        for (name, text) in [
            ("namespace", &self.namespace),
            ("class", &self.class),
            ("signature", &self.signature),
            ("seam", &self.seam),
        ] {
            if let Some(text) = text {
                gaps.text(format!("{field}.{name}"), text);
            }
        }
        for (name, neighbors) in [
            ("callers", &self.neighbors.callers),
            ("calls", &self.neighbors.calls),
            ("tests", &self.neighbors.tests),
        ] {
            for (i, neighbor) in neighbors.iter().enumerate() {
                let place = format!("{field}.neighbors.{name}[{i}]");
                let id = digest::is_sha256(&neighbor.id);
                gaps.need(id, format!("{place}.id"), "not a chunk id");
                title(format!("{place}.title"), &neighbor.title, gaps);
            }
        }
    }
}

/// A title is one line, so that a neighbor cannot bring its text along.
fn title(field: String, text: &str, gaps: &mut Gaps<'_>) {
    let one_line = !text.trim().is_empty() && !text.contains(['\n', '\r']);
    gaps.need(one_line, field, "not one line of text");
}

/// Splits a unit that is longer than `max_lines` where its own blocks end.
///
/// `block_ends` holds the last line of each outermost block, counted from 1 at the start of
/// the body. Leave out the ends of nested blocks, because a cut there would be inside the
/// outer one. Lines outside the body are ignored. A block longer than `max_lines` stays whole.
///
/// The pieces are named `symbol#1`, `symbol#2` and so on, and each has the header of the unit.
/// Their bodies joined in order are the original body. A unit that is short enough, or that
/// has no place to cut, comes back unchanged with its own id.
#[must_use]
pub fn split_long(chunk: &Chunk, max_lines: usize, block_ends: &[usize]) -> Vec<Chunk> {
    let lines: Vec<&str> = chunk.body.split_inclusive('\n').collect();
    if lines.len() <= max_lines {
        return vec![chunk.clone()];
    }
    let ends = cuts(&lines, block_ends);
    let bodies = pack(&lines, max_lines, &ends);
    if bodies.len() == 1 {
        return vec![chunk.clone()];
    }
    let count = bodies.len();
    let piece = |(i, body): (usize, String)| Chunk {
        symbol: format!("{}#{}", chunk.symbol, i + 1),
        title: format!("{} (part {} of {count})", chunk.title, i + 1),
        body,
        ..chunk.clone()
    };
    bodies.into_iter().enumerate().map(piece).collect()
}

/// The usable block ends in order, then the end of the body. An end that would leave only
/// blank lines on one side is not usable, because a piece without text says nothing.
fn cuts(lines: &[&str], block_ends: &[usize]) -> Vec<usize> {
    let has_text = |part: &[&str]| part.iter().any(|line| !line.trim().is_empty());
    let mut wanted: Vec<usize> = block_ends.to_vec();
    wanted.retain(|&end| end < lines.len());
    wanted.sort_unstable();
    let mut ends = Vec::new();
    let mut start = 0;
    for end in wanted {
        if has_text(&lines[start..end]) && has_text(&lines[end..]) {
            ends.push(end);
            start = end;
        }
    }
    ends.push(lines.len());
    ends
}

/// Joins neighboring blocks as long as they fit into `max_lines` together.
fn pack(lines: &[&str], max_lines: usize, ends: &[usize]) -> Vec<String> {
    let mut bodies = Vec::new();
    let (mut start, mut end) = (0, 0);
    for &next in ends {
        if end > start && next - start > max_lines {
            bodies.push(lines[start..end].concat());
            start = end;
        }
        end = next;
    }
    bodies.push(lines[start..end].concat());
    bodies
}

/// The ids that differ between two readings of the same source, each list in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Changed {
    pub added: Vec<String>,
    /// The body is different. What was cached for it is out of date.
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub unchanged: Vec<String>,
}

/// Compares two readings by the content hash of each chunk. Titles, summaries and neighbors
/// do not count. Chunks that share an id are compared together, so none of them is lost.
#[must_use]
pub fn changed(old: &[Chunk], new: &[Chunk]) -> Changed {
    let (old, mut new) = (hashes(old), hashes(new));
    let mut result = Changed::default();
    for (id, before) in old {
        match new.remove(&id) {
            None => result.removed.push(id),
            Some(after) if after == before => result.unchanged.push(id),
            Some(_) => result.changed.push(id),
        }
    }
    result.added = new.into_keys().collect();
    result
}

fn hashes(chunks: &[Chunk]) -> BTreeMap<String, Vec<String>> {
    let mut by_id: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for chunk in chunks {
        let same_id = by_id.entry(chunk.id()).or_default();
        same_id.push(chunk.content_sha256());
        same_id.sort_unstable();
    }
    by_id
}
