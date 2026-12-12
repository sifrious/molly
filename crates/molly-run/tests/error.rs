//! What an error of the lease or the journal becomes for the caller of a run. The command
//! line exits 4 for a lease and 1 for the rest, so a lost lease has to stay one.

use molly_run::RunError;
use molly_run::durable::LeaseError;
use molly_run::journal::JournalWriteError;

#[test]
fn a_lost_lease_stays_one_wherever_it_is_noticed() {
    let lost = || LeaseError::Lost("foreign_lease");
    for error in [
        RunError::from(lost()),
        RunError::from(JournalWriteError::Lease(lost())),
    ] {
        assert!(
            matches!(error, RunError::Lease(LeaseError::Lost("foreign_lease"))),
            "{error:?}"
        );
        assert_eq!(error.to_string(), lost().to_string());
    }
}

#[test]
fn a_journal_that_cannot_be_written_is_named() {
    let full = std::io::Error::other("no space left");
    let error = RunError::from(JournalWriteError::Io(full));
    assert!(matches!(error, RunError::Io(_)), "{error:?}");
    assert_eq!(error.to_string(), "journal: no space left");
}
