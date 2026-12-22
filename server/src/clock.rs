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

use jiff::civil::DateTime;
use jiff::tz::Offset;

pub use jiff::civil::Date;
pub use jiff::SignedDuration as Duration;
pub use jiff::Timestamp;

pub fn now() -> Timestamp {
    Timestamp::now()
}

pub fn secs(n: i64) -> Duration {
    Duration::from_secs(n)
}

/// The UTC calendar fields of `t`, whole and fraction apart.
fn utc(t: Timestamp) -> DateTime {
    Offset::UTC.to_datetime(t)
}

fn to_seconds(d: DateTime) -> String {
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", d.year(), d.month(), d.day(), d.hour(), d.minute(), d.second())
}

// Written out by hand: the library's own formats use `Z`, which would break
// the text ordering against the `+00:00` rows already stored.
pub fn stored(t: Timestamp) -> String {
    let d = utc(t);
    let ns = d.subsec_nanosecond();
    let fraction = if ns == 0 {
        String::new()
    } else if ns % 1_000_000 == 0 {
        format!(".{:03}", ns / 1_000_000)
    } else if ns % 1_000 == 0 {
        format!(".{:06}", ns / 1_000)
    } else {
        format!(".{ns:09}")
    };
    format!("{}{fraction}+00:00", to_seconds(d))
}

/// [`stored`] of the current time.
pub fn now_stored() -> String {
    stored(now())
}

pub fn millis_z(t: Timestamp) -> String {
    let d = utc(t);
    format!("{}.{:03}Z", to_seconds(d), d.subsec_nanosecond() / 1_000_000)
}

/// Reads a stored timestamp. `None` must be treated as "expired".
pub fn parse_stored(s: &str) -> Option<Timestamp> {
    s.parse::<Timestamp>().ok()
}

pub fn today() -> Date {
    utc(now()).date()
}

/// Exactly `YYYY-MM-DD`, a date that exists.
pub fn parse_date(s: &str) -> Option<Date> {
    let b = s.as_bytes();
    let shape_ok = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    if !shape_ok {
        return None;
    }
    Date::new(s[..4].parse().ok()?, s[5..7].parse().ok()?, s[8..].parse().ok()?).ok()
}

#[cfg(test)]
pub fn add_days(d: Date, days: i64) -> Date {
    d + Duration::from_hours(24 * days)
}

/// Whole days from `from` to `to` (negative when `to` is earlier).
pub fn days_between(from: Date, to: Date) -> i64 {
    from.duration_until(to).as_secs() / 86_400
}

/// Seconds since the epoch of `YYYY-MM-DDTHH:MM:SS` read as UTC. A second of
/// `60` reads as `59`. Computed from the calendar fields, so that any year up
/// to 9999 has a value and the caller can check its own range.
pub fn utc_seconds(s: &str) -> Result<i64, String> {
    let d: DateTime = s.parse().map_err(|e: jiff::Error| e.to_string())?;
    let days = days_between(Date::constant(1970, 1, 1), d.date());
    Ok(days * 86_400 + i64::from(d.hour()) * 3600 + i64::from(d.minute()) * 60 + i64::from(d.second()))
}

/// Seconds since the epoch, now.
pub fn unix_now() -> i64 {
    now().as_second()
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
        // The last instant the library holds. A later stored text reads as
        // unreadable, which the expiry checks treat as expired; the server
        // never writes one (no timestamp is more than a day ahead).
        assert_eq!(stored(parse_stored("9999-12-30T22:00:00+00:00").unwrap()), "9999-12-30T22:00:00+00:00");
        assert!(parse_stored("9999-12-31T23:59:59+00:00").is_none());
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
        assert_eq!(utc_seconds("9999-12-31T23:59:59").unwrap(), 253_402_300_799);
        assert_eq!(utc_seconds("1999-12-31T23:59:59").unwrap(), 946_684_799);
        // A leap second reads as the second before it.
        assert_eq!(utc_seconds("2016-12-31T23:59:60").unwrap(), utc_seconds("2016-12-31T23:59:59").unwrap());
        for s in ["2038-02-30T00:00:00", "2038-01-01T24:00:00", "2038-01-01T00:60:00", "2038-01-01T00:00:61"] {
            assert!(utc_seconds(s).is_err(), "{s}");
        }
    }
}
