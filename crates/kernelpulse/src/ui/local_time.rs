//! Local-time formatting of Unix timestamps (the system zone, through `jiff`).

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kernelpulse_core::lang::Lang;

/// `ts` (Unix seconds, fractions dropped) formatted with the `strftime` pattern `pattern` in the
/// local time zone. Empty when `ts` is outside the range a calendar can hold.
pub fn format_local(ts: f64, pattern: &str) -> String {
    format_in(ts, &TimeZone::system(), pattern)
}

/// Like [`format_local`], in the given zone.
pub fn format_in(ts: f64, zone: &TimeZone, pattern: &str) -> String {
    Timestamp::from_second(ts.floor() as i64)
        .map(|t| {
            t.to_zoned_datetime(zone.clone())
                .strftime(pattern)
                .to_string()
        })
        .unwrap_or_default()
}

const MONTHS_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS_FR: [&str; 12] = [
    "janv.",
    "f\u{e9}vr.",
    "mars",
    "avr.",
    "mai",
    "juin",
    "juil.",
    "ao\u{fb}t",
    "sept.",
    "oct.",
    "nov.",
    "d\u{e9}c.",
];

/// The period `from` to `to` (Unix seconds) as a label that reads after a verb or a colon
/// (`report of 14 Dec - 19 Dec`), in the dates of `zone`: the day and the month, with the year
/// when the period does not stay in one year, and the hours when it stays in one day. Empty
/// dates for a time no calendar can hold.
pub fn period_label(from: f64, to: f64, zone: &TimeZone, lang: Lang) -> String {
    let template = |key: &str| crate::i18n::lookup(lang, key).unwrap_or_default();
    let at = |ts: f64| Timestamp::from_second(ts.floor() as i64).map(|t| zone.to_datetime(t));
    let (Ok(a), Ok(b)) = (at(from), at(to)) else {
        let none = [("from", String::new()), ("to", String::new())];
        return crate::i18n::format_template(template("ai_report.label"), &none);
    };
    let months = match lang {
        Lang::En => MONTHS_EN,
        Lang::Fr => MONTHS_FR,
    };
    let day = |d: jiff::civil::DateTime, year: bool| {
        let text = format!("{} {}", d.day(), months[usize::from(d.month() as u8) - 1]);
        if year {
            format!("{text} {}", d.year())
        } else {
            text
        }
    };
    let hour = |d: jiff::civil::DateTime| format!("{:02}:{:02}", d.hour(), d.minute());
    if a.date() == b.date() {
        let args = [("day", day(a, false)), ("from", hour(a)), ("to", hour(b))];
        crate::i18n::format_template(template("ai_report.label_day"), &args)
    } else {
        let year = a.year() != b.year();
        let args = [("from", day(a, year)), ("to", day(b, year))];
        crate::i18n::format_template(template("ai_report.label"), &args)
    }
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
    fn a_report_period_reads_after_a_verb_in_both_languages() {
        let zone = fixed(1);
        // 14 Dec 2026 13:00 to 19 Dec 2026 13:00, local.
        let (from, to) = (1_797_249_600.0, 1_797_681_600.0);
        assert_eq!(
            period_label(from, to, &zone, Lang::En),
            "report of 14 Dec - 19 Dec"
        );
        assert_eq!(
            period_label(from, to, &zone, Lang::Fr),
            "point du 14 d\u{e9}c. au 19 d\u{e9}c."
        );
        // Within one day the hours say which part of it.
        let (from, to) = (1_797_753_900.0, 1_797_759_000.0);
        assert_eq!(
            period_label(from, to, &zone, Lang::En),
            "report of 20 Dec, 09:05 - 10:30"
        );
        assert_eq!(
            period_label(from, to, &zone, Lang::Fr),
            "point du 20 d\u{e9}c., de 09:05 \u{e0} 10:30"
        );
        // Over a new year the years are said.
        let (from, to) = (1_797_249_600.0, 1_798_891_200.0);
        assert_eq!(
            period_label(from, to, &zone, Lang::En),
            "report of 14 Dec 2026 - 2 Jan 2027"
        );
        // The zone decides the day: 23:30 UTC is already the next day at +01:00.
        let late = 1_798_759_800.0;
        assert_eq!(
            period_label(late - 86_400.0, late, &zone, Lang::En),
            "report of 31 Dec 2026 - 1 Jan 2027"
        );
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
}
