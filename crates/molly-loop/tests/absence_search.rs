//! What the searches record, and which answer the records allow.

use molly_loop::absence_search::{
    Hit, SearchError, SourceText, TextScope, absence, closed_list, text_search,
};
use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::{Citation, Context, CurrentText};
use molly_loop::gaps::Gaps;
use molly_loop::search::{Absence, Call, Candidate, Control, Existence, Match, Search, SearchKind};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn shop() -> Vec<SourceText> {
    let file = |path: &str, text: &str| SourceText {
        path: path.to_owned(),
        text: text.to_owned(),
    };
    vec![
        file(
            "src/queue.rs",
            "fn add_order() {}\n\n// add_order, then add_order\n",
        ),
        file("src/cart.rs", "fn Add_Order() {}\nfn empty_cart() {}\n"),
        file("assets/icon.SVG", "refund_order"),
        file("assets/.map", "x"),
    ]
}

fn scope() -> TextScope {
    TextScope {
        name: "the shop".to_owned(),
        ..TextScope::default()
    }
}

/// A text search with no results. Its control was found when `control` is in the shop.
fn empty_search(control: &str) -> Search {
    let found = text_search(&shop(), "cancel_order", &scope(), control).unwrap();
    assert_eq!(found.search.results, 0);
    found.search
}

fn other(kind: SearchKind, results: usize) -> Search {
    Search {
        kind,
        results,
        control: Some(Control {
            looked_for: "add_order".to_owned(),
            found: true,
        }),
        ..empty_search("add_order")
    }
}

fn read_as(is: Match) -> Candidate {
    Candidate {
        is,
        citation: Citation::Text {
            path: "src/queue.rs".to_owned(),
            symbol: "add_order".to_owned(),
            commit: COMMIT.to_owned(),
            sha256: "a".repeat(64),
        },
    }
}

fn record(searches: Vec<Search>, call: Option<Call>) -> Absence {
    let behavior = "A shopper cancels an unpaid order and the order leaves the queue";
    absence(behavior, COMMIT, searches, call)
}

fn answer(searches: Vec<Search>) -> Existence {
    record(searches, Some(Call::MissingBehavior)).existence()
}

/// The fields that `check` lists when `add_order` still has the digest `a...`.
fn missing(record: &Absence) -> Vec<String> {
    let change = ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "1".to_owned(),
        occurred_at: "2026-01-01T00:00:00Z".to_owned(),
        signal: "Let a shopper cancel an order".to_owned(),
        provenance: Provenance {
            recorded_by: "test".to_owned(),
            recorded_at: "2026-01-01T00:00:00Z".to_owned(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .unwrap();
    let current = [CurrentText {
        path: "src/queue.rs".to_owned(),
        symbol: "add_order".to_owned(),
        sha256: Some("a".repeat(64)),
    }];
    let mut gaps = Gaps::new(Context {
        change: &change,
        current: &current,
    });
    record.check("absence", &mut gaps);
    gaps.into_list().into_iter().map(|gap| gap.field).collect()
}

#[test]
fn text_search_gives_one_sorted_hit_for_each_matching_line() {
    let hit = |path: &str, line| Hit {
        path: path.to_owned(),
        line,
    };
    let exact = text_search(&shop(), " add_order ", &scope(), "empty_cart").unwrap();
    assert_eq!(exact.hits, [hit("src/queue.rs", 1), hit("src/queue.rs", 3)]);
    assert_eq!(exact.search.results, 2);
    assert_eq!(exact.search.query, "add_order");
    assert!(exact.search.candidates.is_empty());

    let ignore_case = TextScope {
        ignore_case: true,
        ..scope()
    };
    let any = text_search(&shop(), "ADD_order", &ignore_case, "empty_cart").unwrap();
    assert_eq!(any.hits[0], hit("src/cart.rs", 1));
    assert_eq!(any.search.results, 3);
    assert_ne!(any.search.tool, exact.search.tool);
}

#[test]
fn words_are_literal_and_not_a_pattern() {
    let found = text_search(&shop(), "add.order", &scope(), "add_order").unwrap();
    assert_eq!(found.search.results, 0);
}

#[test]
fn skipped_files_are_listed_and_hide_the_control_too() {
    let scope = TextScope {
        skip_types: vec![".svg".to_owned(), "map".to_owned(), String::new()],
        ..scope()
    };
    let found = text_search(&shop(), "cancel_order", &scope, "refund_order").unwrap();
    assert_eq!(found.search.cannot_see, ["assets/.map", "assets/icon.SVG"]);
    assert!(!found.search.control_held());
}

#[test]
fn a_query_that_can_show_nothing_is_refused() {
    use SearchError::{ControlIsWanted, Empty, LineBreak};
    let run = |words, control| text_search(&shop(), words, &scope(), control).unwrap_err();
    assert_eq!(run(" ", "add_order"), Empty("words"));
    assert_eq!(run("cancel_order", ""), Empty("control"));
    assert_eq!(run("cancel\norder", "add_order"), LineBreak("words"));
    assert_eq!(run("cancel_order", "add\norder"), LineBreak("control"));
    assert_eq!(run("add_order", " Add_Order"), ControlIsWanted);

    let unnamed = text_search(&shop(), "a", &TextScope::default(), "b");
    assert_eq!(unnamed.unwrap_err(), Empty("scope"));
    let list = |wanted, control| closed_list("states", &["open"], wanted, control).unwrap_err();
    assert_eq!(list("", "open"), Empty("words"));
    assert_eq!(list("open", "open"), ControlIsWanted);
}

#[test]
fn a_closed_list_matches_whole_entries() {
    let states = ["open", "paid in full"];
    let missing = closed_list("order states", &states, "paid", "open").unwrap();
    assert_eq!((missing.results, missing.control_held()), (0, true));
    assert_eq!(answer(vec![missing]), Existence::Absent);

    let there = closed_list("order states", &states, "open", "paid in full").unwrap();
    assert_eq!(there.results, 1);
    let missed = closed_list("order states", &states, "late", "paid").unwrap();
    assert_eq!(answer(vec![missed]), Existence::Unknown);
}

#[test]
fn an_empty_search_shows_absence_only_when_it_found_its_control() {
    let held = record(vec![empty_search("add_order")], Some(Call::MissingBehavior));
    assert_eq!(held.existence(), Existence::Absent);
    assert!(held.allows_new_code());
    assert_eq!(missing(&held), Vec::<String>::new());

    let missed = record(
        vec![empty_search("no_such_name")],
        Some(Call::MissingBehavior),
    );
    assert_eq!(missed.existence(), Existence::Unknown);
    assert!(!missed.allows_new_code());
    assert_eq!(missing(&missed), ["absence"]);

    let uncontrolled = Search {
        control: None,
        ..empty_search("add_order")
    };
    assert_eq!(answer(vec![uncontrolled]), Existence::Unknown);
    assert_eq!(answer(Vec::new()), Existence::Unknown);
}

#[test]
fn hits_that_nobody_read_leave_the_answer_unknown() {
    let mut search = text_search(&shop(), "add_order", &scope(), "empty_cart")
        .unwrap()
        .search;
    search.candidates = vec![read_as(Match::Different)];
    assert_eq!(answer(vec![search.clone()]), Existence::Unknown);
    let unread_elsewhere = vec![empty_search("add_order"), search.clone()];
    assert_eq!(answer(unread_elsewhere), Existence::Unknown);

    let mut second = read_as(Match::Different);
    if let Citation::Text { symbol, .. } = &mut second.citation {
        *symbol = "comment on add_order".to_owned();
    }
    search.candidates.push(second);
    assert_eq!(answer(vec![search.clone()]), Existence::Absent);
    search.candidates[1].is = Match::Partial;
    let partly = record(vec![search], Some(Call::MissingBehavior));
    assert_eq!(partly.existence(), Existence::PartlyExists);
    assert!(partly.allows_new_code());
}

#[test]
fn a_graph_or_semantic_search_alone_never_shows_absence() {
    for kind in [SearchKind::Graph, SearchKind::Semantic] {
        assert_eq!(answer(vec![other(kind, 0)]), Existence::Unknown);
    }
    let both = vec![other(SearchKind::Graph, 0), other(SearchKind::Semantic, 0)];
    assert_eq!(answer(both), Existence::Unknown);
    let history = vec![other(SearchKind::History, 0)];
    assert_eq!(answer(history), Existence::Absent);
}

#[test]
fn a_semantic_candidate_overturns_absent() {
    let mut semantic = other(SearchKind::Semantic, 5);
    semantic.control = None;
    semantic.candidates = vec![read_as(Match::Same)];
    let found = record(
        vec![empty_search("add_order"), semantic],
        Some(Call::MissingBehavior),
    );
    assert_eq!(found.existence(), Existence::Exists);
    assert!(!found.allows_new_code());
}

#[test]
fn a_call_that_could_not_start_leaves_the_answer_unknown() {
    let with = |call| record(vec![empty_search("add_order")], call).existence();
    assert_eq!(with(Some(Call::BootstrapError)), Existence::Unknown);
    assert_eq!(with(Some(Call::Worked)), Existence::Exists);
}

#[test]
fn check_lists_the_commit_the_behavior_and_a_stale_citation_together() {
    let mut search = other(SearchKind::Semantic, 1);
    let mut stale = read_as(Match::Same);
    if let Citation::Text { sha256, .. } = &mut stale.citation {
        *sha256 = "b".repeat(64);
    }
    search.candidates = vec![stale];
    let fields = missing(&absence("", "main", vec![search], None));
    let expected = [
        "absence.behavior",
        "absence.commit",
        "absence.searches[0].candidates",
    ];
    assert_eq!(fields, expected);
}
