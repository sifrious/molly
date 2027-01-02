//! Repeated runs of one check, and the map of the facts that decide when a problem happens.

use crate::gaps::Gaps;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// How often a check passed and failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Runs {
    pub passed: u32,
    pub failed: u32,
}

impl Runs {
    /// The number of runs. It stays at `u32::MAX` when a stored record adds up to more.
    #[must_use]
    pub fn total(self) -> u32 {
        self.passed.saturating_add(self.failed)
    }

    /// Whether every run failed. False when nothing ran.
    #[must_use]
    pub fn always_failed(self) -> bool {
        self.failed > 0 && self.passed == 0
    }

    /// Whether every run passed. False when nothing ran.
    #[must_use]
    pub fn always_passed(self) -> bool {
        self.passed > 0 && self.failed == 0
    }

    /// Whether some runs passed and others failed.
    #[must_use]
    pub fn is_flaky(self) -> bool {
        self.passed > 0 && self.failed > 0
    }
}

/// Calls `run` the given number of times and counts the results. `true` means that the run
/// passed. All runs are made, also after a failure, because the rate is the result.
pub fn repeat(times: u32, mut run: impl FnMut() -> bool) -> Runs {
    let mut runs = Runs::default();
    for _ in 0..times {
        if run() {
            runs.passed += 1;
        } else {
            runs.failed += 1;
        }
    }
    runs
}

/// One tried situation, and whether the problem happened in it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Case {
    pub name: String,
    /// The facts of the situation, by name, such as `worker` and `stopped`.
    pub facts: BTreeMap<String, String>,
    /// Whether the problem happened. `None` when nobody knows.
    pub happens: Option<bool>,
    /// What was seen.
    pub observed: String,
    /// Whether the case was tried to show where the problem stays away.
    pub is_control: bool,
}

/// The tried cases.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ConditionMap {
    pub cases: Vec<Case>,
}

/// A fact that turns the problem on or off when it alone changes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    pub fact: String,
    /// The value with which the problem happens.
    pub happens_when: String,
    /// The value with which it does not.
    pub not_when: String,
}

/// Two cases with known results that differ in one fact.
struct Pair<'a> {
    fact: &'a str,
    /// The value and the result of each case.
    sides: [(&'a str, bool); 2],
}

impl Pair<'_> {
    fn switch(&self) -> Option<Switch> {
        let (happens_when, not_when) = match self.sides {
            [(on, true), (off, false)] | [(off, false), (on, true)] => (on, off),
            _ => return None,
        };
        Some(Switch {
            fact: self.fact.to_owned(),
            happens_when: happens_when.to_owned(),
            not_when: not_when.to_owned(),
        })
    }
}

impl Case {
    /// Pairs two cases that name the same facts and differ in the value of exactly one.
    /// A fact that only one case names is unknown in the other, so those are not compared.
    fn pair<'a>(&'a self, other: &'a Self) -> Option<Pair<'a>> {
        let results = (self.happens?, other.happens?);
        if !self.facts.keys().eq(other.facts.keys()) {
            return None;
        }
        let both = self.facts.iter().zip(other.facts.values());
        let mut changed = both.filter(|((_, mine), theirs)| mine != theirs);
        let ((fact, mine), theirs) = changed.next()?;
        changed.next().is_none().then_some(Pair {
            fact,
            sides: [(mine, results.0), (theirs, results.1)],
        })
    }

    /// Whether the same facts gave another result.
    fn contradicts(&self, other: &Self) -> bool {
        let known = self.happens.is_some() && other.happens.is_some();
        known && self.happens != other.happens && self.facts == other.facts
    }

    fn check(&self, field: &str, earlier: &[Self], gaps: &mut Gaps<'_>) {
        gaps.text(format!("{field}.name"), &self.name);
        let unique = earlier.iter().all(|case| case.name != self.name);
        gaps.need(
            unique,
            format!("{field}.name"),
            "another case has this name",
        );
        let facts = format!("{field}.facts");
        gaps.need(!self.facts.is_empty(), facts.as_str(), "nothing listed");
        let complete = !earlier.iter().any(|case| case.contradicts(self));
        gaps.need(complete, facts, "a fact is missing from the map");
        let known = self.happens.is_some();
        gaps.need(known, format!("{field}.happens"), "the result is unknown");
        gaps.text(format!("{field}.observed"), &self.observed);
    }
}

impl ConditionMap {
    pub fn check(&self, field: &str, gaps: &mut Gaps<'_>) {
        let place = format!("{field}.cases");
        let shown = self.cases.iter().any(|case| case.happens == Some(true));
        gaps.need(shown, place.as_str(), "no case where it happens");
        let mut controls = self.cases.iter().filter(|case| case.is_control);
        let held = controls.any(|case| case.happens == Some(false));
        gaps.need(held, place.as_str(), "no control where it does not happen");
        for (i, case) in self.cases.iter().enumerate() {
            case.check(&format!("{place}[{i}]"), &self.cases[..i], gaps);
        }
    }

    /// The facts that turn the problem on or off, sorted.
    #[must_use]
    pub fn switches(&self) -> Vec<Switch> {
        let found: BTreeSet<Switch> = self.pairs().filter_map(|pair| pair.switch()).collect();
        found.into_iter().collect()
    }

    /// The facts that were changed alone at least once and never changed the result, sorted.
    #[must_use]
    pub fn irrelevant(&self) -> Vec<String> {
        let mut flips: BTreeMap<&str, bool> = BTreeMap::new();
        for pair in self.pairs() {
            *flips.entry(pair.fact).or_default() |= pair.switch().is_some();
        }
        let never = flips.into_iter().filter(|(_, flipped)| !flipped);
        never.map(|(fact, _)| fact.to_owned()).collect()
    }

    fn pairs(&self) -> impl Iterator<Item = Pair<'_>> {
        let cases = self.cases.iter().enumerate();
        cases.flat_map(|(i, case)| self.cases[..i].iter().filter_map(|other| case.pair(other)))
    }
}
