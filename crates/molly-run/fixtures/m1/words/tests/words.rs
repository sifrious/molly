use m1words::{capitalize, word_count};

#[test]
fn word_count_splits_on_any_whitespace() {
    assert_eq!(word_count("one"), 1);
    assert_eq!(word_count("two  words"), 2);
    assert_eq!(word_count("  padded\ttabs\nand lines "), 4);
}

#[test]
fn word_count_of_blank_text_is_zero() {
    assert_eq!(word_count(""), 0);
    assert_eq!(word_count("   "), 0);
}

#[test]
fn capitalize_uppercases_the_first_character() {
    assert_eq!(capitalize("molly"), "Molly");
    assert_eq!(capitalize(""), "");
}
