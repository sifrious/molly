//! The manifest of captures and its environment.

use molly_loop::change::{Arrival, ChangeRecord, Provenance, Source};
use molly_loop::claim::Context;
use molly_loop::gaps::Gaps;
use molly_loop::manifest::{
    Capture, CaptureKind, Environment, Level, Manifest, compare, same_setup,
};
use std::collections::BTreeMap;

fn missing(manifest: &Manifest) -> Vec<String> {
    let change = ChangeRecord::new(Arrival {
        source: Source::Prompt,
        source_id: "1".to_owned(),
        occurred_at: "2026-01-05T10:00:00Z".to_owned(),
        signal: "The second order is not queued.".to_owned(),
        provenance: Provenance {
            recorded_by: "test".to_owned(),
            recorded_at: "2026-01-05T10:00:00Z".to_owned(),
            command_id: None,
            locator: None,
        },
        parent: None,
    })
    .expect("a valid change");
    let mut gaps = Gaps::new(Context {
        change: &change,
        current: &[],
    });
    manifest.check("m", &mut gaps);
    gaps.into_list().iter().map(ToString::to_string).collect()
}

fn capture(case: &str, kind: CaptureKind, is_control: bool) -> Capture {
    Capture {
        case: case.to_owned(),
        kind: Some(kind),
        is_control,
        path: format!("evidence/{case}.png"),
        sha256: "a".repeat(64),
        description: "The reply and the number of jobs".to_owned(),
        story: None,
        checked_for_secrets: true,
    }
}

fn map(key: &str, value: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(key.to_owned(), value.to_owned())])
}

fn manifest() -> Manifest {
    Manifest {
        environment: Environment {
            commit: "1".repeat(40),
            level: Some(Level::LocalRealParts),
            versions: map("shop", "2.1"),
            configuration: map("QUEUE_DRIVER", "database"),
            seed_data: "One open order".to_owned(),
            actor: "clerk".to_owned(),
            device: None,
            replay_command: "shop order start 1".to_owned(),
            secrets: vec!["API_KEY".to_owned(), "MAIL_KEY".to_owned()],
            differs_from_real: vec!["No worker runs".to_owned(), "One order".to_owned()],
        },
        captures: vec![
            capture("second start", CaptureKind::Screenshot, false),
            capture("first start", CaptureKind::Screenshot, true),
        ],
    }
}

#[test]
fn a_complete_manifest_passes() {
    assert_eq!(missing(&manifest()), Vec::<String>::new());
}

#[test]
fn an_empty_manifest_loads_and_lists_every_missing_field() {
    let empty: Manifest = serde_json::from_str("{}").expect("an incomplete record loads");
    assert_eq!(
        missing(&empty),
        [
            "missing: m.environment.commit (not a full commit id)",
            "missing: m.environment.level (not given)",
            "missing: m.environment.versions (nothing listed)",
            "missing: m.environment.configuration (nothing listed)",
            "missing: m.environment.seed_data (empty)",
            "missing: m.environment.actor (empty)",
            "missing: m.environment.replay_command (empty)",
            "missing: m.environment.differs_from_real (nothing listed)",
            "missing: m.captures (no capture of the case itself)",
            "missing: m.captures (no capture of a control)",
        ]
    );
}

#[test]
fn a_secret_is_refused_without_repeating_its_value() {
    let mut leaked = manifest();
    leaked.environment.configuration = map("API_KEY", "hunter2");
    leaked.environment.secrets.push("TOKEN=hunter2".to_owned());
    assert_eq!(
        missing(&leaked),
        [
            "missing: m.environment.secrets[2] (give the name without a value)",
            "missing: m.environment.configuration.API_KEY (a secret is named and never stored)",
        ]
    );
}

#[test]
fn only_production_needs_no_difference_from_the_real_one() {
    let mut run = manifest();
    run.environment.differs_from_real.clear();
    assert_eq!(missing(&run).len(), 1);
    run.environment.level = Some(Level::ProductionReadOnly);
    assert_eq!(missing(&run), Vec::<String>::new());
}

#[test]
fn an_optional_or_listed_text_cannot_be_blank() {
    let mut run = manifest();
    run.environment.device = Some(" ".to_owned());
    run.environment.versions = map("shop", "");
    run.environment.differs_from_real = vec![String::new()];
    run.captures[0].story = Some(String::new());
    assert_eq!(
        missing(&run),
        [
            "missing: m.environment.versions.shop (empty)",
            "missing: m.environment.device (empty)",
            "missing: m.environment.differs_from_real (empty)",
            "missing: m.captures[0].story (empty)",
        ]
    );
}

#[test]
fn a_bad_capture_is_refused_field_by_field() {
    let mut run = manifest();
    run.captures.push(Capture {
        path: "/tmp/shot.png".to_owned(),
        sha256: "A".repeat(64),
        ..Capture::default()
    });
    assert_eq!(
        missing(&run),
        [
            "missing: m.captures[2].case (empty)",
            "missing: m.captures[2].kind (not given)",
            "missing: m.captures[2].path (not a path from the top of the repository)",
            "missing: m.captures[2].sha256 (not a SHA-256)",
            "missing: m.captures[2].description (empty)",
            "missing: m.captures[2].checked_for_secrets (not checked for personal data and secrets)",
        ]
    );
}

#[test]
fn a_case_has_one_capture_of_each_kind() {
    let mut run = manifest();
    run.captures
        .push(capture("second start", CaptureKind::State, false));
    assert_eq!(missing(&run), Vec::<String>::new());
    run.captures
        .push(capture("second start", CaptureKind::State, false));
    assert_eq!(
        missing(&run),
        ["missing: m.captures[3] (the case already has a capture of this kind)"]
    );
}

#[test]
fn compare_pairs_by_case_and_kind_and_shows_what_is_missing() {
    let before = manifest();
    let mut after = manifest();
    after.captures[0].kind = Some(CaptureKind::State);
    after.captures[1].sha256 = "b".repeat(64);

    let pairs = compare(&before, &after);
    let shown: Vec<_> = pairs
        .iter()
        .map(|p| (p.case.as_str(), p.kind, p.before.as_ref(), p.after.as_ref()))
        .collect();
    let (shot, state) = (Some(CaptureKind::Screenshot), Some(CaptureKind::State));
    let (old, new) = (&before.captures, &after.captures);
    assert_eq!(
        shown,
        [
            ("first start", shot, Some(&old[1]), Some(&new[1])),
            ("second start", shot, Some(&old[0]), None),
            ("second start", state, None, Some(&new[0])),
        ]
    );
}

#[test]
fn the_setup_ignores_the_commit_and_the_fingerprint_does_not() {
    let before = manifest();
    let mut after = manifest();
    after.environment.secrets.reverse();
    after.environment.differs_from_real.reverse();
    assert_eq!(before.environment.sha256(), after.environment.sha256());

    after.environment.commit = "2".repeat(40);
    assert!(same_setup(&before, &after));
    assert_ne!(before.environment.sha256(), after.environment.sha256());

    after.environment.configuration = map("QUEUE_DRIVER", "sync");
    assert!(!same_setup(&before, &after));
}
