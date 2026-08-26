//! Timestamps. Everything Ember stores or sends to the UI is RFC 3339
//! (ISO-8601) in UTC with exactly three fractional digits, e.g.
//! `2026-11-14T12:22:36.512Z`. The fixed width matters: it makes the
//! strings sort in time order, which the database relies on.

use time::macros::format_description;
use time::OffsetDateTime;

/// The current time as an RFC 3339 string.
pub fn now_rfc3339() -> String {
    to_rfc3339(OffsetDateTime::now_utc())
}

pub fn to_rfc3339(t: OffsetDateTime) -> String {
    // Not the library's own RFC 3339 formatter: that one drops trailing
    // zeros from the fraction (".5Z", ".51Z"), which breaks text ordering.
    t.to_offset(time::UtcOffset::UTC)
        .format(format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
        ))
        .expect("a UTC timestamp always formats with a fixed description")
}

/// A compact UTC stamp that is safe in file names, e.g. `20261114T122236Z`.
pub fn now_file_stamp() -> String {
    OffsetDateTime::now_utc()
        .format(format_description!(
            "[year][month][day]T[hour][minute][second]Z"
        ))
        .expect("a UTC timestamp always formats with a fixed description")
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::format_description::well_known::Rfc3339;
    use time::macros::datetime;

    #[test]
    fn formats_as_rfc3339_utc_with_milliseconds() {
        let t = datetime!(2026-11-14 12:22:36.512_987_654 UTC);
        assert_eq!(to_rfc3339(t), "2026-11-14T12:22:36.512Z");
    }

    #[test]
    fn converts_other_offsets_to_utc() {
        let t = datetime!(2026-11-14 18:00:00 +05:30);
        assert_eq!(to_rfc3339(t), "2026-11-14T12:30:00.000Z");
    }

    #[test]
    fn always_has_three_fractional_digits_so_text_order_is_time_order() {
        let earlier = datetime!(2026-11-14 12:00:00.5 UTC);
        let later = datetime!(2026-11-14 12:00:00.51 UTC);
        let whole = datetime!(2026-11-14 12:00:01 UTC);
        let strings = [to_rfc3339(earlier), to_rfc3339(later), to_rfc3339(whole)];
        assert_eq!(
            strings,
            [
                "2026-11-14T12:00:00.500Z",
                "2026-11-14T12:00:00.510Z",
                "2026-11-14T12:00:01.000Z"
            ]
        );
        let mut sorted = strings.clone();
        sorted.sort();
        assert_eq!(sorted, strings);
    }

    #[test]
    fn now_round_trips_through_a_strict_parser() {
        let s = now_rfc3339();
        let parsed = OffsetDateTime::parse(&s, &Rfc3339).expect("parses as RFC 3339");
        assert_eq!(parsed.offset(), time::UtcOffset::UTC);
        assert!(s.ends_with('Z'), "{s}");
        // Never the old "<seconds since 1970>Z" shape.
        assert!(s.contains('T') && s.contains('-') && s.contains(':'), "{s}");
    }

    #[test]
    fn file_stamp_has_no_separators_that_upset_file_systems() {
        let s = now_file_stamp();
        assert_eq!(s.len(), 16, "{s}");
        assert!(s.chars().all(|c| c.is_ascii_alphanumeric()), "{s}");
    }
}
