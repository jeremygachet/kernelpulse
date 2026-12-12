//! Local-time formatting of Unix timestamps (the system zone, through `jiff`).

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// `ts` (Unix seconds, fractions dropped) formatted with the `strftime` pattern `pattern` in the
/// local time zone. Empty when `ts` is outside the range a calendar can hold.
pub fn format_local(ts: f64, pattern: &str) -> String {
    format_in(ts, &TimeZone::system(), pattern)
}

/// Like [`format_local`], in the given zone.
pub fn format_in(ts: f64, zone: &TimeZone, pattern: &str) -> String {
    Timestamp::from_second(ts as i64)
        .map(|t| {
            t.to_zoned_datetime(zone.clone())
                .strftime(pattern)
                .to_string()
        })
        .unwrap_or_default()
}

/// Offset of the local time zone from UTC now, in seconds.
pub fn local_utc_offset_secs() -> i32 {
    TimeZone::system().to_offset(Timestamp::now()).seconds()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::Offset;

    const T0: f64 = 1_700_000_000.0; // 2023-11-14 22:13:20 UTC

    fn fixed(hours: i8) -> TimeZone {
        TimeZone::fixed(Offset::constant(hours))
    }

    #[test]
    fn formats_in_the_given_zone() {
        assert_eq!(
            format_in(T0, &TimeZone::UTC, "%Y-%m-%d %H:%M"),
            "2023-11-14 22:13"
        );
        assert_eq!(
            format_in(T0, &fixed(2), "%Y-%m-%d %H:%M:%S"),
            "2023-11-15 00:13:20"
        );
        assert_eq!(
            format_in(T0, &fixed(-5), "%d/%m %H:%M:%S"),
            "14/11 17:13:20"
        );
    }

    #[test]
    fn out_of_range_timestamps_give_an_empty_string() {
        assert_eq!(format_in(1e18, &TimeZone::UTC, "%H:%M"), "");
        assert_eq!(format_in(f64::MAX, &TimeZone::UTC, "%H:%M"), "");
        assert_eq!(format_in(f64::NEG_INFINITY, &TimeZone::UTC, "%H:%M"), "");
    }

    #[test]
    fn nan_is_the_epoch() {
        assert_eq!(
            format_in(f64::NAN, &TimeZone::UTC, "%Y-%m-%d %H:%M"),
            "1970-01-01 00:00"
        );
    }

    #[test]
    fn local_offset_is_a_plausible_zone_offset() {
        let offset = local_utc_offset_secs();
        assert!((-12 * 3600..=14 * 3600).contains(&offset), "{offset}");
        assert_eq!(offset % (15 * 60), 0, "{offset}");
    }
}
