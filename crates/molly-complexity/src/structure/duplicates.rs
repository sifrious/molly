//! `DuplicateBlocks.php`: runs of more than five normalized code lines that appear at two or
//! more places that do not overlap. Each block is maximal.

use std::collections::{BTreeMap, HashMap};

use sha2::{Digest, Sha256};

use super::php::CodeLine;

/// "Duplicated blocks over five lines".
pub const MIN_LINES: usize = 6;

/// Places compared per repeated run; more are reported as truncated.
pub const MAX_OCCURRENCES: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub path: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub digest: String,
    pub lines: usize,
    pub occurrences: Vec<Occurrence>,
}

pub struct Found {
    pub groups: Vec<Group>,
    pub truncated: bool,
}

/// `files` are the normalized code lines of each measured path.
pub fn find(files: &BTreeMap<String, Vec<CodeLine>>) -> Found {
    let mut blocks: Vec<Group> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut truncated = false;

    for mut occurrences in windows(files) {
        if occurrences.len() > MAX_OCCURRENCES {
            truncated = true;
            occurrences.truncate(MAX_OCCURRENCES);
        }
        for (index, first) in occurrences.iter().enumerate() {
            for second in &occurrences[index + 1..] {
                if let Some(block) = extend(files, first, second) {
                    match positions.get(&block.digest) {
                        Some(position) => {
                            let merged = merge(Some(&blocks[*position]), block);
                            blocks[*position] = merged;
                        }
                        None => {
                            positions.insert(block.digest.clone(), blocks.len());
                            blocks.push(merge(None, block));
                        }
                    }
                }
            }
        }
    }

    blocks.sort_by(|left, right| {
        left.occurrences[0]
            .path
            .as_bytes()
            .cmp(right.occurrences[0].path.as_bytes())
            .then(left.occurrences[0].start.cmp(&right.occurrences[0].start))
            .then(left.digest.cmp(&right.digest))
    });

    Found {
        groups: blocks,
        truncated,
    }
}

/// Every run of `MIN_LINES` code lines that appears more than once, as (path, position)
/// places, in the order each run is first seen.
fn windows(files: &BTreeMap<String, Vec<CodeLine>>) -> Vec<Vec<(&str, usize)>> {
    let mut order: Vec<Vec<(&str, usize)>> = Vec::new();
    let mut seen: HashMap<Vec<u8>, usize> = HashMap::new();
    for (path, lines) in files {
        let mut position = 0;
        while position + MIN_LINES <= lines.len() {
            let key = lines[position..position + MIN_LINES]
                .iter()
                .map(|line| line.text.as_slice())
                .collect::<Vec<_>>()
                .join(&b'\n');
            match seen.get(&key) {
                Some(slot) => order[*slot].push((path.as_str(), position)),
                None => {
                    seen.insert(key, order.len());
                    order.push(vec![(path.as_str(), position)]);
                }
            }
            position += 1;
        }
    }
    order
        .into_iter()
        .filter(|places| places.len() > 1)
        .collect()
}

fn extend(
    files: &BTreeMap<String, Vec<CodeLine>>,
    first: &(&str, usize),
    second: &(&str, usize),
) -> Option<Group> {
    let (first_path, top) = *first;
    let (second_path, other) = *second;
    let a = &files[first_path];
    let b = &files[second_path];
    let limit = if first_path == second_path {
        other.saturating_sub(top)
    } else {
        usize::MAX
    };

    if limit < MIN_LINES || (top > 0 && other > 0 && a[top - 1].text == b[other - 1].text) {
        return None;
    }

    let mut length = 0;
    while length < limit
        && top + length < a.len()
        && other + length < b.len()
        && a[top + length].text == b[other + length].text
    {
        length += 1;
    }

    if length < MIN_LINES {
        return None;
    }

    let joined = a[top..top + length]
        .iter()
        .map(|line| line.text.as_slice())
        .collect::<Vec<_>>()
        .join(&b'\n');

    Some(Group {
        digest: format!("{:x}", Sha256::digest(&joined)),
        lines: length,
        occurrences: vec![
            Occurrence {
                path: first_path.to_owned(),
                start: a[top].line,
                end: a[top + length - 1].line,
            },
            Occurrence {
                path: second_path.to_owned(),
                start: b[other].line,
                end: b[other + length - 1].line,
            },
        ],
    })
}

fn merge(group: Option<&Group>, block: Group) -> Group {
    let mut occurrences: BTreeMap<Vec<u8>, Occurrence> = BTreeMap::new();
    let existing = group
        .map(|group| group.occurrences.clone())
        .unwrap_or_default();
    for occurrence in existing.into_iter().chain(block.occurrences) {
        let mut key = occurrence.path.as_bytes().to_vec();
        key.push(0);
        key.extend(format!("{:0>10}", occurrence.start).as_bytes());
        occurrences.insert(key, occurrence);
    }

    Group {
        digest: block.digest,
        lines: block.lines,
        occurrences: occurrences.into_values().collect(),
    }
}
