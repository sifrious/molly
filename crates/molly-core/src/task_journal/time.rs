//! The dates of Eloquent models and lifecycle events: reading the strings SQLite holds and
//! printing them as Carbon's `toIso8601String()` and `toISOString()` do. Dates without a zone
//! are UTC, as in a Laravel application whose `app.timezone` is its default.

use molly_settings::CodedError;
use molly_settings::clock::{civil_from_days, days_from_civil};

/// An instant with the offset it was written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp {
    epoch: i64,
    millis: i64,
    offset: i64,
}

fn digits(text: &str, length: usize) -> Option<(i64, &str)> {
    let head = text.get(..length)?;
    if !head.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    Some((head.parse().ok()?, text.get(length..)?))
}

fn expect<'a>(text: &'a str, mark: &str) -> Option<&'a str> {
    text.strip_prefix(mark)
}

/// An offset such as `Z`, `+02:00` or `-0530`, in seconds east of UTC.
fn offset(text: &str) -> Option<i64> {
    if text.is_empty() || text == "Z" {
        return Some(0);
    }
    let sign = match text.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let (hours, rest) = digits(text.get(1..)?, 2)?;
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    let (minutes, rest) = digits(rest, 2)?;

    rest.is_empty()
        .then_some(sign * (hours * 3600 + minutes * 60))
}

impl Timestamp {
    /// A date as SQLite holds it: `Y-m-d H:i:s`, an ISO-8601 string with a `T`, a fraction or
    /// an offset, or a bare date, which Eloquent reads as midnight.
    pub fn parse(text: &str) -> Result<Self, CodedError> {
        Self::try_parse(text.trim()).ok_or_else(|| {
            CodedError::new(format!(
                "Could not parse '{text}': Failed to parse time string ({text}) at position 0."
            ))
        })
    }

    fn try_parse(text: &str) -> Option<Self> {
        let (year, rest) = digits(text, 4)?;
        let (month, rest) = digits(expect(rest, "-")?, 2)?;
        let (day, rest) = digits(expect(rest, "-")?, 2)?;
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        let days = days_from_civil(year, month, day);
        if rest.is_empty() {
            return Some(Self {
                epoch: days * 86_400,
                millis: 0,
                offset: 0,
            });
        }

        let rest = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('T'))?;
        let (hour, rest) = digits(rest, 2)?;
        let (minute, rest) = digits(expect(rest, ":")?, 2)?;
        let (second, rest) = digits(expect(rest, ":")?, 2)?;
        let (millis, rest) = match rest.strip_prefix('.') {
            Some(fraction) => {
                let count = fraction.bytes().take_while(u8::is_ascii_digit).count();
                if count == 0 {
                    return None;
                }
                let leading: String = fraction.chars().take(3).collect();
                let padded = format!("{leading:0<3}");

                (padded.parse().ok()?, fraction.get(count..)?)
            }
            None => (0, rest),
        };
        let offset = offset(rest)?;

        Some(Self {
            epoch: days * 86_400 + hour * 3600 + minute * 60 + second - offset,
            millis,
            offset,
        })
    }

    /// `toIso8601String()`: `2026-12-24T07:17:49+00:00`.
    pub fn iso8601(&self) -> String {
        let local = self.epoch + self.offset;
        let (year, month, day) = civil_from_days(local.div_euclid(86_400));
        let in_day = local.rem_euclid(86_400);
        let sign = if self.offset < 0 { '-' } else { '+' };
        let magnitude = self.offset.abs();

        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
            in_day / 3600,
            in_day % 3600 / 60,
            in_day % 60,
            magnitude / 3600,
            magnitude % 3600 / 60
        )
    }

    /// `toISOString()`: UTC with milliseconds, `2026-12-24T07:17:49.000Z`.
    pub fn iso_utc_millis(&self) -> String {
        let (year, month, day) = civil_from_days(self.epoch.div_euclid(86_400));
        let in_day = self.epoch.rem_euclid(86_400);

        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
            in_day / 3600,
            in_day % 3600 / 60,
            in_day % 60,
            self.millis
        )
    }
}

/// `JsonDocument::parseTime`: whether `Y-m-d\TH:i:sP` or `Y-m-d\TH:i:s\Z` reads the text.
pub fn is_contract_time(text: &str) -> bool {
    let Some((_, rest)) = digits(text, 4) else {
        return false;
    };
    let steps = [("-", 2), ("-", 2), ("T", 2), (":", 2), (":", 2)];
    let mut rest = rest;
    for (mark, width) in steps {
        let Some(after) = expect(rest, mark) else {
            return false;
        };
        let Some((_, after)) = digits(after, width) else {
            return false;
        };
        rest = after;
    }

    !rest.is_empty() && offset(rest).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eloquent_dates_print_as_carbon_does() {
        let stamp = Timestamp::parse("2026-12-24 07:17:49").expect("parses");
        assert_eq!(stamp.iso8601(), "2026-12-24T07:17:49+00:00");
        assert_eq!(stamp.iso_utc_millis(), "2026-12-24T07:17:49.000Z");
    }

    #[test]
    fn offsets_and_fractions_are_kept() {
        let stamp = Timestamp::parse("2026-12-24T09:17:49.123456+02:00").expect("parses");
        assert_eq!(stamp.iso8601(), "2026-12-24T09:17:49+02:00");
        assert_eq!(stamp.iso_utc_millis(), "2026-12-24T07:17:49.123Z");
        assert_eq!(
            Timestamp::parse("2026-12-24T07:17:49Z")
                .expect("parses")
                .iso8601(),
            "2026-12-24T07:17:49+00:00"
        );
        assert_eq!(
            Timestamp::parse("2026-12-24").expect("parses").iso8601(),
            "2026-12-24T00:00:00+00:00"
        );
    }

    #[test]
    fn text_that_is_not_a_date_is_refused() {
        assert!(Timestamp::parse("yesterday").is_err());
        assert!(Timestamp::parse("2026-13-01 00:00:00").is_err());
    }

    #[test]
    fn contract_times_need_an_offset() {
        assert!(is_contract_time("2026-12-24T07:17:49Z"));
        assert!(is_contract_time("2026-12-24T07:17:49+00:00"));
        assert!(!is_contract_time("2026-12-24 07:17:49Z"));
        assert!(!is_contract_time("2026-12-24T07:17:49"));
        assert!(!is_contract_time("not a time"));
    }
}
