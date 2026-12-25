//! Repeated runs and the condition map, with an invented print queue as the example.

use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::Context;
use molly_loop::gaps::Gaps;
use molly_loop::repeat::{Case, ConditionMap, Runs, Switch, repeat};

fn case(name: &str, facts: &[(&str, &str)], happens: Option<bool>) -> Case {
    let facts = facts.iter().map(|(k, v)| ((*k).into(), (*v).into()));
    Case {
        name: name.into(),
        facts: facts.collect(),
        happens,
        observed: "the reply says that a job was added".into(),
        is_control: happens == Some(false),
    }
}

/// The problem happens only while the first job waits. The color changes nothing.
fn queue() -> ConditionMap {
    let waits = [("color", "red"), ("first_job", "waits")];
    let done = [("color", "red"), ("first_job", "done")];
    let blue = [("color", "blue"), ("first_job", "waits")];
    ConditionMap {
        cases: vec![
            case("add again", &waits, Some(true)),
            case("add after it is printed", &done, Some(false)),
            case("add again in blue", &blue, Some(true)),
        ],
    }
}

fn switch(fact: &str, happens_when: &str, not_when: &str) -> Switch {
    Switch {
        fact: fact.into(),
        happens_when: happens_when.into(),
        not_when: not_when.into(),
    }
}

fn gaps_of(map: &ConditionMap) -> Vec<String> {
    let change = ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "1".into(),
        occurred_at: "2026-01-02T03:04:05Z".into(),
        signal: "The queue adds nothing".into(),
        provenance: Provenance {
            recorded_by: "test".into(),
            recorded_at: "2026-01-02T03:04:05Z".into(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .unwrap();
    let mut gaps = Gaps::new(Context {
        change: &change,
        current: &[],
    });
    map.check("map", &mut gaps);
    gaps.into_list().iter().map(ToString::to_string).collect()
}

#[test]
fn every_run_is_made_and_counted() {
    let mut calls = 0;
    let runs = repeat(10, || {
        calls += 1;
        calls % 3 != 0
    });
    assert_eq!(calls, 10);
    let expected = Runs {
        passed: 7,
        failed: 3,
    };
    assert_eq!(runs, expected);
    assert_eq!(runs.total(), 10);
}

#[test]
fn a_rate_is_always_failed_always_passed_or_flaky_and_zero_runs_are_none_of_them() {
    let says = |passed, failed| {
        let runs = Runs { passed, failed };
        (runs.always_failed(), runs.always_passed(), runs.is_flaky())
    };
    assert_eq!(says(0, 10), (true, false, false));
    assert_eq!(says(10, 0), (false, true, false));
    assert_eq!(says(9, 1), (false, false, true));
    assert_eq!(says(0, 0), (false, false, false));
    assert_eq!(repeat(0, || true), Runs::default());
}

#[test]
fn a_complete_map_names_the_switch_and_the_irrelevant_fact_in_any_case_order() {
    let mut map = queue();
    for _ in 0..2 {
        assert_eq!(gaps_of(&map), Vec::<String>::new());
        assert_eq!(map.switches(), [switch("first_job", "waits", "done")]);
        assert_eq!(map.irrelevant(), ["color"]);
        map.cases.reverse();
    }
}

#[test]
fn a_fact_that_flips_the_result_only_once_is_a_switch_and_not_irrelevant() {
    let mut map = queue();
    let blue_done = [("color", "blue"), ("first_job", "done")];
    map.cases
        .push(case("blue and printed", &blue_done, Some(true)));
    let expected = [
        switch("color", "blue", "red"),
        switch("first_job", "waits", "done"),
    ];
    assert_eq!(map.switches(), expected);
    assert_eq!(map.irrelevant(), Vec::<String>::new());
}

#[test]
fn the_same_switch_found_by_two_pairs_is_listed_once() {
    let mut map = queue();
    let blue_done = [("color", "blue"), ("first_job", "done")];
    map.cases
        .push(case("blue and printed", &blue_done, Some(false)));
    assert_eq!(map.switches(), [switch("first_job", "waits", "done")]);
}

#[test]
fn cases_that_cannot_be_compared_show_nothing() {
    let first = case("first", &[("a", "1"), ("b", "1")], Some(true));
    let others = [
        case("two facts differ", &[("a", "2"), ("b", "2")], Some(false)),
        case("a fact is not recorded", &[("a", "1")], Some(false)),
        case("the result is unknown", &[("a", "2"), ("b", "1")], None),
    ];
    for other in others {
        let name = other.name.clone();
        let map = ConditionMap {
            cases: vec![first.clone(), other],
        };
        assert_eq!(map.switches(), [], "{name}");
        assert_eq!(map.irrelevant(), Vec::<String>::new(), "{name}");
    }
}

#[test]
fn an_empty_record_loads_and_is_refused_with_everything_it_lacks() {
    let map: ConditionMap = serde_json::from_str(r#"{"cases": [{}]}"#).unwrap();
    let expected = [
        "missing: map.cases (no case where it happens)",
        "missing: map.cases (no control where it does not happen)",
        "missing: map.cases[0].name (empty)",
        "missing: map.cases[0].facts (nothing listed)",
        "missing: map.cases[0].happens (the result is unknown)",
        "missing: map.cases[0].observed (empty)",
    ];
    assert_eq!(gaps_of(&map), expected);
}

#[test]
fn a_case_without_the_problem_counts_as_a_control_only_when_marked() {
    let mut map = queue();
    map.cases[1].is_control = false;
    map.cases[0].is_control = true;
    let expected = ["missing: map.cases (no control where it does not happen)"];
    assert_eq!(gaps_of(&map), expected);
}

#[test]
fn a_repeated_name_and_a_contradiction_are_refused() {
    let mut map = queue();
    map.cases[2].name = map.cases[0].name.clone();
    map.cases[2].facts = map.cases[1].facts.clone();
    let expected = [
        "missing: map.cases[2].name (another case has this name)",
        "missing: map.cases[2].facts (a fact is missing from the map)",
    ];
    assert_eq!(gaps_of(&map), expected);
}
