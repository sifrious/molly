//! The failure fingerprint, ported from `src/Actions/FingerprintRunFailure.php` `handle`.
//!
//! A fingerprint names a failure by what failed, not by how it was worded: the failing
//! verifiers, the error code, the Pest reason and failing tests, and the blocking Tarpit
//! codes with their paths. Message text, line numbers and timings are left out.
//!
//! The digest is `sha256` of `json_encode($inputs, JSON_UNESCAPED_SLASHES)`, which escapes
//! non-ASCII as `\uXXXX`. [`molly_phpjson`] writes those bytes. The corpus in
//! `resources/parity/fingerprint` was made by the PHP class, and
//! `crates/molly-run/tests/fingerprint_parity.rs` checks every case byte for byte.
//!
//! The report is the PHP report's shape (`verification_outcomes`, `error`, `verification`,
//! `review`, `false_green`, `authored_test`). The Rust verifier's verdict is another shape;
//! [`super::report::of_verdict`] maps it onto this one.

use molly_phpjson::{Array, Key, Options, Value, encode};
use molly_verify::sha256_hex;

/// A failure fingerprint: the digest, and the inputs it was made from as JSON text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    /// `sha256` of [`Fingerprint::inputs`].
    pub digest: String,
    /// `json_encode($inputs, JSON_UNESCAPED_SLASHES)`, byte for byte.
    pub inputs: String,
}

impl Fingerprint {
    /// The inputs as a JSON value, for a run result or a journal.
    #[must_use]
    pub fn inputs_value(&self) -> serde_json::Value {
        serde_json::from_str(&self.inputs).unwrap_or(serde_json::Value::Null)
    }

    /// `{digest, inputs}`, the shape of `common.schema.json` `fingerprint`.
    #[must_use]
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({"digest": self.digest, "inputs": self.inputs_value()})
    }
}

/// A field that PHP would refuse with a `TypeError` (`array_filter` on a non-array).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

impl std::fmt::Display for Malformed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "report field {} is not an array", self.0)
    }
}

impl std::error::Error for Malformed {}

/// The fingerprint of a report given as JSON text, decoded the way PHP decodes it.
///
/// # Errors
///
/// [`Malformed`] when the text is not JSON or a field is not the array PHP needs there.
pub fn of_json(text: &str) -> Result<Fingerprint, Malformed> {
    let report = molly_phpjson::decode(text, 512).map_err(|_| Malformed("report"))?;
    of_report(&report)
}

/// The fingerprint of a report held as a `serde_json` value.
///
/// # Errors
///
/// [`Malformed`], as for [`of_json`].
pub fn of_value(report: &serde_json::Value) -> Result<Fingerprint, Malformed> {
    of_json(&report.to_string())
}

/// `FingerprintRunFailure::handle`.
///
/// # Errors
///
/// [`Malformed`] for a field that PHP would throw a `TypeError` on.
pub fn of_report(report: &Value) -> Result<Fingerprint, Malformed> {
    let inputs = inputs(report)?;
    let text = encode(
        &inputs,
        Options {
            escape_unicode: true,
            ..Options::default()
        },
    )
    .map_err(|_| Malformed("inputs"))?;
    Ok(Fingerprint {
        digest: sha256_hex(text.as_bytes()),
        inputs: text,
    })
}

fn inputs(report: &Value) -> Result<Value, Malformed> {
    // A test-authoring run whose test cannot run is identified by its causes alone.
    if let Some(authored @ Value::Array(_)) = field(report, "authored_test") {
        if matches!(field(authored, "test_broken"), Some(Value::Bool(true))) {
            let causes = elements(field(authored, "causes"), "authored_test.causes")?
                .into_iter()
                .filter(|cause| matches!(cause, Value::Array(_)))
                .map(|cause| php_string(field(cause, "cause")))
                .collect();
            return Ok(map(vec![("authored_test", strings(sorted(causes)))]));
        }
    }

    let mut verifiers = Vec::new();
    for (key, outcome) in pairs(
        field(report, "verification_outcomes"),
        "verification_outcomes",
    )? {
        if !matches!(outcome, Value::Array(_)) {
            continue;
        }
        let state = field(outcome, "state");
        if matches!(state, Some(Value::Str(text)) if text == "PASS") {
            continue;
        }
        let state = state.map_or_else(|| "UNKNOWN".to_owned(), |state| php_string(Some(state)));
        verifiers.push(format!("{}:{state}", key.to_text()));
    }

    let error = match field(report, "error") {
        Some(Value::Str(message)) => {
            coded(message).map_or(Value::Null, |code| Value::Str(code.to_owned()))
        }
        _ => Value::Null,
    };

    let pest = match field(report, "verification") {
        Some(verification @ Value::Array(_)) => {
            let reason = match field(verification, "reason") {
                Some(Value::Str(reason)) => Value::Str(reason.clone()),
                _ => Value::Null,
            };
            let tests = elements(
                field(verification, "failing_tests"),
                "verification.failing_tests",
            )?
            .into_iter()
            .filter(|test| matches!(test, Value::Array(_)))
            .map(|test| {
                format!(
                    "{}::{}::{}",
                    basename(&php_string(field(test, "file"))),
                    normalize(&php_string(field(test, "name"))),
                    php_string(field(test, "kind")),
                )
            })
            .collect();
            map(vec![("reason", reason), ("tests", strings(sorted(tests)))])
        }
        _ => Value::Null,
    };

    let review = field(report, "review");
    let tarpit = elements(
        review.and_then(|review| field(review, "findings")),
        "review.findings",
    )?
    .into_iter()
    .filter(|finding| {
        matches!(finding, Value::Array(_))
            && matches!(field(finding, "severity"), Some(Value::Str(text)) if text == "blocking")
    })
    .map(|finding| {
        format!(
            "{}:{}",
            php_string(field(finding, "code")),
            php_string(field(finding, "path"))
        )
    })
    .collect();

    let false_green = match field(report, "false_green") {
        Some(green @ Value::Array(_)) => field(green, "status").cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    };

    Ok(map(vec![
        ("verifiers", strings(sorted(verifiers))),
        ("error", error),
        ("pest", pest),
        ("tarpit", strings(sorted(tarpit))),
        ("false_green", false_green),
    ]))
}

/// `$value[$name] ?? null`: a missing key, a null and a non-array all give `None`.
fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    let Value::Array(array) = value else {
        return None;
    };
    match array.get(&molly_phpjson::key_from_str(name)) {
        None | Some(Value::Null) => None,
        found => found,
    }
}

/// The values of an array that `array_filter` is about to read. `None` is `?? []`.
fn elements<'a>(value: Option<&'a Value>, name: &'static str) -> Result<Vec<&'a Value>, Malformed> {
    Ok(pairs(value, name)?
        .into_iter()
        .map(|(_, value)| value)
        .collect())
}

fn pairs<'a>(
    value: Option<&'a Value>,
    name: &'static str,
) -> Result<Vec<(&'a Key, &'a Value)>, Malformed> {
    match value {
        None => Ok(Vec::new()),
        Some(Value::Array(array)) => Ok(array.iter().map(|(key, value)| (key, value)).collect()),
        Some(_) => Err(Malformed(name)),
    }
}

fn map(items: Vec<(&str, Value)>) -> Value {
    let mut array = Array::new();
    for (name, value) in items {
        array.set(Key::Str(name.to_owned()), value);
    }
    Value::Array(array)
}

fn strings(items: Vec<String>) -> Value {
    Value::Array(Array::from_list(
        items.into_iter().map(Value::Str).collect(),
    ))
}

/// `CodedMessage::split($message)[0]`: `/\A([A-Z][A-Z0-9_]+): (.*)\z/s`.
#[must_use]
pub fn coded(message: &str) -> Option<&str> {
    let bytes = message.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_uppercase) {
        return None;
    }
    let end = bytes
        .iter()
        .position(|byte| !(byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_'))
        .unwrap_or(bytes.len());
    (end >= 2 && bytes[end..].starts_with(b": ")).then(|| &message[..end])
}

/// PHP's `basename`: the last path component, ignoring trailing slashes.
fn basename(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_owned()
}

/// `strtolower(trim(preg_replace('/\s+/', ' ', $name)))`, as bytes in the C locale.
fn normalize(name: &str) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for character in name.chars() {
        if matches!(character, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r') {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(character);
            in_space = false;
        }
    }
    let trimmed = out.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\x0B'));
    trimmed.to_ascii_lowercase()
}

/// The `(string)` cast of a value read with `?? ''`.
fn php_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => String::new(),
        Some(Value::Bool(true)) => "1".to_owned(),
        Some(Value::Int(number)) => number.to_string(),
        Some(Value::Float(number)) => float_string(*number),
        Some(Value::Str(text)) => text.clone(),
        Some(Value::Array(_)) => "Array".to_owned(),
    }
}

/// `(string)$float` with `precision=14`: `%.14G`, written the way PHP writes it.
fn float_string(number: f64) -> String {
    if number.is_nan() {
        return "NAN".to_owned();
    }
    if number.is_infinite() {
        return if number > 0.0 { "INF" } else { "-INF" }.to_owned();
    }
    if number == 0.0 {
        return if number.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let scientific = format!("{number:.13e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if negative { "-" } else { "" };
    if !(-5..15).contains(&exponent) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exponent_sign = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{first}.{rest}E{exponent_sign}{}", exponent.abs());
    }
    if exponent < 0 {
        let zeros = "0".repeat(usize::try_from(-exponent - 1).unwrap_or(0));
        return format!("{sign}0.{zeros}{digits}");
    }
    let point = usize::try_from(exponent).unwrap_or(0) + 1;
    if digits.len() <= point {
        format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..point], &digits[point..])
    }
}

/// `array_values(array_unique($values))` then `sort($values)`, PHP 8 default flags.
fn sorted(values: Vec<String>) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();
    for value in values {
        if !unique.contains(&value) {
            unique.push(value);
        }
    }
    // Insertion sort: stable, and it never panics on an order that is not total, which
    // numeric-string comparison is not when numeric and other strings are mixed.
    for index in 1..unique.len() {
        let mut position = index;
        while position > 0
            && compare(&unique[position - 1], &unique[position]) == std::cmp::Ordering::Greater
        {
            unique.swap(position - 1, position);
            position -= 1;
        }
    }
    unique
}

enum Number {
    Int(i64),
    Float(f64),
}

/// `is_numeric` for a string, PHP 8: optional whitespace, sign, digits with an optional
/// fraction and exponent, optional trailing whitespace. No hex.
fn numeric(text: &str) -> Option<Number> {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C');
    let body = text.trim_start_matches(blank).trim_end_matches(blank);
    let unsigned = body.strip_prefix(['+', '-']).unwrap_or(body);
    let (whole, rest) = split_digits(unsigned);
    let (fraction, rest) = match rest.strip_prefix('.') {
        Some(after) => {
            let (digits, rest) = split_digits(after);
            (Some(digits), rest)
        }
        None => (None, rest),
    };
    if whole.is_empty() && fraction.is_none_or(str::is_empty) {
        return None;
    }
    let rest = match rest.strip_prefix(['e', 'E']) {
        Some(after) => {
            let after = after.strip_prefix(['+', '-']).unwrap_or(after);
            let (digits, rest) = split_digits(after);
            if digits.is_empty() {
                return None;
            }
            rest
        }
        None => rest,
    };
    if !rest.is_empty() {
        return None;
    }
    let is_int = fraction.is_none() && !body.contains(['e', 'E']);
    if is_int {
        if let Ok(number) = body.parse::<i64>() {
            return Some(Number::Int(number));
        }
    }
    body.parse::<f64>().ok().map(Number::Float)
}

fn split_digits(text: &str) -> (&str, &str) {
    let end = text
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(text.len());
    text.split_at(end)
}

/// Two strings as `sort()` compares them: as numbers when both are numeric, else bytes.
fn compare(left: &str, right: &str) -> std::cmp::Ordering {
    match (numeric(left), numeric(right)) {
        (Some(Number::Int(a)), Some(Number::Int(b))) => a.cmp(&b),
        (Some(a), Some(b)) => {
            let float = |number: Number| match number {
                #[allow(clippy::cast_precision_loss)]
                Number::Int(number) => number as f64,
                Number::Float(number) => number,
            };
            float(a)
                .partial_cmp(&float(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        }
        _ => left.as_bytes().cmp(right.as_bytes()),
    }
}
