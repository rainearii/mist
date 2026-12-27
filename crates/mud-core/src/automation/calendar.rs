//! Fixed-time timers recur by local calendar day, including across clock changes.
use jiff::{
    tz::{AmbiguousOffset, TimeZone},
    Timestamp, ZonedDateTime,
};

pub(super) fn now() -> ZonedDateTime {
    let zone = TimeZone::try_system().unwrap_or_else(|_| {
        static WARN: std::sync::Once = std::sync::Once::new();
        WARN.call_once(|| {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "Cannot determine the local time zone. Calendar timers will use UTC."
            );
        });
        TimeZone::UTC
    });
    Timestamp::now().to_zoned_datetime(zone)
}

/// Next strictly future Unix timestamp in milliseconds. `at` is milliseconds
/// since local midnight, not elapsed time since the start of that day.
pub(super) fn next(now: &ZonedDateTime, at: u64) -> Option<i64> {
    if at >= 86_400_000 {
        return None;
    }
    let mut day = now.date();
    for _ in 0..3 {
        let wall = day.at(
            (at / 3_600_000) as i8,
            (at / 60_000 % 60) as i8,
            (at / 1000 % 60) as i8,
            (at % 1000) as i32 * 1_000_000,
        );
        let candidate = now.time_zone().to_ambiguous_timestamp(wall);
        // A skipped clock time has no occurrence. During a fold only
        // the first occurrence counts, even if it has already passed.
        if !matches!(candidate.offset(), AmbiguousOffset::Gap { .. }) {
            let first = candidate.earlier().ok()?;
            if first > now.timestamp() {
                return Some(first.as_millisecond());
            }
        }
        day = day.tomorrow().ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::Offset;

    #[test]
    fn local_midnight_and_millisecond_boundaries() {
        let stamp: Timestamp = "2028-02-28T23:59:59.998+05:30".parse().unwrap();
        let now = stamp.to_zoned_datetime(TimeZone::fixed(Offset::from_seconds(19800).unwrap()));
        assert_eq!(next(&now, 86_399_999), Some(stamp.as_millisecond() + 1));
        assert_eq!(next(&now, 0), Some(stamp.as_millisecond() + 2));
        assert_eq!(next(&now, 86_399_998), Some(stamp.as_millisecond() + 86_400_000));
        assert_eq!(next(&now, 86_400_000), None);
        assert_eq!(next(&now, u64::MAX), None);
    }

    fn eastern(s: &str) -> ZonedDateTime {
        // Explicit transition rules keep this test independent of OS zone data.
        let zone = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        s.parse::<Timestamp>().unwrap().to_zoned_datetime(zone)
    }

    #[test]
    fn spring_gap_skips_the_missing_day() {
        let now = eastern("2026-03-07T03:00:00-05:00");
        let expected = eastern("2026-03-09T02:30:00-04:00");
        assert_eq!(next(&now, 9_000_000), Some(expected.timestamp().as_millisecond()));
    }

    #[test]
    fn autumn_fold_fires_only_at_the_earlier_instant() {
        let before = eastern("2026-11-01T01:00:00-04:00");
        let early = eastern("2026-11-01T01:30:00-04:00");
        let tomorrow = eastern("2026-11-02T01:30:00-05:00");
        assert_eq!(next(&before, 5_400_000), Some(early.timestamp().as_millisecond()));
        assert_eq!(next(&early, 5_400_000), Some(tomorrow.timestamp().as_millisecond()));
    }
}
