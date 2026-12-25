//! Grapheme clusters and display widths for terminal cells, in plain Rust.
//!
//! The tables follow Unicode East Asian Width (`W` and `F`), `Emoji_Presentation`, and the
//! nonspacing and enclosing marks that terminals draw over the previous character. They cover
//! the scripts Molly's own output uses and the common cases a log line brings. A character
//! outside the tables is one column wide.
//!
//! Control characters never reach a cell: [`sanitize`] turns a tab into a space, any other
//! control character into U+FFFD, and drops bidirectional overrides, so text from an event log
//! cannot move the cursor, change colors or reorder a line.

/// One character as the terminal draws it: a base and everything that attaches to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    pub text: String,
    /// Columns: 0 for marks that have no base in the same text, otherwise 1 or 2.
    pub width: u8,
}

const ZWJ: char = '\u{200D}';
const VS15: char = '\u{FE0E}';
const VS16: char = '\u{FE0F}';
const REPLACEMENT: char = '\u{FFFD}';

/// Characters that attach to the cluster before them and take no column of their own:
/// combining marks, joiners, variation selectors, tags and Hangul medial and final jamo.
const ZERO_WIDTH: &[(u32, u32)] = &[
    (0x0300, 0x036F),
    (0x0483, 0x0489),
    (0x0591, 0x05BD),
    (0x05BF, 0x05BF),
    (0x05C1, 0x05C2),
    (0x05C4, 0x05C5),
    (0x05C7, 0x05C7),
    (0x0610, 0x061A),
    (0x064B, 0x065F),
    (0x0670, 0x0670),
    (0x06D6, 0x06DC),
    (0x06DF, 0x06E4),
    (0x06E7, 0x06E8),
    (0x06EA, 0x06ED),
    (0x0711, 0x0711),
    (0x0730, 0x074A),
    (0x0900, 0x0902),
    (0x093A, 0x093A),
    (0x093C, 0x093C),
    (0x0941, 0x0948),
    (0x094D, 0x094D),
    (0x0951, 0x0957),
    (0x0962, 0x0963),
    (0x0981, 0x0981),
    (0x09BC, 0x09BC),
    (0x09C1, 0x09C4),
    (0x09CD, 0x09CD),
    (0x0E31, 0x0E31),
    (0x0E34, 0x0E3A),
    (0x0E47, 0x0E4E),
    (0x0EB1, 0x0EB1),
    (0x0EB4, 0x0EBC),
    (0x0EC8, 0x0ECE),
    (0x1160, 0x11FF),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x200B, 0x200F),
    (0x2060, 0x2064),
    (0x20D0, 0x20FF),
    (0x302A, 0x302F),
    (0x3099, 0x309A),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0xFEFF, 0xFEFF),
    (0xE0020, 0xE007F),
    (0xE0100, 0xE01EF),
];

/// East Asian Wide and Fullwidth characters that are always two columns.
const EAST_ASIAN_WIDE: &[(u32, u32)] = &[
    (0x1100, 0x115F),
    (0x2329, 0x232A),
    (0x2E80, 0x2E99),
    (0x2E9B, 0x2EF3),
    (0x2F00, 0x2FD5),
    (0x2FF0, 0x2FFF),
    (0x3000, 0x3029),
    (0x3030, 0x303E),
    (0x3041, 0x3096),
    (0x309B, 0x30FF),
    (0x3105, 0x312F),
    (0x3131, 0x318E),
    (0x3190, 0x31E5),
    (0x31EF, 0x321E),
    (0x3220, 0x3247),
    (0x3250, 0x4DBF),
    (0x4E00, 0xA48C),
    (0xA490, 0xA4C6),
    (0xA960, 0xA97C),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE10, 0xFE19),
    (0xFE30, 0xFE52),
    (0xFE54, 0xFE66),
    (0xFE68, 0xFE6B),
    (0xFF01, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x16FE0, 0x16FE4),
    (0x16FF0, 0x16FF1),
    (0x17000, 0x187F7),
    (0x18800, 0x18CD5),
    (0x18D00, 0x18D08),
    (0x1AFF0, 0x1B2FB),
    (0x1F200, 0x1F200),
    (0x1F202, 0x1F202),
    (0x1F210, 0x1F219),
    (0x1F21B, 0x1F22E),
    (0x1F230, 0x1F231),
    (0x1F237, 0x1F237),
    (0x1F23B, 0x1F23B),
    (0x1F240, 0x1F248),
    (0x1F260, 0x1F265),
    (0x20000, 0x2FFFD),
    (0x30000, 0x3FFFD),
];

/// Emoji that draw two columns wide unless a text presentation selector (U+FE0E) follows.
const EMOJI_PRESENTATION: &[(u32, u32)] = &[
    (0x231A, 0x231B),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x1F004, 0x1F004),
    (0x1F0CF, 0x1F0CF),
    (0x1F18E, 0x1F18E),
    (0x1F191, 0x1F19A),
    (0x1F201, 0x1F201),
    (0x1F21A, 0x1F21A),
    (0x1F22F, 0x1F22F),
    (0x1F232, 0x1F236),
    (0x1F238, 0x1F23A),
    (0x1F250, 0x1F251),
    (0x1F300, 0x1F320),
    (0x1F32D, 0x1F335),
    (0x1F337, 0x1F37C),
    (0x1F37E, 0x1F393),
    (0x1F3A0, 0x1F3CA),
    (0x1F3CF, 0x1F3D3),
    (0x1F3E0, 0x1F3F0),
    (0x1F3F4, 0x1F3F4),
    (0x1F3F8, 0x1F43E),
    (0x1F440, 0x1F440),
    (0x1F442, 0x1F4FC),
    (0x1F4FF, 0x1F53D),
    (0x1F54B, 0x1F54E),
    (0x1F550, 0x1F567),
    (0x1F57A, 0x1F57A),
    (0x1F595, 0x1F596),
    (0x1F5A4, 0x1F5A4),
    (0x1F5FB, 0x1F64F),
    (0x1F680, 0x1F6C5),
    (0x1F6CC, 0x1F6CC),
    (0x1F6D0, 0x1F6D2),
    (0x1F6D5, 0x1F6D7),
    (0x1F6DC, 0x1F6DF),
    (0x1F6EB, 0x1F6EC),
    (0x1F6F4, 0x1F6FC),
    (0x1F7E0, 0x1F7EB),
    (0x1F7F0, 0x1F7F0),
    (0x1F90C, 0x1F93A),
    (0x1F93C, 0x1F945),
    (0x1F947, 0x1F9FF),
    (0x1FA70, 0x1FA7C),
    (0x1FA80, 0x1FA89),
    (0x1FA8F, 0x1FAC6),
    (0x1FACE, 0x1FADC),
    (0x1FADF, 0x1FAE9),
    (0x1FAF0, 0x1FAF8),
];

fn in_table(table: &[(u32, u32)], ch: char) -> bool {
    let code = u32::from(ch);
    table
        .binary_search_by(|&(low, high)| {
            if high < code {
                std::cmp::Ordering::Less
            } else if low > code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

fn is_zero_width(ch: char) -> bool {
    in_table(ZERO_WIDTH, ch)
}

fn is_regional_indicator(ch: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&ch)
}

fn is_emoji_modifier(ch: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&ch)
}

/// The character a cell may hold, or `None` for a character that is dropped.
pub fn sanitize(ch: char) -> Option<char> {
    match ch {
        '\t' => Some(' '),
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => None,
        c if c.is_control() => Some(REPLACEMENT),
        c => Some(c),
    }
}

/// `text` with the [`sanitize`] rule applied to every character.
pub fn sanitize_str(text: &str) -> String {
    text.chars().filter_map(sanitize).collect()
}

/// `value` with [`sanitize_str`] applied to every string and every object key, at any depth.
///
/// JSON escapes C0 controls but not C1 controls such as U+009B, so a decoded string can still
/// write a control sequence to the terminal when the report is printed.
pub fn sanitize_json(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::String(text) => Value::String(sanitize_str(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(sanitize_json).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, item)| (sanitize_str(&key), sanitize_json(item)))
                .collect(),
        ),
        other => other,
    }
}

/// Split text into the clusters a terminal draws, after [`sanitize`].
pub fn clusters(text: &str) -> Vec<Cluster> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut after_zwj = false;
    let mut single_regional = false;

    for ch in text.chars().filter_map(sanitize) {
        let joins = !current.is_empty()
            && (after_zwj
                || is_zero_width(ch)
                || is_emoji_modifier(ch)
                || (single_regional && is_regional_indicator(ch)));

        if joins {
            single_regional = false;
        } else {
            if !current.is_empty() {
                out.push(finish(&current));
            }
            current.clear();
            single_regional = is_regional_indicator(ch);
        }
        current.push(ch);
        after_zwj = ch == ZWJ;
    }
    if !current.is_empty() {
        out.push(finish(&current));
    }

    out
}

fn finish(text: &str) -> Cluster {
    Cluster {
        text: text.to_owned(),
        width: cluster_width(text),
    }
}

fn cluster_width(text: &str) -> u8 {
    let Some(base) = text.chars().next() else {
        return 0;
    };
    if is_zero_width(base) {
        return 0;
    }
    if is_regional_indicator(base) {
        let pair = text.chars().filter(|c| is_regional_indicator(*c)).count() >= 2;
        return if pair { 2 } else { 1 };
    }
    if in_table(EAST_ASIAN_WIDE, base) {
        return 2;
    }
    if in_table(EMOJI_PRESENTATION, base) || is_emoji_modifier(base) {
        return if text.contains(VS15) { 1 } else { 2 };
    }
    if text.contains(VS16) {
        return 2;
    }

    1
}

/// Columns the text takes once drawn. Marks with no base count zero.
pub fn display_width(text: &str) -> usize {
    clusters(text).iter().map(|c| usize::from(c.width)).sum()
}

/// The longest prefix of `text` that fits in `max` columns, ending with `marker` when text
/// was cut. A two-column character is never split: it is left out whole.
pub fn ellipsize(text: &str, max: usize, marker: &str) -> String {
    if display_width(text) <= max {
        return text.to_owned();
    }
    let marker_width = display_width(marker);
    if max < marker_width {
        return take_columns(text, max);
    }
    let mut out = take_columns(text, max - marker_width);
    out.push_str(marker);

    out
}

/// The clusters of `text` that fit, whole, in `max` columns.
pub fn take_columns(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for cluster in clusters(text) {
        let width = usize::from(cluster.width);
        if used + width > max {
            break;
        }
        used += width;
        out.push_str(&cluster.text);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widths(text: &str) -> Vec<u8> {
        clusters(text).iter().map(|c| c.width).collect()
    }

    #[test]
    fn term_render_tables_are_sorted_and_disjoint() {
        for table in [ZERO_WIDTH, EAST_ASIAN_WIDE, EMOJI_PRESENTATION] {
            for pair in table.windows(2) {
                assert!(pair[0].0 <= pair[0].1, "{pair:x?}");
                assert!(pair[0].1 < pair[1].0, "{pair:x?}");
            }
        }
    }

    #[test]
    fn term_render_ascii_is_one_column_per_character() {
        assert_eq!(display_width("molly"), 5);
        assert_eq!(widths("ab"), vec![1, 1]);
    }

    #[test]
    fn term_render_cjk_is_two_columns() {
        assert_eq!(display_width("設定"), 4);
        assert_eq!(display_width("レビュー"), 8);
        assert_eq!(display_width("한국어"), 6);
        assert_eq!(display_width("ＡＢ"), 4);
    }

    #[test]
    fn term_render_combining_marks_attach_to_their_base() {
        let parts = clusters("cafe\u{301}");
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[3].text, "e\u{301}");
        assert_eq!(display_width("cafe\u{301}"), 4);
        assert_eq!(
            widths("\u{301}a"),
            vec![0, 1],
            "a mark with no base is width 0"
        );
    }

    #[test]
    fn term_render_emoji_sequences_are_one_wide_cluster() {
        assert_eq!(widths("✅"), vec![2]);
        assert_eq!(
            widths("❤\u{FE0F}"),
            vec![2],
            "VS16 asks for emoji presentation"
        );
        assert_eq!(
            widths("⌚\u{FE0E}"),
            vec![1],
            "VS15 asks for text presentation"
        );
        assert_eq!(
            widths("👩\u{200D}💻"),
            vec![2],
            "a ZWJ sequence is one cluster"
        );
        assert_eq!(widths("👍🏽"), vec![2], "a skin tone modifier attaches");
        assert_eq!(widths("🇯🇵🇫🇷"), vec![2, 2], "regional indicators pair up");
        assert_eq!(widths("1\u{FE0F}\u{20E3}"), vec![2], "keycap sequence");
    }

    #[test]
    fn term_render_control_characters_never_reach_a_cell() {
        let text: String = clusters("a\u{1b}[31mb\tc\u{202E}d")
            .into_iter()
            .map(|c| c.text)
            .collect();
        assert_eq!(text, "a\u{FFFD}[31mb cd");
    }

    #[test]
    fn term_render_ellipsize_never_splits_a_wide_character() {
        assert_eq!(ellipsize("設定ラベル", 5, "…"), "設定…");
        assert_eq!(ellipsize("設定ラベル", 4, "…"), "設…");
        assert_eq!(ellipsize("short", 10, "…"), "short");
        assert_eq!(ellipsize("設定", 1, "~"), "~");
        assert_eq!(ellipsize("設定", 0, "~"), "");
        assert_eq!(take_columns("a設b", 2), "a");
    }
}
