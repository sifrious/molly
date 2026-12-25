//! The list of actors: which entries it refuses, and what it reports as missing.

use molly_loop::actors::{
    ActorEntry, ActorFinding, ActorList, DuplicateActor, Entrypoint, EntrypointKind, Mention,
    ProjectFacts,
};
use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::{Citation, Context, CurrentText};
use molly_loop::gaps::Gaps;
use serde_json::{Value, json};

const POLICY: &str = "app/BookingPolicy.php";
const GUIDE: &str = "docs/guide.md";

fn change() -> ChangeRecord {
    ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "1".to_owned(),
        occurred_at: "2026-01-01T00:00:00Z".to_owned(),
        signal: "Booking fails".to_owned(),
        provenance: Provenance {
            recorded_by: "test".to_owned(),
            recorded_at: "2026-01-01T00:00:00Z".to_owned(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .unwrap()
}

fn cite(path: &str, digit: &str) -> Citation {
    Citation::Text {
        path: path.to_owned(),
        symbol: "rule".to_owned(),
        commit: "a".repeat(40),
        sha256: digit.repeat(64),
    }
}

/// The policy and the guide both have the digest `1111...` now.
fn current() -> Vec<CurrentText> {
    let now = |path: &str| CurrentText {
        path: path.to_owned(),
        symbol: "rule".to_owned(),
        sha256: Some("1".repeat(64)),
    };
    vec![now(POLICY), now(GUIDE)]
}

/// A complete entry that nothing is reported about.
fn entry(id: &str, role: &str, variant: Value) -> ActorEntry {
    let mut entry: ActorEntry = serde_json::from_value(json!({
        "id": id,
        "kind": "user",
        "role": role,
        "create_with": "php artisan db:seed --class=ExpiredMemberSeeder",
        "can": ["bookings.index"],
        "cannot": ["bookings.store"],
        "stories": ["story-1"],
        "checked_at": "a".repeat(40),
    }))
    .unwrap();
    entry.variant = serde_json::from_value(variant).unwrap();
    entry.evidence = vec![cite(POLICY, "1")];
    entry
}

fn expired() -> ActorEntry {
    let variant = json!({"subscription": "expired"});
    entry("member.subscription-expired", "member", variant)
}

fn missing(entry: &ActorEntry) -> Vec<String> {
    let (change, current) = (change(), current());
    let mut gaps = Gaps::new(Context {
        change: &change,
        current: &current,
    });
    entry.check("actor", &mut gaps);
    gaps.into_list().into_iter().map(|gap| gap.field).collect()
}

fn findings(entries: Vec<ActorEntry>, facts: &ProjectFacts) -> Vec<ActorFinding> {
    let (change, current) = (change(), current());
    let context = Context {
        change: &change,
        current: &current,
    };
    ActorList::try_from(entries)
        .unwrap()
        .findings(context, facts)
}

fn mention(actor: &str) -> Mention {
    Mention {
        actor: actor.to_owned(),
        path: GUIDE.to_owned(),
    }
}

#[test]
fn a_variant_needs_one_citation_that_holds() {
    let mut variant = expired();
    variant.evidence.push(cite(POLICY, "2"));
    assert!(missing(&variant).is_empty());

    variant.evidence.remove(0);
    assert_eq!(missing(&variant), ["actor.evidence"]);

    variant.evidence.clear();
    assert_eq!(missing(&variant), ["actor.evidence"]);

    variant.variant.clear();
    assert!(missing(&variant).is_empty(), "a role is not a variant");
}

#[test]
fn an_incomplete_entry_is_refused_with_every_field_at_once() {
    let mut bad = entry("", " ", json!({"subscription": ""}));
    bad.checked_at = "main".to_owned();
    bad.evidence.push(cite("../policy.php", "1"));
    bad.cannot.push("bookings.index".to_owned());
    let fields = [
        "actor.id",
        "actor.role",
        "actor.variant",
        "actor.checked_at",
        "actor.evidence[1]",
        "actor.cannot",
    ];
    assert_eq!(missing(&bad), fields);
}

#[test]
fn the_list_refuses_a_second_entry_for_the_same_actor() {
    let mut list = ActorList::default();
    list.add(expired()).unwrap();
    list.add(entry("member", "member", json!({}))).unwrap();

    let id = "member.subscription-expired".to_owned();
    let same_id = entry(&id, "guest", json!({}));
    assert_eq!(list.add(same_id), Err(DuplicateActor::Id(id.clone())));

    let mut same_variant = expired();
    same_variant.id = "member.lapsed".to_owned();
    assert_eq!(list.add(same_variant), Err(DuplicateActor::Variant(id)));
    assert_eq!(list.iter().count(), 2);
}

#[test]
fn the_list_is_written_in_order_and_refuses_duplicates_when_read() {
    let guest = entry("guest", "guest", json!({}));
    let list = ActorList::try_from(vec![expired(), guest.clone()]).unwrap();
    let written = serde_json::to_value(&list).unwrap();
    assert_eq!(written[0]["id"], "guest");
    assert_eq!(written[1]["variant"], json!({"subscription": "expired"}));
    assert_eq!(serde_json::from_value::<ActorList>(written).unwrap(), list);

    let twice = serde_json::to_value([&guest, &guest]).unwrap();
    assert!(serde_json::from_value::<ActorList>(twice).is_err());
}

#[test]
fn an_entry_without_a_command_a_story_or_current_evidence_is_reported() {
    assert!(findings(vec![expired()], &ProjectFacts::default()).is_empty());

    let mut bare = entry("guest", "guest", json!({}));
    bare.create_with = Some(" ".to_owned());
    bare.stories.clear();
    bare.evidence = vec![cite(POLICY, "2"), cite("app/Gone.php", "1")];
    let mut uncited = entry("worker", "worker", json!({}));
    uncited.evidence.clear();
    let recheck = |actor: &str, why: &str| ActorFinding::Recheck {
        actor: actor.to_owned(),
        why: why.to_owned(),
    };
    let actor = "guest".to_owned();
    let expected = [
        ActorFinding::NotCreatable {
            actor: actor.clone(),
        },
        ActorFinding::NoStory { actor },
        recheck("guest", "stale citation: app/BookingPolicy.php rule"),
        recheck("guest", "citation not checked: app/Gone.php rule"),
        recheck("worker", "no citation"),
    ];
    let found = findings(vec![uncited, bare], &ProjectFacts::default());
    assert_eq!(found, expected);
}

#[test]
fn an_entrypoint_that_no_actor_can_use_is_reported_once() {
    let point = |kind, name: &str| Entrypoint {
        kind,
        name: name.to_owned(),
    };
    let refused = point(EntrypointKind::Route, "bookings.store");
    let job = point(EntrypointKind::Job, "SendReminder");
    let used = point(EntrypointKind::Route, "bookings.index");
    let facts = ProjectFacts {
        entrypoints: vec![job.clone(), refused.clone(), used, job.clone()],
        ..ProjectFacts::default()
    };
    let expected = [refused, job].map(|entrypoint| ActorFinding::NoActor { entrypoint });
    assert_eq!(findings(vec![expired()], &facts), expected);
}

#[test]
fn a_documented_actor_needs_an_entry_that_cites_more_than_documentation() {
    let mut auditor = entry("auditor", "auditor", json!({}));
    auditor.evidence = vec![cite(GUIDE, "1")];
    let facts = ProjectFacts {
        mentions: vec![mention("owner"), mention("member"), mention("auditor")],
        ..ProjectFacts::default()
    };
    let expected = ["auditor", "owner"].map(|actor| ActorFinding::NoCode {
        actor: actor.to_owned(),
    });
    assert_eq!(findings(vec![auditor, expired()], &facts), expected);
}
