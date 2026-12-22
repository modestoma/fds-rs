//! The time formats of the command line: what `--expires` takes and how JSON
//! output prints an instant.
use anyhow::{bail, Context, Result};
use jiff::{civil::Date, tz::Offset, SignedDuration, Timestamp};

/// Parse RFC 3339, plus the looser spellings `--expires` has always taken:
/// numbers without padding, blanks between the components, an offset without
/// a colon, and `UTC` for `Z`.
pub fn parse(text: &str) -> Result<Timestamp> {
    let mut rest = text;
    let fields = scan(&mut rest).filter(|_| rest.trim_start().is_empty());
    let Some(fields) = fields else {
        bail!("expected an RFC 3339 time such as 2030-01-01T00:00:00Z");
    };
    let [year, month, day] = fields.date;
    let midnight = Date::new(year, month as i8, day as i8)?.at(0, 0, 0, 0);
    // A leap second (`:60`) is the first instant of the next minute.
    Offset::from_seconds(fields.offset)?
        .to_timestamp(midnight)
        .and_then(|midnight| midnight.checked_add(fields.time))
        .with_context(|| format!("the latest supported time is {}", rfc3339(Timestamp::MAX)))
}

/// RFC 3339 in UTC with 0, 3, 6 or 9 fraction digits, whichever is the
/// shortest exact form.
pub fn rfc3339(time: Timestamp) -> String {
    let precision = match time.subsec_nanosecond() {
        0 => 0,
        nanos if nanos % 1_000_000 == 0 => 3,
        nanos if nanos % 1_000 == 0 => 6,
        _ => 9,
    };
    format!("{time:.precision$}")
}

struct Fields {
    date: [i16; 3],
    /// Since midnight, at `offset`.
    time: SignedDuration,
    /// Seconds east of UTC.
    offset: i32,
}

fn scan(rest: &mut &str) -> Option<Fields> {
    let year = number(rest, 4)?;
    let month = field(rest, '-')?;
    let day = field(rest, '-')?;
    *rest = rest.strip_prefix(['T', 't', ' '])?;
    let hour = number(rest, 2).filter(|hour| *hour < 24)?;
    let minute = field(rest, ':').filter(|minute| *minute < 60)?;
    let second = field(rest, ':').filter(|second| *second <= 60)?;
    let nanos = fraction(rest)?;
    let seconds = i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    Some(Fields {
        date: [year, month, day],
        time: SignedDuration::new(seconds, nanos),
        offset: offset(rest)?,
    })
}

/// One to `width` digits after optional blanks.
fn number(rest: &mut &str, width: usize) -> Option<i16> {
    let text = rest.trim_start();
    let digits = text.bytes().take(width).take_while(u8::is_ascii_digit);
    let (value, tail) = text.split_at(digits.count());
    *rest = tail;
    value.parse().ok()
}

fn field(rest: &mut &str, separator: char) -> Option<i16> {
    *rest = rest.trim_start().strip_prefix(separator)?;
    number(rest, 2)
}

/// An optional `.` and its digits, in nanoseconds; further digits are cut off.
fn fraction(rest: &mut &str) -> Option<i32> {
    let Some(text) = rest.strip_prefix('.') else {
        return Some(0);
    };
    let (digits, tail) = text.split_at(text.bytes().take_while(u8::is_ascii_digit).count());
    *rest = tail;
    if digits.is_empty() {
        return None;
    }
    format!("{digits:0<9}")[..9].parse().ok()
}

fn offset(rest: &mut &str) -> Option<i32> {
    let text = rest.trim_start();
    for name in ["UTC", "Z"] {
        if let Some((head, tail)) = text.split_at_checked(name.len()) {
            if head.eq_ignore_ascii_case(name) {
                *rest = tail;
                return Some(0);
            }
        }
    }
    let sign = if text.starts_with('+') { 1 } else { -1 };
    let text = text.strip_prefix(['+', '-', '\u{2212}'])?;
    let (hours, text) = two_digits(text).filter(|(hours, _)| *hours < 24)?;
    let text = text.trim_start_matches(|c: char| c == ':' || c.is_whitespace());
    let (minutes, tail) = two_digits(text).filter(|(minutes, _)| *minutes < 60)?;
    *rest = tail;
    Some(sign * (hours * 3600 + minutes * 60))
}

fn two_digits(text: &str) -> Option<(i32, &str)> {
    let (digits, tail) = text.split_at_checked(2)?;
    let digits = digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then_some(digits)?;
    Some((digits.parse().ok()?, tail))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_component() {
        for (text, printed) in [
            ("2030-01-01T00:00:00Z", "2030-01-01T00:00:00Z"),
            ("2030-01-01T07:30:15.25+08:00", "2029-12-31T23:30:15.250Z"),
            ("2030-01-01T00:00:00\u{2212}0130", "2030-01-01T01:30:00Z"),
            (" 2030 - 1 - 2 3 : 4 : 5 utc ", "2030-01-02T03:04:05Z"),
            (
                "2030-01-01T00:00:00.1234567899Z",
                "2030-01-01T00:00:00.123456789Z",
            ),
            ("2016-12-31T23:59:60Z", "2017-01-01T00:00:00Z"),
        ] {
            assert_eq!(rfc3339(parse(text).unwrap()), printed, "{text:?}");
        }
    }

    #[test]
    fn rejects_other_forms() {
        for text in [
            "",
            "2030-01-01",
            "20300101T000000Z",
            "2030-01-01T00:00Z",
            "2030-01-01T00:00:00",
            "2030-01-01T00:00:00.Z",
            "2030-01-01T00:00:00,5Z",
            "2030-01-01T00:00:00+08",
            "2030-01-01T00:00:00+24:00",
            "2030-01-01T00:00:00Z[UTC]",
            "2030-01-01T00:00:00 CST",
            "2030-01-01T24:00:00Z",
            "2030-01-01T00:60:00Z",
            "2030-13-01T00:00:00Z",
            "2030-02-29T00:00:00Z",
            "2030-01-01T00:00:00+0\u{e9}",
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
        let error = parse("9999-12-31T23:59:59Z").unwrap_err().to_string();
        assert_eq!(
            error,
            "the latest supported time is 9999-12-30T22:00:00.999999999Z"
        );
    }

    #[test]
    fn prints_the_shortest_group_of_three() {
        for (nanos, printed) in [
            (0, "1970-01-01T00:00:01Z"),
            (500_000_000, "1970-01-01T00:00:01.500Z"),
            (123_450_000, "1970-01-01T00:00:01.123450Z"),
            (100, "1970-01-01T00:00:01.000000100Z"),
        ] {
            assert_eq!(rfc3339(Timestamp::new(1, nanos).unwrap()), printed);
        }
    }
}
