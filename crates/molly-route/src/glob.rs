//! Repository path globs: `*` and `?` inside a segment, `**` for any number of whole segments.
//! Matching folds Unicode case (`char::to_lowercase`), because the checkouts live on
//! case-insensitive file systems and a case mismatch must never lower a tier. Both matchers run in polynomial time.

/// Whether `path` matches `pattern`. Both are repository-relative with `/` separators.
pub fn matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<Vec<char>> = pattern.split('/').map(|s| s.chars().collect()).collect();
    let path: Vec<Vec<char>> = path.split('/').map(|s| s.chars().collect()).collect();
    let (np, ns) = (pattern.len(), path.len());
    // ok[i][j]: pattern[i..] matches path[j..].
    let mut ok = vec![vec![false; ns + 1]; np + 1];
    ok[np][ns] = true;
    for i in (0..np).rev() {
        for j in (0..=ns).rev() {
            ok[i][j] = if pattern[i] == ['*', '*'] {
                ok[i + 1][j] || (j < ns && ok[i][j + 1])
            } else {
                j < ns && segment(&pattern[i], &path[j]) && ok[i + 1][j + 1]
            };
        }
    }
    ok[0][0]
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// `*` and `?` within one segment: the usual two-pointer match with one retry point.
fn segment(pattern: &[char], text: &[char]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut retry: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            retry = Some((p, t));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || same(pattern[p], text[t])) {
            p += 1;
            t += 1;
        } else if let Some((star, from)) = retry {
            retry = Some((star, from + 1));
            p = star + 1;
            t = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn double_star_spans_segments() {
        assert!(matches(
            "app/Http/Middleware/**",
            "app/Http/Middleware/A.php"
        ));
        assert!(matches(
            "app/Http/Middleware/**",
            "app/Http/Middleware/x/y/A.php"
        ));
        assert!(!matches("app/Http/Middleware/**", "app/Http/Other/A.php"));
        assert!(matches(
            "app/Livewire/**/Checkout*.php",
            "app/Livewire/Native/Checkout.php"
        ));
        assert!(matches(
            "app/Livewire/**/Checkout*.php",
            "app/Livewire/Checkout.php"
        ));
        assert!(!matches(
            "app/Livewire/**/Checkout*.php",
            "app/Livewire/Native/Cart.php"
        ));
    }

    #[test]
    fn single_star_stays_in_one_segment() {
        assert!(matches(
            "app/Models/Patient*.php",
            "app/Models/PatientNote.php"
        ));
        assert!(!matches(
            "app/Models/Patient*.php",
            "app/Models/Sub/PatientNote.php"
        ));
        assert!(matches("config/auth.php", "config/auth.php"));
        assert!(!matches("config/auth.php", "config/auth.phpx"));
    }

    #[test]
    fn ascii_case_is_ignored() {
        assert!(matches(
            "app/Http/Middleware/**",
            "app/http/middleware/Auth.php"
        ));
        assert!(matches(
            "database/migrations/**",
            "Database/Migrations/2026_x.php"
        ));
        assert!(matches("config/auth.php", "config/Auth.php"));
        assert!(matches(
            "app/Livewire/**/Checkout*.php",
            "app/Livewire/Native/checkout.php"
        ));
    }

    #[test]
    fn unicode_case_is_folded() {
        assert!(matches("app/Ü*", "app/ü.php"));
        assert!(matches("app/é.php", "app/É.php"));
        assert!(!matches("app/Ü*", "app/u.php"));
    }

    #[test]
    fn question_mark_is_one_character() {
        assert!(matches("a/?.php", "a/é.php"));
        assert!(!matches("a/?.php", "a/ab.php"));
    }

    #[test]
    fn a_pathological_pattern_finishes() {
        let pattern = format!("{}b", "*a".repeat(8));
        let text = "a".repeat(200);
        assert!(!matches(&pattern, &text));
        assert!(!matches("**/**/**/**/**/x", &"a/".repeat(60)));
    }
}
