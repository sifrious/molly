//! A small shop: an expectation about orders, and the stories under it.

use molly_loop::actor::{Actor, ActorKind};
use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::{Citation, Claim, Context, CurrentText};
use molly_loop::expectations::{
    Assessment, CitedCode, Expectation, ExpectationStore, Reason, Standing, Status, Story, TestPlan,
};
use molly_loop::gaps::Gaps;

const ID: &str = "order-reply";

fn plan() -> TestPlan {
    TestPlan {
        set_up: "one open order".into(),
        action: "place it again".into(),
        see: "already placed".into(),
        must_not_happen: "a second order".into(),
        control: "the first order is placed".into(),
        break_by: "restore the old reply".into(),
        level: "feature test".into(),
        seen_to_fail: true,
    }
}

fn story(id: &str, actor: &str, status: Status) -> Story {
    Story {
        id: id.into(),
        actor: actor.into(),
        place: "order page".into(),
        trigger: "click Order".into(),
        condition: "the order is open".into(),
        result: "reads that it is already placed".into(),
        boundary: "no second order".into(),
        motive: Claim::default(),
        expectations: [ID.to_owned()].into(),
        tests: [(format!("test_{id}"), plan())].into(),
        status,
    }
}

fn store(stories: Vec<Story>) -> ExpectationStore {
    let expectation = Expectation {
        id: ID.into(),
        text: "a buyer learns whether an order was added".into(),
        participants: ["buyer".to_owned()].into(),
        code: [CitedCode {
            path: "src/order.rs".into(),
            symbol: "place".into(),
            sha256: "a".repeat(64),
        }]
        .into(),
        stories: stories.iter().map(|story| story.id.clone()).collect(),
        ..Expectation::default()
    };
    ExpectationStore {
        stories: stories.into_iter().map(|s| (s.id.clone(), s)).collect(),
        expectations: [(ID.to_owned(), expectation)].into(),
    }
}

fn now(sha256: Option<String>) -> Vec<CurrentText> {
    vec![CurrentText {
        path: "src/order.rs".into(),
        symbol: "place".into(),
        sha256,
    }]
}

fn missing(store: &ExpectationStore, current: &[CurrentText]) -> Vec<String> {
    let change = ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "1".into(),
        occurred_at: "2026-01-01T00:00:00Z".into(),
        signal: "ordered twice".into(),
        provenance: Provenance {
            recorded_by: "test".into(),
            recorded_at: "2026-01-01T00:00:00Z".into(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .unwrap();
    let mut gaps = Gaps::new(Context {
        change: &change,
        current,
    });
    store.check("store", &mut gaps);
    gaps.into_list().into_iter().map(|gap| gap.field).collect()
}

fn expectation(store: &mut ExpectationStore) -> &mut Expectation {
    store.expectations.get_mut(ID).unwrap()
}

#[test]
fn the_assessment_follows_from_the_stories() {
    use Status::{Fails, NotVerified, Verified};
    for (statuses, expected) in [
        (vec![], Assessment::Unknown),
        (vec![Verified, Verified], Assessment::Supported),
        (vec![Verified, NotVerified], Assessment::Unknown),
        (vec![Verified, NotVerified, Fails], Assessment::Contradicted),
    ] {
        let stories = statuses.iter().enumerate();
        let stories = stories.map(|(i, status)| story(&format!("s{i}"), "buyer", *status));
        let mut store = store(stories.collect());
        expectation(&mut store).assessment = Assessment::Supported;
        assert_eq!(store.assess(ID), Some(expected), "{statuses:?}");
    }
    assert_eq!(store(vec![]).assess("other"), None);
}

#[test]
fn a_verified_story_needs_tests_that_were_all_seen_to_fail() {
    let mut unproven = story("s", "buyer", Status::Verified);
    let plan = TestPlan {
        seen_to_fail: false,
        ..plan()
    };
    unproven.tests.insert("test_other".into(), plan);
    let mut untested = story("s", "buyer", Status::Verified);
    untested.tests.clear();
    for story in [unproven, untested] {
        let store = store(vec![story]);
        assert_eq!(store.assess(ID), Some(Assessment::Unknown));
        assert_eq!(store.can_do()["buyer"][0].status, Status::NotVerified);
        assert_eq!(missing(&store, &[]), ["store.stories[s].status"]);
    }
}

#[test]
fn a_link_on_one_side_still_counts_and_is_reported() {
    let mut one_sided = store(vec![story("a", "buyer", Status::Verified)]);
    let failing = story("b", "buyer", Status::Fails);
    one_sided.stories.insert("b".into(), failing);
    assert_eq!(one_sided.assess(ID), Some(Assessment::Contradicted));
    assert_eq!(missing(&one_sided, &[]), ["store.stories[b].expectations"]);

    let mut dangling = store(vec![story("a", "buyer", Status::Verified)]);
    expectation(&mut dangling).stories.insert("gone".into());
    assert_eq!(dangling.assess(ID), Some(Assessment::Unknown));
    let field = format!("store.expectations[{ID}].stories");
    assert_eq!(missing(&dangling, &[]), [field]);
}

#[test]
fn a_recheck_names_what_changed_since_the_assessment() {
    let mut store = store(vec![story("a", "buyer", Status::Verified)]);
    let same = now(Some("a".repeat(64)));
    let tests = ["test_a".to_owned(), "test_b".to_owned()];
    let added = |story: &str| Reason::StoryAdded(story.into());
    assert_eq!(store.needs_recheck(&same, &tests)[0].reasons, [added("a")]);

    let commit = "c".repeat(40);
    let recorded = store.record_assessment(ID, &commit);
    assert_eq!(recorded, Some(Assessment::Supported));
    let saved = &store.expectations[ID];
    assert_eq!(saved.assessment, Assessment::Supported);
    assert_eq!(saved.assessed_at, Some(commit));
    assert_eq!(missing(&store, &[]), [""; 0]);
    assert_eq!(store.needs_recheck(&same, &tests), []);

    let cited = || "src/order.rs place".to_owned();
    for (current, reason) in [
        (now(Some("b".repeat(64))), Reason::CodeChanged(cited())),
        (now(None), Reason::CodeGone(cited())),
        (vec![], Reason::Unchecked(cited())),
    ] {
        assert_eq!(store.needs_recheck(&current, &tests)[0].reasons, [reason]);
    }

    let new = story("b", "buyer", Status::NotVerified);
    store.stories.insert("b".into(), new);
    let test_missing = Reason::TestMissing("test_a".into());
    let found = store.needs_recheck(&same, &tests[1..]);
    assert_eq!(found[0].expectation, ID);
    assert_eq!(found[0].reasons, [test_missing, added("b")]);
}

#[test]
fn only_a_named_person_makes_an_obligation() {
    let actor = |kind, name: &str| {
        let name = name.into();
        Some(Actor { kind, name })
    };
    let mut store = store(vec![story("a", "buyer", Status::NotVerified)]);
    assert_eq!(expectation(&mut store).standing(), Standing::Proposed);
    assert_eq!(missing(&store, &[]), [""; 0]);
    for nobody in [
        actor(ActorKind::Agent, "helper"),
        actor(ActorKind::Person, " "),
    ] {
        expectation(&mut store).confirmed_by = nobody;
        assert_eq!(expectation(&mut store).standing(), Standing::Proposed);
        let field = format!("store.expectations[{ID}].confirmed_by");
        assert_eq!(missing(&store, &[]), [field]);
    }
    expectation(&mut store).confirmed_by = actor(ActorKind::Person, "shop owner");
    assert_eq!(expectation(&mut store).standing(), Standing::Obligation);
}

#[test]
fn code_is_not_the_authority_for_itself() {
    let mut store = store(vec![story("a", "buyer", Status::NotVerified)]);
    let cite = |symbol: &str| Citation::Text {
        path: "src/order.rs".into(),
        symbol: symbol.into(),
        commit: "c".repeat(40),
        sha256: "a".repeat(64),
    };
    let mut current = now(Some("a".repeat(64)));
    current.push(CurrentText {
        symbol: "rule".into(),
        ..current[0].clone()
    });
    expectation(&mut store).oracle = vec![cite("rule"), cite("place")];
    let field = format!("store.expectations[{ID}].oracle[1]");
    assert_eq!(missing(&store, &current), [field]);
}

#[test]
fn an_assessment_edited_by_hand_is_refused() {
    let mut store = store(vec![story("a", "buyer", Status::NotVerified)]);
    expectation(&mut store).assessment = Assessment::Supported;
    let field = format!("store.expectations[{ID}].assessment");
    assert_eq!(missing(&store, &[]), [field]);

    store.record_assessment(ID, "main");
    let field = format!("store.expectations[{ID}].history[0].commit");
    assert_eq!(missing(&store, &[]), [field]);
}

#[test]
fn an_incomplete_record_loads_and_every_gap_is_listed() {
    let json = r#"{"stories":{"a":{"tests":{"t":{}}}},"expectations":{"e":{}}}"#;
    let store: ExpectationStore = serde_json::from_str(json).unwrap();
    let mut expected: Vec<String> = [
        "id",
        "actor",
        "place",
        "trigger",
        "condition",
        "result",
        "boundary",
        "expectations",
        "tests[t].set_up",
        "tests[t].action",
        "tests[t].see",
        "tests[t].must_not_happen",
        "tests[t].control",
        "tests[t].break_by",
        "tests[t].level",
        "id",
    ]
    .map(|name| format!("store.stories[a].{name}"))
    .into();
    expected.extend(
        ["id", "text", "participants", "stories", "id"]
            .map(|name| format!("store.expectations[e].{name}")),
    );
    assert_eq!(missing(&store, &[]), expected);
    assert!(serde_json::from_str::<ExpectationStore>(r#"{"story":{}}"#).is_err());
}

#[test]
fn abilities_and_json_do_not_depend_on_the_order_of_entry() {
    let stories = || {
        vec![
            story("b", "buyer", Status::Fails),
            story("c", "agent", Status::Verified),
            story("a", "buyer", Status::Verified),
        ]
    };
    let forward = store(stories());
    let backward = store(stories().into_iter().rev().collect());
    let json = serde_json::to_string(&forward).unwrap();
    assert_eq!(json, serde_json::to_string(&backward).unwrap());
    let loaded: ExpectationStore = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded, forward);

    let can_do = forward.can_do();
    let actors: Vec<&String> = can_do.keys().collect();
    assert_eq!(actors, ["agent", "buyer"]);
    let buyer = can_do["buyer"].iter();
    let buyer: Vec<_> = buyer.map(|a| (a.story.as_str(), a.status)).collect();
    assert_eq!(buyer, [("a", Status::Verified), ("b", Status::Fails)]);
}
