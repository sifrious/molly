//! `GitStatus` against `src/Complexity/Support/GitStatus.php` on main. The panel and Pest tests
//! pin these exact strings.

use molly_complexity::GitStatus;

const ALL: [GitStatus; 4] = [
    GitStatus::Ok,
    GitStatus::NotFound,
    GitStatus::NotARepo,
    GitStatus::NoCommits,
];

#[test]
fn values_match_php() {
    assert_eq!(GitStatus::Ok.as_str(), "ok");
    assert_eq!(GitStatus::NotFound.as_str(), "git-not-found");
    assert_eq!(GitStatus::NotARepo.as_str(), "not-a-repo");
    assert_eq!(GitStatus::NoCommits.as_str(), "no-commits");
}

#[test]
fn skip_reasons_match_php() {
    assert_eq!(GitStatus::Ok.skip_reason(), None);
    assert_eq!(
        GitStatus::NotFound.skip_reason(),
        Some("git binary not available")
    );
    assert_eq!(
        GitStatus::NotARepo.skip_reason(),
        Some("not a git repository (git rev-parse failed)")
    );
    assert_eq!(
        GitStatus::NoCommits.skip_reason(),
        Some("no commit history")
    );
}

#[test]
fn values_round_trip() {
    for status in ALL {
        assert_eq!(GitStatus::from_value(status.as_str()), Some(status));
    }
}

#[test]
fn unknown_values_are_refused() {
    for value in ["", "OK", "Ok", " ok", "ok ", "not_a_repo", "unavailable"] {
        assert_eq!(GitStatus::from_value(value), None, "{value:?}");
    }
}
