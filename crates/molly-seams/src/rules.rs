//! The part of Laravel's validator that `src/Mcp` and the read paths behind it use.
//!
//! Each rule reproduces what `Illuminate\Validation\Validator` does for one input shape, including
//! which later rules still run after an earlier rule fails and the English message text. The
//! parity harness (`tests/php_parity_stdio.rs`) compares the messages with the PHP server's.

use regex::Regex;
use serde_json::{Map, Value, json};

/// A validation rule, in the order Laravel receives it. The set is the subset shared with
/// `molly-mcp`; the seam readers use only some of the variants.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum Rule {
    Required,
    /// `required_if:other,v1,v2`
    RequiredIf(&'static str, &'static [&'static str]),
    /// `required_with:other`
    RequiredWith(&'static str),
    Sometimes,
    /// `nullable`: a null value skips the other non-implicit rules.
    Nullable,
    /// `present`
    Present,
    String,
    Integer,
    Boolean,
    Array,
    /// `array:a,b`: the array may only hold these keys.
    ArrayKeys(&'static [&'static str]),
    In(&'static [&'static str]),
    /// `in:a,b` built at run time, such as `in:` followed by a seam ID.
    InList(Vec<String>),
    Max(i64),
    Min(i64),
    Between(i64, i64),
    /// A regular expression written for the Rust `regex` crate, anchored by the caller.
    Regex(&'static str),
    Uuid,
    /// `prohibits:other`
    Prohibits(&'static str),
    Distinct,
    Url,
}

/// The attribute and its rules. A `*` segment applies the rules to every item.
pub type Rules = Vec<(&'static str, Vec<Rule>)>;

/// Validation failures keyed by attribute, in the order Laravel records them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Failures {
    pub order: Vec<String>,
    pub messages: Vec<(String, Vec<String>)>,
    /// Each failed rule by Laravel's `failed()` name, such as `("id", "RequiredIf")`.
    pub failed: Vec<(String, &'static str)>,
}

#[allow(dead_code)]
impl Failures {
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// `"attribute:Rule"` for every failed rule, in the order Laravel checked them.
    pub fn failed_rules(&self) -> Vec<String> {
        self.failed
            .iter()
            .map(|(attribute, rule)| format!("{attribute}:{rule}"))
            .collect()
    }

    fn add(&mut self, attribute: &str, rule: &'static str, message: String) {
        self.failed.push((attribute.to_owned(), rule));
        if let Some((_, list)) = self.messages.iter_mut().find(|(name, _)| name == attribute) {
            list.push(message);
        } else {
            self.order.push(attribute.to_owned());
            self.messages.push((attribute.to_owned(), vec![message]));
        }
    }

    /// `ValidationException::errors()` as JSON: `{"attribute": ["message", ...]}`.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (name, list) in &self.messages {
            map.insert(name.clone(), json!(list));
        }
        Value::Object(map)
    }

    /// Laravel MCP's `ValidationMessages::from`: every message, joined by one space.
    pub fn joined(&self) -> String {
        self.messages
            .iter()
            .flat_map(|(_, list)| list.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn get_path<'a>(data: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = data;
    for segment in path.split('.') {
        current = match current {
            Value::Object(map) => map.get(segment)?,
            Value::Array(items) => items.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

fn expand(data: &Value, pattern: &str) -> Vec<String> {
    let mut paths = vec![String::new()];
    for segment in pattern.split('.') {
        let mut next = Vec::new();
        for prefix in &paths {
            let join = |name: &str| {
                if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}.{name}")
                }
            };
            if segment == "*" {
                let node = if prefix.is_empty() {
                    Some(data)
                } else {
                    get_path(data, prefix)
                };
                match node {
                    Some(Value::Array(items)) => {
                        next.extend((0..items.len()).map(|index| join(&index.to_string())));
                    }
                    Some(Value::Object(map)) => next.extend(map.keys().map(|key| join(key))),
                    _ => {}
                }
            } else {
                next.push(join(segment));
            }
        }
        paths = next;
    }
    paths
}

/// Laravel's rule name, as `Validator::failed()` reports it.
fn rule_name(rule: &Rule) -> &'static str {
    match rule {
        Rule::Required => "Required",
        Rule::RequiredIf(..) => "RequiredIf",
        Rule::RequiredWith(_) => "RequiredWith",
        Rule::Sometimes => "Sometimes",
        Rule::Nullable => "Nullable",
        Rule::Present => "Present",
        Rule::String => "String",
        Rule::Integer => "Integer",
        Rule::Boolean => "Boolean",
        Rule::Array | Rule::ArrayKeys(_) => "Array",
        Rule::In(_) | Rule::InList(_) => "In",
        Rule::Max(_) => "Max",
        Rule::Min(_) => "Min",
        Rule::Between(..) => "Between",
        Rule::Regex(_) => "Regex",
        Rule::Uuid => "Uuid",
        Rule::Prohibits(_) => "Prohibits",
        Rule::Distinct => "Distinct",
        Rule::Url => "Url",
    }
}

fn is_implicit(rule: &Rule) -> bool {
    matches!(
        rule,
        Rule::Required | Rule::RequiredIf(..) | Rule::RequiredWith(_) | Rule::Present
    )
}

/// PHP's `(string) $value` for a scalar, as Laravel uses it for `in` and `required_if`.
fn php_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        // `(string) 1.0` is "1": a float with no fraction prints as an integer.
        Value::Number(number) => Some(match number.as_f64() {
            Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 1e15 => {
                format!("{float:.0}")
            }
            _ => number.to_string(),
        }),
        Value::Bool(true) => Some("1".to_owned()),
        Value::Bool(false) | Value::Null => Some(String::new()),
        _ => None,
    }
}

fn display(attribute: &str) -> String {
    attribute.replace('_', " ")
}

fn is_numeric_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let trimmed = text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
            if trimmed.is_empty() {
                return None;
            }
            let numeric = Regex::new(r"^[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?$")
                .ok()?
                .is_match(trimmed);
            if numeric {
                trimmed.parse::<f64>().ok()
            } else {
                None
            }
        }
        _ => None,
    }
}

/// `filter_var($value, FILTER_VALIDATE_INT) !== false`.
fn is_php_integer(value: &Value) -> bool {
    match value {
        Value::Number(number) => {
            number.is_i64() || number.is_u64() || {
                number
                    .as_f64()
                    .is_some_and(|float| float.fract() == 0.0 && float.abs() < 9.2e18)
            }
        }
        Value::Bool(truth) => *truth,
        Value::String(text) => {
            let trimmed = text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
            let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
            let valid = !digits.is_empty()
                && digits.bytes().all(|byte| byte.is_ascii_digit())
                && (digits == "0" || !digits.starts_with('0'));
            valid && trimmed.parse::<i64>().is_ok()
        }
        _ => false,
    }
}

fn php_empty_for_required(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

struct Context<'a> {
    data: &'a Value,
    rules: &'a [Rule],
}

impl Context<'_> {
    fn has_rule(&self, wanted: fn(&Rule) -> bool) -> bool {
        self.rules.iter().any(wanted)
    }

    /// Laravel's size type: `numeric` when an integer rule is present, then `array`, else `string`.
    fn kind(&self) -> &'static str {
        if self.has_rule(|rule| matches!(rule, Rule::Integer)) {
            "numeric"
        } else if self.has_rule(|rule| matches!(rule, Rule::Array | Rule::ArrayKeys(_))) {
            "array"
        } else {
            "string"
        }
    }

    fn size(&self, value: &Value) -> f64 {
        if self.kind() == "numeric"
            && let Some(number) = is_numeric_value(value)
        {
            return number;
        }
        match value {
            Value::Array(items) => items.len() as f64,
            Value::Object(map) => map.len() as f64,
            other => php_string(other)
                .map(|text| text.chars().count() as f64)
                .unwrap_or(0.0),
        }
    }
}

fn sized(kind: &str, numeric: &str, array: &str, string: &str) -> String {
    match kind {
        "numeric" => numeric.to_owned(),
        "array" => array.to_owned(),
        _ => string.to_owned(),
    }
}

fn uuid_valid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
        && matches!(bytes[14], b'1'..=b'8')
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b' | b'A' | b'B')
}

fn url_valid_https(text: &str) -> bool {
    text.starts_with("https://") && text.len() > "https://".len() && !text.contains(' ')
}

/// Runs `rules` over `data` (a JSON object) and returns the failures.
pub fn validate(data: &Value, rules: &Rules) -> Failures {
    let mut failures = Failures::default();
    // Laravel explodes wildcard rules last: explicit attributes first, then each expanded wildcard.
    let explicit = rules.iter().filter(|(pattern, _)| !pattern.contains('*'));
    let wildcard = rules.iter().filter(|(pattern, _)| pattern.contains('*'));
    for (pattern, list) in explicit.chain(wildcard) {
        for attribute in expand(data, pattern) {
            check_attribute(data, &attribute, list, &mut failures);
        }
    }
    failures
}

fn check_attribute(data: &Value, attribute: &str, rules: &[Rule], failures: &mut Failures) {
    let present = get_path(data, attribute);
    if rules.iter().any(|rule| matches!(rule, Rule::Sometimes)) && present.is_none() {
        return;
    }
    let context = Context { data, rules };
    let value = present.cloned().unwrap_or(Value::Null);
    let nullable = rules.iter().any(|rule| matches!(rule, Rule::Nullable));
    for rule in rules {
        if matches!(rule, Rule::Sometimes | Rule::Nullable) {
            continue;
        }
        if nullable && value.is_null() && !is_implicit(rule) {
            continue;
        }
        let empty_string = matches!(&value, Value::String(text) if text.trim().is_empty());
        let validatable = if empty_string {
            is_implicit(rule)
        } else {
            present.is_some() || is_implicit(rule)
        };
        if !validatable {
            continue;
        }
        if let Some(message) = check_rule(&context, attribute, &value, present.is_some(), rule) {
            failures.add(attribute, rule_name(rule), message);
            // `Validator::shouldStopValidating`: a failed implicit rule such as `required` ends the attribute.
            if is_implicit(rule) {
                break;
            }
        }
    }
}

fn check_rule(
    context: &Context<'_>,
    attribute: &str,
    value: &Value,
    present: bool,
    rule: &Rule,
) -> Option<String> {
    let name = display(attribute);
    let kind = context.kind();
    match rule {
        Rule::Sometimes | Rule::Nullable => None,
        Rule::Distinct => {
            let pattern = attribute
                .split('.')
                .map(|segment| {
                    if segment.bytes().all(|byte| byte.is_ascii_digit()) {
                        "*"
                    } else {
                        segment
                    }
                })
                .collect::<Vec<_>>()
                .join(".");
            let same = |other: &Value| match (php_string(value), php_string(other)) {
                (Some(left), Some(right)) => left == right,
                _ => value == other,
            };
            let repeated = expand(context.data, &pattern)
                .into_iter()
                .filter(|path| path != attribute)
                .filter_map(|path| get_path(context.data, &path))
                .any(same);
            repeated.then(|| format!("The {name} field has a duplicate value."))
        }
        Rule::Required => (!present || php_empty_for_required(value))
            .then(|| format!("The {name} field is required.")),
        Rule::RequiredIf(other, values) => {
            let current = get_path(context.data, other).and_then(php_string);
            let matched = current
                .as_deref()
                .is_some_and(|text| values.contains(&text));
            (matched && (!present || php_empty_for_required(value))).then(|| {
                format!(
                    "The {name} field is required when {} is {}.",
                    display(other),
                    current.unwrap_or_default()
                )
            })
        }
        Rule::RequiredWith(other) => {
            let other_present = get_path(context.data, other)
                .is_some_and(|other_value| !php_empty_for_required(other_value));
            (other_present && (!present || php_empty_for_required(value))).then(|| {
                format!(
                    "The {name} field is required when {} is present.",
                    display(other)
                )
            })
        }
        Rule::Present => (!present).then(|| format!("The {name} field must be present.")),
        Rule::String => (!matches!(value, Value::String(_)))
            .then(|| format!("The {name} field must be a string.")),
        Rule::Integer => {
            (!is_php_integer(value)).then(|| format!("The {name} field must be an integer."))
        }
        Rule::Boolean => {
            let accepted = matches!(value, Value::Bool(_))
                || matches!(value, Value::Number(n) if n.as_i64() == Some(0) || n.as_i64() == Some(1))
                || matches!(value, Value::String(text) if text == "0" || text == "1");
            (!accepted).then(|| format!("The {name} field must be true or false."))
        }
        Rule::Array => (!matches!(value, Value::Array(_) | Value::Object(_)))
            .then(|| format!("The {name} field must be an array.")),
        Rule::ArrayKeys(allowed) => {
            let ok = match value {
                Value::Object(map) => map.keys().all(|key| allowed.contains(&key.as_str())),
                Value::Array(items) => items.is_empty(),
                _ => false,
            };
            (!ok).then(|| format!("The {name} field must be an array."))
        }
        Rule::In(allowed) => {
            let ok = php_string(value).is_some_and(|text| allowed.contains(&text.as_str()));
            (!ok).then(|| format!("The selected {name} is invalid."))
        }
        Rule::InList(allowed) => {
            let ok = php_string(value).is_some_and(|text| allowed.contains(&text));
            (!ok).then(|| format!("The selected {name} is invalid."))
        }
        Rule::Max(limit) => {
            let size = context.size(value);
            (size > *limit as f64).then(|| {
                sized(
                    kind,
                    &format!("The {name} field must not be greater than {limit}."),
                    &format!("The {name} field must not have more than {limit} items."),
                    &format!("The {name} field must not be greater than {limit} characters."),
                )
            })
        }
        Rule::Min(limit) => {
            let size = context.size(value);
            (size < *limit as f64).then(|| {
                sized(
                    kind,
                    &format!("The {name} field must be at least {limit}."),
                    &format!("The {name} field must have at least {limit} items."),
                    &format!("The {name} field must be at least {limit} characters."),
                )
            })
        }
        Rule::Between(low, high) => {
            let size = context.size(value);
            (size < *low as f64 || size > *high as f64).then(|| {
                sized(
                    kind,
                    &format!("The {name} field must be between {low} and {high}."),
                    &format!("The {name} field must have between {low} and {high} items."),
                    &format!("The {name} field must be between {low} and {high} characters."),
                )
            })
        }
        Rule::Regex(pattern) => {
            let text = match value {
                Value::String(text) => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            };
            let ok =
                text.is_some_and(|text| Regex::new(pattern).is_ok_and(|re| re.is_match(&text)));
            (!ok).then(|| format!("The {name} field format is invalid."))
        }
        Rule::Uuid => {
            let ok = matches!(value, Value::String(text) if uuid_valid(text));
            (!ok).then(|| format!("The {name} field must be a valid UUID."))
        }
        Rule::Prohibits(other) => {
            let other_present = get_path(context.data, other)
                .is_some_and(|other_value| !php_empty_for_required(other_value));
            (present && !php_empty_for_required(value) && other_present).then(|| {
                format!(
                    "The {name} field prohibits {} from being present.",
                    display(other)
                )
            })
        }
        Rule::Url => {
            let ok = matches!(value, Value::String(text) if url_valid_https(text));
            (!ok).then(|| format!("The {name} field must be a valid URL."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_and_wildcard_rules_run_in_rule_order() {
        let rules: Rules = vec![
            (
                "concept",
                vec![Rule::Required, Rule::String, Rule::Max(200)],
            ),
            (
                "relations",
                vec![Rule::Sometimes, Rule::Array, Rule::Max(20)],
            ),
            (
                "relations.*",
                vec![Rule::String, Rule::Regex("^[a-z][a-z0-9_]{0,49}$")],
            ),
        ];
        let failures = validate(&json!({"relations": ["ok", "Bad"]}), &rules);
        assert_eq!(
            failures.joined(),
            "The concept field is required. The relations.1 field format is invalid."
        );
        assert_eq!(
            failures.to_value(),
            json!({
                "concept": ["The concept field is required."],
                "relations.1": ["The relations.1 field format is invalid."]
            })
        );
    }

    #[test]
    fn empty_strings_skip_non_implicit_rules() {
        let rules: Rules = vec![(
            "depth",
            vec![Rule::Sometimes, Rule::Integer, Rule::Between(0, 3)],
        )];
        assert!(validate(&json!({"depth": ""}), &rules).is_empty());
        assert_eq!(
            validate(&json!({"depth": 9}), &rules).joined(),
            "The depth field must be between 0 and 3."
        );
        assert_eq!(
            validate(&json!({"depth": 2.5}), &rules).joined(),
            "The depth field must be an integer."
        );
    }

    #[test]
    fn distinct_flags_every_repeated_value_and_in_list_reads_runtime_values() {
        let rules: Rules = vec![
            ("steps.*.id", vec![Rule::Required, Rule::Distinct]),
            ("seam_id", vec![Rule::InList(vec!["a/b".to_owned()])]),
        ];
        let failures = validate(
            &json!({"seam_id": "x/y", "steps": [{"id": "a"}, {"id": "b"}, {"id": "a"}]}),
            &rules,
        );
        assert_eq!(
            failures.to_value(),
            json!({
                "steps.0.id": ["The steps.0.id field has a duplicate value."],
                "steps.2.id": ["The steps.2.id field has a duplicate value."],
                "seam_id": ["The selected seam id is invalid."]
            })
        );
    }

    #[test]
    fn php_integer_accepts_digit_strings_only() {
        assert!(is_php_integer(&json!("2")));
        assert!(!is_php_integer(&json!("02")));
        assert!(!is_php_integer(&json!(2.5)));
    }
}
