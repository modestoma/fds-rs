//! The time forms FDS uses in headers and query strings.

use jiff::fmt::rfc2822::DateTimeParser;
use jiff::Timestamp;

/// The `Date` header: an IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`).
pub(crate) fn http_date(time: Timestamp) -> String {
    time.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// An HTTP date in the IMF-fixdate form (`Sun, 06 Nov 1994 08:49:37 GMT`);
/// the obsolete RFC 850 and asctime forms are `None`.
pub(crate) fn parse_http_date(value: &str) -> Option<Timestamp> {
    DateTimeParser::new().parse_timestamp(value).ok()
}

/// Unix epoch milliseconds, rounded down. `Timestamp::as_millisecond` rounds
/// towards zero, which differs before 1970.
pub(crate) fn epoch_millis(time: Timestamp) -> i64 {
    // The whole range of `Timestamp` fits.
    time.as_nanosecond().div_euclid(1_000_000) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: i64, nanosecond: i32) -> Timestamp {
        Timestamp::new(second, nanosecond).unwrap()
    }

    #[test]
    fn http_dates_are_imf_fixdates() {
        for (time, text) in [
            (at(0, 0), "Thu, 01 Jan 1970 00:00:00 GMT"),
            (at(784_111_777, 0), "Sun, 06 Nov 1994 08:49:37 GMT"),
            (at(1_709_210_096, 0), "Thu, 29 Feb 2024 12:34:56 GMT"),
        ] {
            assert_eq!(http_date(time), text);
            assert_eq!(parse_http_date(text), Some(time));
        }
        // Fractions of a second are cut off.
        assert_eq!(
            http_date(at(784_111_777, 999_999_999)),
            "Sun, 06 Nov 1994 08:49:37 GMT"
        );
    }

    #[test]
    fn http_date_parser_takes_rfc_2822_only() {
        for text in [
            "Sun, 6 Nov 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 08:49:37 +0000",
            "Sun, 06 Nov 1994 16:49:37 +0800",
        ] {
            assert_eq!(parse_http_date(text), Some(at(784_111_777, 0)), "{text}");
        }
        for text in [
            "",
            "Mon, 06 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
            "1994-11-06T08:49:37Z",
        ] {
            assert_eq!(parse_http_date(text), None, "{text}");
        }
    }

    #[test]
    fn epoch_millis_round_down() {
        for (time, millis) in [
            (at(1_800_000_000, 123_999_999), 1_800_000_000_123),
            (at(0, 999_999), 0),
            (at(0, -1), -1),
            (at(-1, -1), -1001),
            (Timestamp::MIN, Timestamp::MIN.as_millisecond()),
            (Timestamp::MAX, Timestamp::MAX.as_millisecond()),
        ] {
            assert_eq!(epoch_millis(time), millis, "{time}");
        }
    }
}
