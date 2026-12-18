#[test]
fn greeting_is_hello() {
    assert_eq!(m1locked::greeting(), "Hello");
}

#[test]
fn shipped_greeting_file_says_hello() {
    // The data file is the source of truth: changing code around it does not fix it.
    assert_eq!(include_str!("../data/greeting.txt").trim(), "Hello");
}
