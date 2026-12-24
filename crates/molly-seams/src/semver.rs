//! `Composer\Semver\Semver::satisfies`, for the constraint grammar the bundled packs use.
//!
//! Supported: `||` and `|` alternatives, AND lists separated by spaces or commas, `^`, `~`,
//! `>`, `>=`, `<`, `<=`, `=`, `==`, `!=`, `1.2.*` wildcards, `*`, hyphen ranges, and
//! `@stability` suffixes. Composer's `-dev` bound rules apply: `^12.0` is `>=12.0.0.0-dev <13.0.0.0-dev`.
//! Branch constraints and versions (`dev-main`, `1.x-dev`) are named as unsupported and never
//! guessed, so the caller can fail closed.

use std::cmp::Ordering;

use regex::Regex;

/// Why a version or constraint could not be evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemverError {
    /// Composer would throw: the text is not a version or constraint.
    Invalid(String),
    /// Composer accepts the text but this port does not evaluate it.
    Unsupported(String),
}

/// A normalized version: four numbers and a stability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    parts: [u64; 4],
    /// dev 0, alpha 1, beta 2, RC 3, stable 4, patch 5.
    rank: u8,
    number: u64,
}

impl Version {
    fn compare(&self, other: &Version) -> Ordering {
        self.parts
            .cmp(&other.parts)
            .then(self.rank.cmp(&other.rank))
            .then(self.number.cmp(&other.number))
    }
}

const MODIFIER: &str =
    r"(?:[._-]?(stable|beta|b|rc|alpha|a|patch|pl|p)((?:[.-]?\d+)*)?)?([.-]?dev)?";

fn regex_error(error: regex::Error) -> SemverError {
    SemverError::Unsupported(format!("a pattern that did not compile: {error}"))
}

fn version_regex() -> Result<Regex, SemverError> {
    Regex::new(&format!(
        r"(?i)^v?(\d{{1,5}})(?:\.(\d+))?(?:\.(\d+))?(?:\.(\d+))?{MODIFIER}(?:\+\S*)?$"
    ))
    .map_err(regex_error)
}

fn rank(name: &str) -> u8 {
    match name.to_ascii_lowercase().as_str() {
        "alpha" | "a" => 1,
        "beta" | "b" => 2,
        "rc" => 3,
        "patch" | "pl" | "p" => 5,
        _ => 4,
    }
}

/// `VersionParser::normalize` for release, pre-release and `x-dev` branch versions.
pub fn normalize(text: &str) -> Result<Version, SemverError> {
    let text = text.trim();
    let lowered = text.to_ascii_lowercase();
    if Regex::new(r"(?i)^(?:dev-)?(?:master|trunk|default)$")
        .map_err(regex_error)?
        .is_match(text)
    {
        // Composer normalizes these to `9999999-dev`.
        return Ok(dev([9_999_999, 0, 0, 0]));
    }
    if lowered.starts_with("dev-") {
        return Err(SemverError::Unsupported(format!(
            "the branch version {text}"
        )));
    }
    let Some(found) = version_regex()?.captures(text) else {
        return numeric_branch(text);
    };
    let part = |index: usize| {
        found
            .get(index)
            .map_or(0, |m| m.as_str().parse::<u64>().unwrap_or(0))
    };
    let number = found
        .get(6)
        .map(|m| {
            m.as_str()
                .trim_start_matches(['.', '-'])
                .parse::<u64>()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let (rank_value, number) = if found.get(7).is_some() {
        (0, 0)
    } else if let Some(name) = found.get(5) {
        (rank(name.as_str()), number)
    } else {
        (4, 0)
    };
    Ok(Version {
        parts: [part(1), part(2), part(3), part(4)],
        rank: rank_value,
        number,
    })
}

/// `normalizeBranch` for `12.x-dev` and `12.1-dev`: every missing or `x` part becomes 9999999.
fn numeric_branch(text: &str) -> Result<Version, SemverError> {
    let invalid = || SemverError::Invalid(format!("Invalid version string \"{text}\""));
    let stripped = Regex::new(r"(?i)^(.*?)[.-]?dev$")
        .map_err(regex_error)?
        .captures(text)
        .and_then(|found| found.get(1).map(|name| name.as_str().to_owned()))
        .ok_or_else(invalid)?;
    let shape = Regex::new(r"(?i)^v?(\d+)(\.(?:\d+|[x*]))?(\.(?:\d+|[x*]))?(\.(?:\d+|[x*]))?$")
        .map_err(regex_error)?;
    let found = shape.captures(&stripped).ok_or_else(invalid)?;
    let mut parts = [0u64; 4];
    for (index, slot) in parts.iter_mut().enumerate() {
        let piece = found
            .get(index + 1)
            .map(|m| m.as_str().trim_start_matches('.'));
        *slot = match piece {
            None => 9_999_999,
            Some(number) if number.eq_ignore_ascii_case("x") || number == "*" => 9_999_999,
            Some(number) => number
                .trim_start_matches('v')
                .parse()
                .map_err(|_| invalid())?,
        };
    }
    Ok(dev(parts))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Equal,
    NotEqual,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
}

#[derive(Debug, Clone)]
enum Constraint {
    Any,
    Compare(Operator, Version),
    All(Vec<Constraint>),
    OneOf(Vec<Constraint>),
}

impl Constraint {
    fn matches(&self, installed: &Version) -> bool {
        match self {
            Constraint::Any => true,
            Constraint::Compare(operator, bound) => {
                let order = installed.compare(bound);
                match operator {
                    Operator::Equal => order == Ordering::Equal,
                    Operator::NotEqual => order != Ordering::Equal,
                    Operator::Greater => order == Ordering::Greater,
                    Operator::GreaterEqual => order != Ordering::Less,
                    Operator::Less => order == Ordering::Less,
                    Operator::LessEqual => order != Ordering::Greater,
                }
            }
            Constraint::All(list) => list.iter().all(|item| item.matches(installed)),
            Constraint::OneOf(list) => list.iter().any(|item| item.matches(installed)),
        }
    }
}

fn dev(parts: [u64; 4]) -> Version {
    Version {
        parts,
        rank: 0,
        number: 0,
    }
}

/// `manipulateVersionString`: add one at a 1-based position and zero what follows.
fn bump(parts: [u64; 4], position: usize) -> [u64; 4] {
    let mut next = [0; 4];
    next[..position - 1].copy_from_slice(&parts[..position - 1]);
    next[position - 1] = parts[position - 1] + 1;
    next
}

fn parse_token(token: &str) -> Result<Constraint, SemverError> {
    let token = token.trim();
    let wildcard = Regex::new(r"(?i)^v?[x*](\.[x*])*$").map_err(regex_error)?;
    if wildcard.is_match(token) {
        return Ok(Constraint::Any);
    }
    let versions = r"v?(\d+)(?:\.(\d+))?(?:\.(\d+))?(?:\.(\d+))?";
    let stability =
        Regex::new(&format!("(?i)^~>?\\s*{versions}{MODIFIER}$")).map_err(regex_error)?;
    if let Some(found) = stability.captures(token) {
        let present = |index: usize| found.get(index).is_some_and(|m| !m.as_str().is_empty());
        let position: usize = if present(4) {
            4
        } else if present(3) {
            3
        } else if present(2) {
            2
        } else {
            1
        };
        let bare = !present(5) && !present(7);
        let low = normalize(token.trim_start_matches('~').trim_start_matches('>').trim())?;
        let low = if bare { dev(low.parts) } else { low };
        let high = bump(low.parts, position.saturating_sub(1).clamp(1, 4));
        return Ok(Constraint::All(vec![
            Constraint::Compare(Operator::GreaterEqual, low),
            Constraint::Compare(Operator::Less, dev(high)),
        ]));
    }
    let caret = Regex::new(&format!("(?i)^\\^\\s*{versions}{MODIFIER}$")).map_err(regex_error)?;
    if let Some(found) = caret.captures(token) {
        let digits = |index: usize| found.get(index).map_or("", |m| m.as_str());
        let position = if digits(1) != "0" || digits(2).is_empty() {
            1
        } else if digits(2) != "0" || digits(3).is_empty() {
            2
        } else {
            3
        };
        let bare = !found.get(5).is_some_and(|m| !m.as_str().is_empty())
            && !found.get(7).is_some_and(|m| !m.as_str().is_empty());
        let low = normalize(token.trim_start_matches('^').trim())?;
        let low = if bare { dev(low.parts) } else { low };
        let high = bump(low.parts, position);
        return Ok(Constraint::All(vec![
            Constraint::Compare(Operator::GreaterEqual, low),
            Constraint::Compare(Operator::Less, dev(high)),
        ]));
    }
    let star =
        Regex::new(r"(?i)^v?(\d+)(?:\.(\d+))?(?:\.(\d+))?(?:\.[x*])+$").map_err(regex_error)?;
    if let Some(found) = star.captures(token) {
        let count = 1 + usize::from(found.get(2).is_some()) + usize::from(found.get(3).is_some());
        let part = |index: usize| {
            found
                .get(index)
                .map_or(0, |m| m.as_str().parse::<u64>().unwrap_or(0))
        };
        let low = [part(1), part(2), part(3), 0];
        let high = bump(low, count);
        return Ok(Constraint::All(vec![
            Constraint::Compare(Operator::GreaterEqual, dev(low)),
            Constraint::Compare(Operator::Less, dev(high)),
        ]));
    }
    let basic = Regex::new(r"^(<>|!=|>=?|<=?|==?)?\s*(.*)$").map_err(regex_error)?;
    let found = basic
        .captures(token)
        .ok_or_else(|| SemverError::Invalid(token.to_owned()))?;
    let operator = match found.get(1).map_or("=", |m| m.as_str()) {
        "<>" | "!=" => Operator::NotEqual,
        ">" => Operator::Greater,
        ">=" => Operator::GreaterEqual,
        "<" => Operator::Less,
        "<=" => Operator::LessEqual,
        _ => Operator::Equal,
    };
    let text = found.get(2).map_or("", |m| m.as_str());
    if text.to_ascii_lowercase().starts_with("dev-") {
        return Err(SemverError::Unsupported(format!(
            "the branch constraint {text}"
        )));
    }
    let mut version = normalize(text).map_err(|error| match error {
        SemverError::Invalid(_) => {
            SemverError::Invalid(format!("Invalid version string \"{text}\""))
        }
        other => other,
    })?;
    let modified = Regex::new(&format!("(?i)-{MODIFIER}$"))
        .map_err(regex_error)?
        .is_match(text);
    if matches!(operator, Operator::Less | Operator::GreaterEqual) && !modified && version.rank == 4
    {
        version = dev(version.parts);
    }
    Ok(Constraint::Compare(operator, version))
}

fn parse_and(group: &str) -> Result<Constraint, SemverError> {
    let range = Regex::new(&format!(r"(?i)^\s*({v})\s+-\s+({v})\s*$", v = r"[^,\s]+"))
        .map_err(regex_error)?;
    if let Some(found) = range.captures(group) {
        let low_text = &found[1];
        let high_text = &found[2];
        let low = normalize(low_text)?;
        let partial = Regex::new(r"^v?\d+(\.\d+){0,2}$").map_err(regex_error)?;
        let low_bound = if low.rank == 4
            && !Regex::new(r"(?i)-")
                .map_err(regex_error)?
                .is_match(low_text)
        {
            dev(low.parts)
        } else {
            low
        };
        let high_bound = if partial.is_match(high_text) {
            let high = normalize(high_text)?;
            let count = high_text.trim_start_matches('v').split('.').count();
            if count < 4 {
                Constraint::Compare(Operator::Less, dev(bump(high.parts, count)))
            } else {
                Constraint::Compare(Operator::LessEqual, high)
            }
        } else {
            Constraint::Compare(Operator::LessEqual, normalize(high_text)?)
        };
        return Ok(Constraint::All(vec![
            Constraint::Compare(Operator::GreaterEqual, low_bound),
            high_bound,
        ]));
    }
    let mut tokens: Vec<String> = Vec::new();
    for piece in group
        .split([',', ' ', '\t'])
        .filter(|piece| !piece.is_empty())
    {
        match tokens.last_mut() {
            Some(last) if last.chars().all(|c| "=<>!~^".contains(c)) => last.push_str(piece),
            _ => tokens.push(piece.to_owned()),
        }
    }
    if tokens.is_empty() {
        return Err(SemverError::Invalid("Empty constraint".to_owned()));
    }
    let parsed = tokens
        .iter()
        .map(|token| parse_token(token))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match parsed.as_slice() {
        [only] => only.clone(),
        _ => Constraint::All(parsed),
    })
}

fn parse_constraints(text: &str) -> Result<Constraint, SemverError> {
    let stability = Regex::new(r"(?i)@(stable|rc|beta|alpha|dev)\b").map_err(regex_error)?;
    let cleaned = stability.replace_all(text.trim(), "");
    let alternatives = cleaned.split('|').map(str::trim).collect::<Vec<_>>();
    // `||` yields empty pieces between the bars.
    let alternatives: Vec<&str> = alternatives
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .collect();
    if alternatives.is_empty() {
        return Err(SemverError::Invalid("Empty constraint".to_owned()));
    }
    let parsed = alternatives
        .iter()
        .map(|group| parse_and(group))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match parsed.as_slice() {
        [only] => only.clone(),
        _ => Constraint::OneOf(parsed),
    })
}

impl Constraint {
    /// A `dev-` branch version never meets a bound, except `!=`, as in `Constraint::versionCompare`.
    fn matches_branch(&self) -> bool {
        match self {
            Constraint::Any => true,
            Constraint::Compare(operator, _) => *operator == Operator::NotEqual,
            Constraint::All(list) => list.iter().all(Constraint::matches_branch),
            Constraint::OneOf(list) => list.iter().any(Constraint::matches_branch),
        }
    }
}

/// `Semver::satisfies($version, $constraint)`.
///
/// # Errors
///
/// [`SemverError::Invalid`] where Composer throws, [`SemverError::Unsupported`] for a branch
/// constraint such as `dev-main` that this port does not evaluate.
pub fn satisfies(version: &str, constraint: &str) -> Result<bool, SemverError> {
    let parsed = parse_constraints(constraint)?;
    if version.trim().to_ascii_lowercase().starts_with("dev-")
        && !Regex::new(r"(?i)^dev-(?:master|trunk|default)$")
            .map_err(regex_error)?
            .is_match(version.trim())
    {
        return Ok(parsed.matches_branch());
    }
    let installed = normalize(version)?;
    Ok(parsed.matches(&installed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_ranges_follow_composer_dev_bounds() {
        assert_eq!(satisfies("13.2.0", "^12.0 || ^13.0"), Ok(true));
        assert_eq!(satisfies("12.0.0", "^12.0 || ^13.0"), Ok(true));
        assert_eq!(satisfies("14.0.0", "^12.0 || ^13.0"), Ok(false));
        assert_eq!(satisfies("14.0.0-beta1", "^12.0 || ^13.0"), Ok(false));
        assert_eq!(satisfies("11.9.9", "^12.0|^13.0"), Ok(false));
        assert_eq!(satisfies("0.2.5", "^0.2.3"), Ok(true));
        assert_eq!(satisfies("0.3.0", "^0.2.3"), Ok(false));
    }

    #[test]
    fn tilde_wildcard_comparison_and_range_constraints() {
        assert_eq!(satisfies("1.2.9", "~1.2.3"), Ok(true));
        assert_eq!(satisfies("1.3.0", "~1.2.3"), Ok(false));
        assert_eq!(satisfies("1.9.0", "~1.2"), Ok(true));
        assert_eq!(satisfies("2.0.0", "~1.2"), Ok(false));
        assert_eq!(satisfies("1.4.7", "1.4.*"), Ok(true));
        assert_eq!(satisfies("1.5.0", "1.4.*"), Ok(false));
        assert_eq!(satisfies("5.0.0", "*"), Ok(true));
        assert_eq!(satisfies("2.0.0", ">=1.0 <2.0"), Ok(false));
        assert_eq!(satisfies("1.5.0", ">=1.0, <2.0"), Ok(true));
        assert_eq!(satisfies("2.0.0", "!=2.0.0"), Ok(false));
        assert_eq!(satisfies("1.5.0", "1.0 - 2.0"), Ok(true));
        assert_eq!(satisfies("2.0.5", "1.0 - 2.0"), Ok(true));
        assert_eq!(satisfies("2.1.0", "1.0 - 2.0"), Ok(false));
        assert_eq!(satisfies("1.0.0", "1.0.0"), Ok(true));
    }

    #[test]
    fn invalid_and_branch_text_is_named() {
        assert!(matches!(
            satisfies("13.0.0", "banana"),
            Err(SemverError::Invalid(_))
        ));
        assert!(matches!(
            satisfies("not a version", "^1.0"),
            Err(SemverError::Invalid(_))
        ));
        // A branch version never meets a bound, except `!=`.
        assert_eq!(satisfies("dev-main", "^1.0"), Ok(false));
        assert_eq!(satisfies("dev-main", "!=1.0"), Ok(true));
        assert_eq!(satisfies("12.x-dev", "^12.0 || ^13.0"), Ok(true));
        assert_eq!(satisfies("14.x-dev", "^12.0 || ^13.0"), Ok(false));
        assert_eq!(satisfies("dev-master", "^12.0"), Ok(false));
        assert!(matches!(
            satisfies("1.0.0", "dev-main"),
            Err(SemverError::Unsupported(_))
        ));
    }
}
