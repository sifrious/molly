//! Reads the options of a Laravel-style command: `--name=value`, `--name value` and `--flag`.

/// The options and arguments one command was given.
#[derive(Debug, Default)]
pub struct Parsed {
    values: Vec<(String, String)>,
    flags: Vec<String>,
    pub positional: Vec<String>,
}

impl Parsed {
    /// The last value given for `--name`.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }

    /// Every value given for `--name`, in the order given.
    pub fn values(&self, name: &str) -> Vec<&str> {
        self.values
            .iter()
            .filter(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    /// Whether `--name` was given.
    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|known| known == name)
    }
}

/// Compute the Levenshtein edit distance between two strings.
fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b_chars.len()).collect();
    let mut current: Vec<usize> = vec![0; b_chars.len() + 1];
    for i in 1..=a_chars.len() {
        current[0] = i;
        let ai = a_chars[i - 1];
        for j in 1..=b_chars.len() {
            let cost = if ai == b_chars[j - 1] { 0 } else { 1 };
            current[j] = (current[j - 1] + 1)
                .min(previous[j] + 1)
                .min(previous[j - 1] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b_chars.len()]
}

/// Parse `args`. `values` names the options that take a value, `flags` the ones that do not,
/// and `positional` is how many arguments the command accepts.
///
/// # Errors
///
/// A usage message for an unknown option, a missing value, or too many arguments.
pub fn parse(
    args: &[&str],
    values: &[&str],
    flags: &[&str],
    positional: usize,
) -> Result<Parsed, String> {
    let mut parsed = Parsed::default();
    let mut rest = args.iter().copied().peekable();
    while let Some(arg) = rest.next() {
        let Some(option) = arg.strip_prefix("--").filter(|option| !option.is_empty()) else {
            if parsed.positional.len() >= positional {
                return Err(format!("Too many arguments: {arg}."));
            }
            parsed.positional.push(arg.to_owned());
            continue;
        };
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (option, None),
        };
        if flags.contains(&name) {
            if inline.is_some() {
                return Err(format!("The \"--{name}\" option does not accept a value."));
            }
            parsed.flags.push(name.to_owned());
        } else if values.contains(&name) {
            let value = match inline {
                Some(value) => value,
                None => match rest.next_if(|next| next.is_empty() || !next.starts_with('-')) {
                    Some(next) => next.to_owned(),
                    None => return Err(format!("The \"--{name}\" option requires a value.")),
                },
            };
            parsed.values.push((name.to_owned(), value));
        } else {
            let suggestion = values
                .iter()
                .copied()
                .chain(flags.iter().copied())
                .filter_map(|candidate| {
                    let distance = levenshtein_distance(name, candidate);
                    let longer = name.len().max(candidate.len());
                    (distance <= 2 && distance < longer).then_some((distance, candidate))
                })
                .min_by_key(|(distance, candidate)| (*distance, *candidate));
            if let Some((_, suggestion)) = suggestion {
                return Err(format!(
                    "The \"--{name}\" option does not exist. Did you mean \"--{suggestion}\"?"
                ));
            }
            return Err(format!("The \"--{name}\" option does not exist."));
        }
    }

    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_inline_and_separate_values() {
        let parsed = parse(
            &[
                "task-one",
                "--workspace=/tmp/a",
                "--database",
                "/tmp/b",
                "--json",
            ],
            &["workspace", "database"],
            &["json"],
            1,
        )
        .expect("parses");
        assert_eq!(parsed.positional, ["task-one"]);
        assert_eq!(parsed.value("workspace"), Some("/tmp/a"));
        assert_eq!(parsed.value("database"), Some("/tmp/b"));
        assert!(parsed.flag("json"));
        assert!(!parsed.flag("project"));
    }

    #[test]
    fn refuses_what_the_command_does_not_take() {
        assert!(parse(&["--nope"], &[], &["json"], 0).is_err());
        assert!(parse(&["--json=1"], &[], &["json"], 0).is_err());
        assert!(parse(&["--patch"], &["patch"], &[], 0).is_err());
        assert!(parse(&["--patch", "--json"], &["patch"], &["json"], 0).is_err());
        assert!(parse(&["a", "b"], &[], &[], 1).is_err());
    }

    #[test]
    fn a_json_value_may_follow_its_option() {
        let parsed = parse(&["--patch", "{\"a\":1}"], &["patch"], &[], 0).expect("parses");
        assert_eq!(parsed.value("patch"), Some("{\"a\":1}"));
    }
}
