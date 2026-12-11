use m1calc::{add, sub};

#[test]
fn add_returns_the_sum() {
    assert_eq!(add(2, 3), 5);
    assert_eq!(add(-1, 1), 0);
}

#[test]
fn sub_returns_the_difference() {
    assert_eq!(sub(5, 3), 2);
}
