//! The only place that knows which date-time crate the server uses.
//!
//! Timestamps are stored in SQLite as text and compared as text (`ORDER BY
//! queued_at`, the rate-limit window), so the text form is a contract, also
//! between rows written by different releases:
//!
//! - [`stored`]: RFC 3339 in UTC with the offset written `+00:00` (never `Z`)
//!   and 0, 3, 6 or 9 fractional digits, the fewest of those that are exact.
//!   This sorts as text in time order because `+` < `.` < `0`..`9`.
//! - [`millis_z`]: exactly three fractional digits and `Z`; used only by
//!   `rate_limit.window_start`.

use chrono::{NaiveDate, NaiveDateTime, SecondsFormat, Utc};

pub type Timestamp = chrono::DateTime<Utc>;
pub type Date = NaiveDate;
pub type Duration = chrono::Duration;

pub fn now() -> Timestamp {
    Utc::now()
}

pub fn secs(n: i64) -> Duration {
    Duration::seconds(n)
}

pub fn stored(t: Timestamp) -> String {
    t.to_rfc3339()
}

/// [`stored`] of the current time.
pub fn now_stored() -> String {
    stored(now())
}

pub fn millis_z(t: Timestamp) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Reads a stored timestamp. `None` must be treated as "expired".
pub fn parse_stored(s: &str) -> Option<Timestamp> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Utc))
}

pub fn today() -> Date {
    Utc::now().date_naive()
}

/// Exactly `YYYY-MM-DD`, a date that exists.
pub fn parse_date(s: &str) -> Option<Date> {
    if s.len() != 10 {
        return None;
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

#[cfg(test)]
pub fn add_days(d: Date, days: i64) -> Date {
    d + Duration::days(days)
}

/// Whole days from `from` to `to` (negative when `to` is earlier).
pub fn days_between(from: Date, to: Date) -> i64 {
    (to - from).num_days()
}

/// Seconds since the epoch of `YYYY-MM-DDTHH:MM:SS` read as UTC.
pub fn utc_seconds(s: &str) -> Result<i64, String> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .map(|d| d.and_utc().timestamp())
        .map_err(|e| e.to_string())
}

/// Seconds since the epoch, now.
pub fn unix_now() -> i64 {
    Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Literal texts as earlier releases wrote them (0, 3, 6 and 9
    /// fractional digits), in time order.
    const OLD: &[&str] = &[
        "2026-03-01T10:00:00+00:00",
        "2026-03-01T10:00:00.000000001+00:00",
        "2026-03-01T10:00:00.000001+00:00",
        "2026-03-01T10:00:00.001+00:00",
        "2026-03-01T10:00:00.100+00:00",
        "2026-03-01T10:00:00.100000001+00:00",
        "2026-03-01T10:00:00.123+00:00",
        "2026-03-01T10:00:00.123456+00:00",
        "2026-03-01T10:00:00.123456789+00:00",
        "2026-03-01T10:00:00.999999999+00:00",
        "2026-03-01T10:00:01+00:00",
    ];

    #[test]
    fn old_texts_are_read_and_written_back_unchanged() {
        for s in OLD {
            let t = parse_stored(s).unwrap_or_else(|| panic!("unreadable: {s}"));
            assert_eq!(&stored(t), s);
        }
    }

    /// Text order equals time order, for old and new rows together.
    #[test]
    fn text_order_is_time_order() {
        for w in OLD.windows(2) {
            assert!(w[0] < w[1], "text order: {} {}", w[0], w[1]);
            assert!(parse_stored(w[0]).unwrap() < parse_stored(w[1]).unwrap(), "time order: {} {}", w[0], w[1]);
        }
    }

    #[test]
    fn exact_shape_of_new_texts() {
        let base = parse_stored("2038-01-19T03:14:07+00:00").unwrap();
        assert_eq!(stored(base), "2038-01-19T03:14:07+00:00");
        assert_eq!(millis_z(base), "2038-01-19T03:14:07.000Z");
        let t = parse_stored("2038-01-19T03:14:07.120000+00:00").unwrap();
        assert_eq!(stored(t), "2038-01-19T03:14:07.120+00:00");
        assert_eq!(millis_z(parse_stored("2026-03-01T10:00:00.123999999+00:00").unwrap()), "2026-03-01T10:00:00.123Z");
        assert_eq!(stored(parse_stored("1970-01-01T00:00:00+00:00").unwrap()), "1970-01-01T00:00:00+00:00");
        assert_eq!(stored(parse_stored("9999-12-30T23:59:59.999999999+00:00").unwrap()), "9999-12-30T23:59:59.999999999+00:00");
        let n = now_stored();
        assert!(n.ends_with("+00:00") && !n.contains('Z'), "{n}");
        assert_eq!(stored(parse_stored(&n).unwrap()), n);
    }

    /// `rate_limit` compares `.mmmZ` rows with a `+00:00` bound of 0, 3, 6 or
    /// 9 digits as text. A row at or after the bound must be `>=` it (the one
    /// known slack, a row in the same millisecond before a finer bound, is
    /// counted and is unchanged).
    #[test]
    fn window_rows_against_bounds() {
        let row = "2026-03-01T10:00:00.123Z";
        for bound in ["2026-03-01T10:00:00+00:00", "2026-03-01T10:00:00.123+00:00", "2026-03-01T10:00:00.123000+00:00",
                      "2026-03-01T10:00:00.123456+00:00", "2026-03-01T10:00:00.123456789+00:00"] {
            assert!(row >= bound, "{row} {bound}");
        }
        assert!("2026-03-01T10:00:00.000Z" >= "2026-03-01T10:00:00+00:00");
        for later in ["2026-03-01T10:00:00.124+00:00", "2026-03-01T10:00:00.123999999+00:00", "2026-03-01T10:00:01+00:00"] {
            let same_ms = later.starts_with("2026-03-01T10:00:00.123");
            assert_eq!(row < later, !same_ms, "{row} {later}");
        }
    }

    #[test]
    fn unreadable_texts() {
        for s in ["", "now", "2026-03-01", "2026-03-01T10:00:00", "2026-13-01T00:00:00+00:00", "2026-02-30T00:00:00+00:00",
                  "2026-03-01T25:00:00+00:00", "10000-01-01T00:00:00+00:00", "2026-03-01T10:00:00+99:00"] {
            assert!(parse_stored(s).is_none(), "{s:?}");
        }
    }

    #[test]
    fn dates() {
        for s in ["2026-12-31", "2028-02-29", "2038-01-19", "9999-12-31", "0001-01-01"] {
            assert_eq!(parse_date(s).unwrap().to_string(), s);
        }
        for s in ["2026-02-29", "2026-13-01", "2026-00-10", "2026-1-01", "20261231", "2026-12-31 ", "2026/12/31", "", "żżżżż"] {
            assert!(parse_date(s).is_none(), "{s:?}");
        }
        let a = parse_date("2026-12-22").unwrap();
        assert_eq!(days_between(a, parse_date("2027-12-23").unwrap()), 366);
        assert_eq!(days_between(a, parse_date("2026-12-21").unwrap()), -1);
    }

    #[test]
    fn instants() {
        assert_eq!(utc_seconds("1970-01-01T00:00:00").unwrap(), 0);
        assert_eq!(utc_seconds("2038-01-19T03:14:08").unwrap(), 2_147_483_648);
        assert_eq!(utc_seconds("2199-12-31T23:59:59").unwrap(), 7_258_118_399);
        // A leap second reads as the second before it.
        assert_eq!(utc_seconds("2016-12-31T23:59:60").unwrap(), utc_seconds("2016-12-31T23:59:59").unwrap());
        for s in ["2038-02-30T00:00:00", "2038-01-01T24:00:00", "2038-01-01T00:60:00", "2038-01-01T00:00:61"] {
            assert!(utc_seconds(s).is_err(), "{s}");
        }
    }
}
