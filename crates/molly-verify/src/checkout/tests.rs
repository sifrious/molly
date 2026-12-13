use super::*;
use crate::git;
use crate::testing::{Repository, write};

fn checkouts(repository: &Repository) -> usize {
    let listed = git(&repository.path(), &["worktree", "list", "--porcelain"]).expect("a list");
    listed
        .lines()
        .filter(|line| line.starts_with("worktree "))
        .count()
}

/// The branch can move on while the verifier works.
#[test]
fn a_checkout_has_the_files_of_the_frozen_base() {
    let mut repository = Repository::new("checkout", &[("a.txt", "one"), ("b/c.txt", "two")]);
    repository.base = repository.commit(&[("a.txt", "frozen")]);
    repository.commit(&[("a.txt", "later"), ("new.txt", "x")]);
    repository.write(&[("a.txt", "not committed")]);

    repository.request(|request| {
        let checkout = Checkout::new(request, "base").expect("a checkout");
        assert_eq!(checkout.path(), request.scratch.join("base"));
        let read = |file: &str| std::fs::read_to_string(checkout.path().join(file)).ok();
        assert_eq!(read("a.txt").as_deref(), Some("frozen"));
        assert_eq!(read("b/c.txt").as_deref(), Some("two"));
        assert_eq!(read("new.txt"), None);

        let head = git(checkout.path(), &["rev-parse", "--abbrev-ref", "HEAD"]);
        assert_eq!(head.as_deref(), Ok("HEAD\n"), "it is on no branch");
    });
}

#[test]
fn a_checkout_is_removed_when_it_is_dropped_also_with_files_of_a_command_in_it() {
    let repository = Repository::new("checkout-drop", &[("a.txt", "one")]);
    repository.request(|request| {
        let first = Checkout::new(request, "workspace").expect("a checkout");
        let second = Checkout::new(request, "base").expect("a second checkout");
        assert_eq!(checkouts(&repository), 3);
        write(&second.path().join("new/file"), "x");
        write(&second.path().join("a.txt"), "changed");

        drop(second);
        assert!(!request.scratch.join("base").exists());
        assert!(first.path().join("a.txt").exists());
        assert_eq!(checkouts(&repository), 2);
        drop(first);
        assert_eq!(checkouts(&repository), 1);
    });
}

#[test]
fn a_base_that_is_not_there_is_an_error_and_leaves_nothing() {
    let mut repository = Repository::new("checkout-missing", &[("a.txt", "one")]);
    repository.base = "0123456789012345678901234567890123456789".to_owned();
    repository.request(|request| {
        let error = Checkout::new(request, "base").err().expect("an error");
        assert!(error.contains("0123456789"), "{error}");
        assert!(!request.scratch.join("base").exists());
        assert_eq!(checkouts(&repository), 1);
    });
}
