//! Dates as Windows gives them: already in local time, without a time zone.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

impl LocalTime {
    /// Converts an OLE date: days since 30 December 1899, with the time as a fraction of a day.
    ///
    /// The Task Scheduler says "never" with a date of the last century (1899 or 1999, depending on the property):
    /// these become `None`.
    pub fn from_ole_date(date: f64) -> Option<Self> {
        const FIRST_REAL_DAY: f64 = 36526.; // 1 January 2000
        const YEAR_10000: f64 = 2_958_466.;
        if !(FIRST_REAL_DAY..YEAR_10000).contains(&date) {
            return None;
        }
        // Rounded to the second first: 14:05 can arrive as 14:04:59.9999.
        let seconds = (date * 86_400.).round() as i64;
        let (days, second) = (seconds / 86_400, seconds % 86_400);
        let (year, month, day) = civil(days - 25_569);
        Some(Self { year, month, day, hour: (second / 3600) as u32, minute: (second / 60 % 60) as u32 })
    }
}

impl fmt::Display for LocalTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { year, month, day, hour, minute } = self;
        write!(f, "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
    }
}

/// Year, month and day of a number of days since 1 January 1970 (algorithm by Howard Hinnant).
fn civil(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year as i32, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(date: f64) -> Option<String> {
        LocalTime::from_ole_date(date).map(|time| time.to_string())
    }

    #[test]
    fn known_dates() {
        assert_eq!(text(36526.0).as_deref(), Some("2000-01-01 00:00"));
        assert_eq!(text(45351.5).as_deref(), Some("2024-02-29 12:00"));
        assert_eq!(text(46380.25).as_deref(), Some("2026-12-24 06:00"));
        assert_eq!(text(46_387.999_999_99).as_deref(), Some("2027-01-01 00:00"));
    }

    #[test]
    fn a_time_just_below_the_minute_is_not_truncated() {
        let date = 46380. + (14. * 60. + 5.) / 1440. - 1e-9;
        assert_eq!(text(date).as_deref(), Some("2026-12-24 14:05"));
    }

    #[test]
    fn never_is_not_a_date() {
        for date in [0., 36494., -1., f64::NAN, f64::INFINITY] {
            assert_eq!(text(date), None);
        }
    }
}
