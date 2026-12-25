//! Insights are saved only with evidence and a link, and are found again through that link.

use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::{Citation, Claim, Context};
use molly_loop::insight::{Insight, Insights, Link};
use serde_json::json;

const SIGNAL: &str = "The shop charged me twice after one click.";

fn change() -> ChangeRecord {
    ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "order-1".to_owned(),
        occurred_at: "2026-01-02T03:04:05Z".to_owned(),
        signal: SIGNAL.to_owned(),
        provenance: Provenance {
            recorded_by: "test".to_owned(),
            recorded_at: "2026-01-02T03:04:06Z".to_owned(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .unwrap()
}

fn context(change: &ChangeRecord) -> Context<'_> {
    Context {
        change,
        current: &[],
    }
}

fn code(path: &str, symbol: &str) -> Link {
    Link::Code {
        path: path.to_owned(),
        symbol: symbol.to_owned(),
    }
}

fn situation(text: &str) -> Link {
    Link::Situation {
        text: text.to_owned(),
    }
}

fn insight(text: &str, link: Link) -> Insight {
    Insight {
        text: text.to_owned(),
        evidence: Claim::Observed {
            text: "One click made two charges.".to_owned(),
            citations: vec![Citation::Signal {
                change: change().id().to_owned(),
                quote: "charged me twice".to_owned(),
            }],
        },
        applies_to: vec![link],
        still_holds: true,
    }
}

fn save(store: &mut Insights, insight: Insight) -> Vec<String> {
    let change = change();
    let refused = store.save(insight, context(&change)).err();
    let missing = refused.unwrap_or_default().into_iter();
    missing.map(|missing| missing.field).collect()
}

fn texts(found: &[&Insight]) -> Vec<String> {
    found.iter().map(|insight| insight.text.clone()).collect()
}

#[test]
fn an_empty_insight_is_refused_with_every_gap_and_not_saved() {
    let mut store = Insights::default();
    let empty: Insight = serde_json::from_value(json!({})).unwrap();
    let fields = save(&mut store, empty);
    assert_eq!(
        fields,
        ["insight.text", "insight.evidence", "insight.applies_to"]
    );
    assert_eq!(store, Insights::default());
}

#[test]
fn an_assumption_is_no_evidence() {
    let mut guess = insight("Orders repeat.", situation("two clicks"));
    guess.evidence = Claim::Assumed {
        text: "Probably the queue.".to_owned(),
    };
    let fields = save(&mut Insights::default(), guess);
    assert_eq!(fields, ["insight.evidence"]);
}

#[test]
fn an_insight_has_at_most_two_sentences() {
    let refused = |text: &str| {
        let fields = save(&mut Insights::default(), insight(text, situation("retry")));
        fields == ["insight.text"]
    };
    assert!(!refused("Read src/queue.rs v1.2 first. (It retries!)"));
    assert!(!refused("Is it \"done?\" It is not"));
    assert!(refused("It retries. It waits. It stops."));
    assert!(refused("It \"retries.\" It waits. It stops"));
}

#[test]
fn one_usable_link_is_enough_and_an_unusable_one_is_not() {
    let unusable = [
        code("/src/queue.rs", "push"),
        code("src/../queue.rs", "push"),
        code("src/queue.rs", " "),
        situation(" ... "),
    ];
    for link in unusable {
        let mut linked = insight("Orders repeat.", link);
        let fields = save(&mut Insights::default(), linked.clone());
        assert_eq!(fields, ["insight.applies_to"], "{:?}", linked.applies_to);
        linked.applies_to.push(code("src/queue.rs", "push"));
        assert!(save(&mut Insights::default(), linked).is_empty());
    }
}

#[test]
fn code_is_found_by_exact_path_and_symbol_in_saved_order() {
    let mut store = Insights::default();
    for text in ["Second letter first.", "A later one."] {
        assert!(save(&mut store, insight(text, code("src/queue.rs", "push"))).is_empty());
    }
    let found = texts(&store.find_code("src/queue.rs", "push"));
    assert_eq!(found, ["Second letter first.", "A later one."]);
    assert!(store.find_code("src/queue.rs", "pop").is_empty());
    assert!(store.find_code("src/shop.rs", "push").is_empty());
}

#[test]
fn a_situation_is_found_when_one_link_has_every_whole_word() {
    let mut store = Insights::default();
    let mut clicks = insight("Look twice.", situation("A button is clicked, twice."));
    clicks.applies_to.push(situation("The order is late"));
    assert!(save(&mut store, clicks).is_empty());

    assert_eq!(store.find_situation("TWICE button").len(), 1);
    for miss in ["button missing", "button late", "click", "look", " ,"] {
        assert!(store.find_situation(miss).is_empty(), "{miss}");
    }
}

#[test]
fn an_insight_that_no_longer_holds_is_kept_but_not_found() {
    let mut store = Insights::default();
    let mut old = insight("Orders repeat.", code("src/queue.rs", "push"));
    old.applies_to.push(situation("two clicks"));
    old.still_holds = false;
    assert!(save(&mut store, old).is_empty());
    assert_ne!(store, Insights::default());
    assert!(store.find_code("src/queue.rs", "push").is_empty());
    assert!(store.find_situation("two clicks").is_empty());
}

#[test]
fn an_exact_repeat_is_saved_once_and_the_store_is_a_plain_list() {
    let mut store = Insights::default();
    let first = insight("Orders repeat.", code("src/queue.rs", "push"));
    assert!(save(&mut store, first.clone()).is_empty());
    assert!(save(&mut store, first).is_empty());

    let stored = serde_json::to_value(&store).unwrap();
    assert_eq!(stored.as_array().unwrap().len(), 1);
    let link = json!([{"kind": "code", "path": "src/queue.rs", "symbol": "push"}]);
    assert_eq!(stored[0]["applies_to"], link);
    assert_eq!(serde_json::from_value::<Insights>(stored).unwrap(), store);
}
