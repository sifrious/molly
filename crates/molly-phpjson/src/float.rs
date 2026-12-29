//! PHP's float printing with `serialize_precision = -1`: the shortest text that reads back
//! as the same double, laid out the way `php_gcvt(value, 17, '.', 'e')` lays it out.

/// `value` as `json_encode` prints a float. `value` must be finite.
///
/// With `preserve_zero_fraction`, a float with no `.` or exponent gets a trailing `.0`.
pub(crate) fn format(value: f64, preserve_zero_fraction: bool) -> String {
    if value == 0.0 {
        let zero = if value.is_sign_negative() { "-0" } else { "0" };

        return if preserve_zero_fraction {
            format!("{zero}.0")
        } else {
            zero.to_owned()
        };
    }

    let scientific = shortest(value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    // PHP's `decpt`: the value is 0.DIGITS x 10^decpt.
    let decpt = exponent + 1;
    let sign = if value < 0.0 { "-" } else { "" };

    let exponential = if decpt < 0 { decpt < -3 } else { decpt > 17 };
    let mut out = String::from(sign);

    if exponential {
        let (first, rest) = digits.split_at(1);
        out.push_str(first);
        out.push('.');
        out.push_str(if rest.is_empty() { "0" } else { rest });
        out.push('e');
        out.push(if exponent < 0 { '-' } else { '+' });
        out.push_str(&exponent.abs().to_string());

        return out;
    }

    let length = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    } else if decpt >= length {
        out.push_str(&digits);
        for _ in 0..(decpt - length) {
            out.push('0');
        }
        if preserve_zero_fraction {
            out.push_str(".0");
        }
    } else {
        let split = usize::try_from(decpt).unwrap_or(0);
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    }

    out
}

/// The shortest digits that read back as `value`, as `d.ddde<exp>`.
///
/// When `value` is exactly halfway between two such decimals, PHP takes the one whose last
/// digit is even (`zend_dtoa` mode 0), and Rust's `{:e}` may take the other one:
/// 1125899906842624.25 is `...624.2` in PHP. Rust's `{:.N$e}` rounds a tie to even, so the
/// same number of digits printed that way is PHP's answer whenever it reads back as `value`.
fn shortest(value: f64) -> String {
    let shortest = format!("{value:e}");
    let mantissa = shortest.split('e').next().unwrap_or_default();
    let decimals = mantissa.len().saturating_sub(2);
    let rounded = format!("{value:.decimals$e}");

    if rounded.parse() == Ok(value) {
        rounded
    } else {
        shortest
    }
}
