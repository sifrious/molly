//! The part of Laravel's validator that `MollyKnowledge`, `MollyPlan` and `MollyVerify` use,
//! applied to a decoded JSON request the way `$request->validate()` applies it to the PHP
//! array that `json_decode(..., true)` makes.
//!
//! Only the rules those three tools name exist here: `required`, `required_if`, `sometimes`,
//! `nullable`, `string`, `boolean`, `integer`, `in`, `between`, `min`, `max`, `array` and
//! `regex`. A rule's behavior for odd types (a number where a string belongs, a JSON object where
//! an array belongs) is Laravel's, proven by `tests/validation_parity.rs` against failures that
//! Laravel itself reports.
//!
//! Laravel's order of work for one attribute, which this module repeats: each rule runs in turn;
//! a rule is skipped when the value is a blank string or absent (unless the rule is `required`
//! or `required_if`), when `sometimes` is present and the key is not, or when `nullable` is
//! present and the value is null; and once `required` or `required_if` has failed, the field's
//! remaining rules do not run.

use serde_json::{Map, Value};

/// One validation rule.
#[derive(Clone, Copy)]
pub(crate) enum Rule {
    Required,
    /// `required_if:<field>,<value>,...`
    RequiredIf(&'static str, &'static [&'static str]),
    Sometimes,
    Nullable,
    String,
    Boolean,
    Integer,
    In(&'static [&'static str]),
    Between(i64, i64),
    Min(i64),
    Max(i64),
    Array,
    Regex(fn(&str) -> bool),
}

impl Rule {
    /// The rule's name in `Validator::failed()`.
    fn name(self) -> &'static str {
        match self {
            Rule::Required => "Required",
            Rule::RequiredIf(..) => "RequiredIf",
            Rule::Sometimes => "Sometimes",
            Rule::Nullable => "Nullable",
            Rule::String => "String",
            Rule::Boolean => "Boolean",
            Rule::Integer => "Integer",
            Rule::In(_) => "In",
            Rule::Between(..) => "Between",
            Rule::Min(_) => "Min",
            Rule::Max(_) => "Max",
            Rule::Array => "Array",
            Rule::Regex(_) => "Regex",
        }
    }

    /// Laravel's `$implicitRules`: these run on blank and absent values.
    fn implicit(self) -> bool {
        matches!(self, Rule::Required | Rule::RequiredIf(..))
    }
}

/// The rules for one request field, and optionally for each item of it (`field.*`).
pub(crate) struct Field {
    pub name: &'static str,
    pub rules: &'static [Rule],
    pub each: &'static [Rule],
}

/// A PHP value, as `json_decode($text, true)` makes it.
enum Php<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(&'a str),
    Array(Vec<(String, &'a Value)>),
}

fn php(value: &Value) -> Php<'_> {
    match value {
        Value::Null => Php::Null,
        Value::Bool(flag) => Php::Bool(*flag),
        Value::Number(number) => match number.as_i64() {
            Some(int) => Php::Int(int),
            // PHP reads an integer beyond its range, or any number with a fraction or exponent,
            // as a float.
            None => Php::Float(number.as_f64().unwrap_or(f64::MAX)),
        },
        Value::String(text) => Php::Str(text),
        Value::Array(items) => Php::Array(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| (index.to_string(), item))
                .collect(),
        ),
        Value::Object(map) => {
            Php::Array(map.iter().map(|(key, item)| (key.clone(), item)).collect())
        }
    }
}

/// PHP's `(string) $float` with the default `precision` of 14.
fn float_to_string(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let scientific = format!("{:.13e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if value < 0.0 { "-" } else { "" };
    if !(-5..14).contains(&exponent) {
        let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
        let sign_of_exponent = if exponent < 0 { "-" } else { "+" };
        return format!(
            "{sign}{}.{rest}E{sign_of_exponent}{}",
            &digits[..1],
            exponent.abs()
        );
    }
    if exponent < 0 {
        let zeros = "0".repeat((-exponent - 1) as usize);
        return format!("{sign}0.{zeros}{digits}");
    }
    let integral = exponent as usize + 1;
    if digits.len() <= integral {
        format!("{sign}{digits}{}", "0".repeat(integral - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..integral], &digits[integral..])
    }
}

/// PHP's `(string) $value` for a scalar, `""` for null.
fn to_php_string(value: &Php<'_>) -> Option<String> {
    match value {
        Php::Null => Some(String::new()),
        Php::Bool(true) => Some("1".to_owned()),
        Php::Bool(false) => Some(String::new()),
        Php::Int(int) => Some(int.to_string()),
        Php::Float(float) => Some(float_to_string(*float)),
        Php::Str(text) => Some((*text).to_owned()),
        Php::Array(_) => None,
    }
}

/// PHP's default `trim()` characters.
fn php_trim(text: &str) -> &str {
    text.trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r' | '\0' | '\x0B'))
}

/// PHP 8 `is_numeric` on a string: optional leading and trailing whitespace, a sign, digits with
/// an optional point, and an optional exponent.
fn numeric_string(text: &str) -> bool {
    let ws = |ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C');
    let text = text.trim_start_matches(ws).trim_end_matches(ws);
    let bytes = text.as_bytes();
    let mut index = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        index += 1;
    }
    let digits_before = bytes[index..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    index += digits_before;
    let mut digits_after = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        digits_after = bytes[index..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        index += digits_after;
    }
    if digits_before + digits_after == 0 {
        return false;
    }
    if matches!(bytes.get(index), Some(b'e' | b'E')) {
        let mut probe = index + 1;
        if matches!(bytes.get(probe), Some(b'+' | b'-')) {
            probe += 1;
        }
        let exponent_digits = bytes[probe..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if exponent_digits > 0 {
            index = probe + exponent_digits;
        }
    }
    index == bytes.len()
}

/// Laravel's `isNumeric`: PHP `is_numeric`, except a string with a vertical tab or form feed.
fn laravel_numeric(value: &Php<'_>) -> bool {
    match value {
        Php::Int(_) | Php::Float(_) => true,
        Php::Str(text) => numeric_string(text) && !text.contains(['\x0B', '\x0C']),
        _ => false,
    }
}

/// `filter_var($value, FILTER_VALIDATE_INT) !== false`.
fn filter_int(value: &Php<'_>) -> bool {
    let text = match value {
        Php::Int(_) => return true,
        Php::Null | Php::Array(_) => return false,
        other => to_php_string(other).unwrap_or_default(),
    };
    let text = text.trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0B'));
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if digits == "0" {
        return true;
    }
    if digits.starts_with('0') {
        return false;
    }
    let signed = if negative {
        format!("-{digits}")
    } else {
        digits.to_owned()
    };
    signed.parse::<i64>().is_ok()
}

/// How a number compares with an integer bound, exactly (Laravel uses `brick/math`).
/// `None` when the text is not a number Laravel can compare (exponent beyond 1000, or no digits).
fn compare_decimal(text: &str, bound: i64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let text = php_trim(text);
    let (negative, rest) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(at) => (&rest[..at], rest[at + 1..].parse::<i64>().ok()?),
        None => (rest, 0),
    };
    if rest.contains('e') && !(-1000..=1000).contains(&exponent) {
        return None;
    }
    let (integral, fractional) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if integral.is_empty() && fractional.is_empty() {
        return None;
    }
    let mut digits: Vec<u8> = integral.bytes().chain(fractional.bytes()).collect();
    // value = digits * 10^(exponent - fractional.len())
    let scale = exponent - fractional.len() as i64;
    let zero = digits.iter().all(|d| *d == b'0');
    let (int_part, frac_nonzero) = if zero {
        (Vec::new(), false)
    } else if scale >= 0 {
        digits.extend(std::iter::repeat_n(b'0', scale as usize));
        (digits, false)
    } else {
        let cut = digits.len() as i64 + scale;
        if cut <= 0 {
            (Vec::new(), true)
        } else {
            let tail = digits.split_off(cut as usize);
            (digits, tail.iter().any(|d| *d != b'0'))
        }
    };
    let int_part: Vec<u8> = int_part.into_iter().skip_while(|d| *d == b'0').collect();
    let magnitude = if bound == 0 {
        Vec::new()
    } else {
        bound.unsigned_abs().to_string().into_bytes()
    };
    let magnitude_cmp = int_part
        .len()
        .cmp(&magnitude.len())
        .then_with(|| int_part.cmp(&magnitude))
        .then(if frac_nonzero {
            Ordering::Greater
        } else {
            Ordering::Equal
        });
    let value_is_zero = int_part.is_empty() && !frac_nonzero;
    let value_negative = negative && !value_is_zero;
    let bound_negative = bound < 0;
    Some(match (value_negative, bound_negative) {
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
        (false, false) => magnitude_cmp,
        (true, true) => magnitude_cmp.reverse(),
    })
}

/// A value's `size` as Laravel's `getSize` reads it.
enum Size {
    Count(usize),
    Number(String),
}

fn size(value: &Php<'_>, has_numeric_rule: bool) -> Size {
    if has_numeric_rule && laravel_numeric(value) {
        let text = match value {
            Php::Str(text) => php_trim(text).to_owned(),
            other => to_php_string(other).unwrap_or_default(),
        };
        return Size::Number(text);
    }
    match value {
        Php::Array(items) => Size::Count(items.len()),
        other => Size::Count(to_php_string(other).unwrap_or_default().chars().count()),
    }
}

fn compare_size(size: &Size, bound: i64) -> Option<std::cmp::Ordering> {
    match size {
        Size::Count(count) => Some((*count as i64).cmp(&bound)),
        Size::Number(text) => compare_decimal(text, bound),
    }
}

fn passes(rule: Rule, value: &Php<'_>, data: &Map<String, Value>, has_numeric_rule: bool) -> bool {
    use std::cmp::Ordering::{Greater, Less};
    match rule {
        Rule::Sometimes | Rule::Nullable => true,
        Rule::Required => match value {
            Php::Null => false,
            Php::Str(text) => !php_trim(text).is_empty(),
            Php::Array(items) => !items.is_empty(),
            _ => true,
        },
        Rule::RequiredIf(other, values) => {
            let Some(found) = data.get(other) else {
                return true;
            };
            // Booleans and null compare strictly with the listed strings, so they never match.
            let triggered = matches!(found, Value::String(text) if values.contains(&text.as_str()));
            !triggered || passes(Rule::Required, value, data, has_numeric_rule)
        }
        Rule::String => matches!(value, Php::Str(_)),
        Rule::Boolean => match value {
            Php::Bool(_) => true,
            Php::Int(int) => matches!(int, 0 | 1),
            Php::Str(text) => matches!(*text, "0" | "1"),
            _ => false,
        },
        Rule::Integer => filter_int(value),
        Rule::In(list) => matches!(value, Php::Str(text) if list.contains(text)),
        Rule::Between(low, high) => {
            let measured = size(value, has_numeric_rule);
            matches!(
                compare_size(&measured, low),
                Some(Greater | std::cmp::Ordering::Equal)
            ) && matches!(
                compare_size(&measured, high),
                Some(Less | std::cmp::Ordering::Equal)
            )
        }
        Rule::Min(bound) => matches!(
            compare_size(&size(value, has_numeric_rule), bound),
            Some(Greater | std::cmp::Ordering::Equal)
        ),
        Rule::Max(bound) => matches!(
            compare_size(&size(value, has_numeric_rule), bound),
            Some(Less | std::cmp::Ordering::Equal)
        ),
        Rule::Array => matches!(value, Php::Array(_)),
        Rule::Regex(matches_pattern) => match value {
            Php::Str(text) => matches_pattern(text),
            Php::Int(_) | Php::Float(_) => {
                to_php_string(value).is_some_and(|text| matches_pattern(&text))
            }
            _ => false,
        },
    }
}

/// Runs one attribute's rules, returning the names of the rules that failed, in order.
fn run(
    rules: &[Rule],
    value: Option<&Value>,
    present: bool,
    data: &Map<String, Value>,
) -> Vec<&'static str> {
    let php_value = value.map_or(Php::Null, php);
    let has_sometimes = rules.iter().any(|rule| matches!(rule, Rule::Sometimes));
    let has_nullable = rules.iter().any(|rule| matches!(rule, Rule::Nullable));
    let has_implicit = rules.iter().any(|rule| rule.implicit());
    let has_numeric_rule = rules.iter().any(|rule| matches!(rule, Rule::Integer));
    let blank = matches!(php_value, Php::Str(text) if php_trim(text).is_empty());
    let mut failed: Vec<&'static str> = Vec::new();
    let mut implicit_failed = false;
    for &rule in rules {
        let validatable = (if blank {
            rule.implicit()
        } else {
            present || rule.implicit()
        }) && (!has_sometimes || present)
            && (rule.implicit() || !has_nullable || value.is_none_or(|v| !v.is_null()));
        if validatable && !passes(rule, &php_value, data, has_numeric_rule) {
            failed.push(rule.name());
            implicit_failed |= rule.implicit();
        }
        if has_implicit && implicit_failed {
            break;
        }
    }
    failed
}

/// Validates `input` against `fields`. `Ok(())` when every rule passes; otherwise the failures as
/// `"field:Rule"` strings, fields in the order given (an item rule follows its field, items in
/// the order of the request) and each field's rules in order.
pub(crate) fn validate(input: &Value, fields: &[Field]) -> Result<(), Vec<String>> {
    let empty = Map::new();
    let data = input.as_object().unwrap_or(&empty);
    let mut failures: Vec<String> = Vec::new();
    for field in fields {
        let value = data.get(field.name);
        for rule in run(field.rules, value, value.is_some(), data) {
            failures.push(format!("{}:{rule}", field.name));
        }
        if field.each.is_empty() {
            continue;
        }
        let items: Vec<(String, &Value)> = match value {
            Some(Value::Array(items)) => items
                .iter()
                .enumerate()
                .map(|(index, item)| (index.to_string(), item))
                .collect(),
            Some(Value::Object(map)) => map.iter().map(|(key, item)| (key.clone(), item)).collect(),
            _ => Vec::new(),
        };
        for (key, item) in items {
            for rule in run(field.each, Some(item), true, data) {
                failures.push(format!("{}.{key}:{rule}", field.name));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures)
    }
}

/// `\A\d+\z` with ASCII digits, as PCRE reads `\d` without the `u` modifier.
pub(crate) fn ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}
