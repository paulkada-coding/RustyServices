//! Dates as Windows gives them: already in local time, without a time zone, except where it says otherwise.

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

    /// Converts the time of a file, which is in UTC: tenths of a microsecond since 1 January 1601. As above, a date before
    /// 2000 is not a real one.
    pub fn from_file_time(time: u64) -> Option<Self> {
        const FROM_1601_TO_1970: i64 = 11_644_473_600;
        const FIRST_REAL_DAY: i64 = 10_957; // 1 January 2000
        const YEAR_10000: i64 = 2_932_897;
        let seconds = (time / 10_000_000) as i64 - FROM_1601_TO_1970;
        let (days, second) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
        if !(FIRST_REAL_DAY..YEAR_10000).contains(&days) {
            return None;
        }
        let (year, month, day) = civil(days);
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

impl LocalTime {
    /// Reads the date and time of `2026-12-24T14:05:00`, with the time zone if there is one: `(time, Some(minutes))`
    /// means that the time is that many minutes ahead of UTC.
    pub fn parse(text: &str) -> Option<(Self, Option<i32>)> {
        let (date, rest) = text.trim().split_once('T')?;
        let mut date = date.splitn(3, '-');
        let (year, month, day) = (date.next()?, date.next()?, date.next()?);
        let zone_at = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
        let (clock, zone) = rest.split_at(zone_at);
        let mut clock = clock.split(':');
        let time = Self {
            year: year.parse().ok()?,
            month: month.parse().ok().filter(|month| (1..=12).contains(month))?,
            day: day.parse().ok().filter(|day| (1..=31).contains(day))?,
            hour: clock.next()?.parse().ok().filter(|hour| *hour < 24)?,
            minute: clock.next()?.parse().ok().filter(|minute| *minute < 60)?,
        };
        let zone = match zone.chars().next() {
            None => None,
            Some('Z') => Some(0),
            Some(sign) => {
                let (hours, minutes) = zone[1..].split_once(':')?;
                let number = |text: &str, below: i32| {
                    text.parse::<i32>().ok().filter(|number| (0..below).contains(number))
                };
                let minutes: i32 = number(hours, 24)? * 60 + number(minutes, 60)?;
                Some(if sign == '-' { -minutes } else { minutes })
            }
        };
        Some((time, zone))
    }

    /// Minutes from 1 January 1970, if this time is in UTC.
    pub fn minutes_from_1970(self) -> i64 {
        days(self.year, self.month, self.day) * 1440 + i64::from(self.hour * 60 + self.minute)
    }

    pub fn plus_minutes(self, minutes: i32) -> Self {
        let total = self.minutes_from_1970() + i64::from(minutes);
        let (year, month, day) = civil(total.div_euclid(1440));
        let minute = total.rem_euclid(1440) as u32;
        Self { year, month, day, hour: minute / 60, minute: minute % 60 }
    }
}

/// Seconds of a duration such as `PT15M` or `P1DT12H`. Months and years, which have no fixed length, are refused.
pub fn parse_duration(text: &str) -> Option<u64> {
    let mut seconds = 0;
    let mut number = String::new();
    let mut in_time = false;
    for c in text.trim().strip_prefix('P')?.chars() {
        match c {
            '0'..='9' => number.push(c),
            'T' => in_time = true,
            _ => {
                let unit = match (c, in_time) {
                    ('W', false) => 604_800,
                    ('D', false) => 86_400,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
                seconds += std::mem::take(&mut number).parse::<u64>().ok()?.checked_mul(unit)?;
            }
        }
    }
    (number.is_empty() && seconds > 0).then_some(seconds)
}

/// The opposite of [`civil`].
fn days(year: i32, month: u32, day: u32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted_month = i64::from(if month > 2 { month - 3 } else { month + 9 });
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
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
    fn times_of_files() {
        let text = |time| LocalTime::from_file_time(time).map(|time| time.to_string());
        assert_eq!(text(134_426_898_590_000_000).as_deref(), Some("2026-12-25 16:30"));
        assert_eq!(text(125_911_584_000_000_000).as_deref(), Some("2000-01-01 00:00"));
        assert_eq!(text(125_911_583_999_999_999), None);
        assert_eq!(text(0), None);
        assert_eq!(text(u64::MAX), None);
    }

    #[test]
    fn a_time_just_below_the_minute_is_not_truncated() {
        let date = 46380. + (14. * 60. + 5.) / 1440. - 1e-9;
        assert_eq!(text(date).as_deref(), Some("2026-12-24 14:05"));
    }

    #[test]
    fn times_written_in_the_definitions() {
        let parse = |text| LocalTime::parse(text).map(|(time, zone)| (time.to_string(), zone));
        assert_eq!(parse("2026-12-24T14:05:00"), Some(("2026-12-24 14:05".into(), None)));
        assert_eq!(parse("2026-12-24T14:05:00.123Z"), Some(("2026-12-24 14:05".into(), Some(0))));
        assert_eq!(parse("2026-12-24T14:05:00-03:30"), Some(("2026-12-24 14:05".into(), Some(-210))));
        let zones = ["2026-12-24T14:05:00+99999999:00", "2026-12-24T14:05:00-01:99"];
        let dates = ["", "2026-12-24", "2026-13-24T14:05:00", "2026-12-24T25:05:00", "T"];
        for wrong in dates.into_iter().chain(zones) {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn minutes_from_1970() {
        let minutes = |text| LocalTime::parse(text).unwrap().0.minutes_from_1970();
        assert_eq!(minutes("1970-01-02T01:01:00"), 1501);
        assert_eq!(minutes("2026-12-26T11:38:28"), 1_798_285_108 / 60);
    }

    #[test]
    fn moving_a_time() {
        let (time, _) = LocalTime::parse("2027-01-01T00:30:00").unwrap();
        assert_eq!(time.plus_minutes(-60).to_string(), "2026-12-31 23:30");
        let (time, _) = LocalTime::parse("2024-02-28T23:30:00").unwrap();
        assert_eq!(time.plus_minutes(60).to_string(), "2024-02-29 00:30");
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("PT15M"), Some(900));
        assert_eq!(parse_duration("P1DT12H"), Some(129_600));
        for wrong in ["", "P", "PT", "P1M", "15M", "PT5", "PT0S"] {
            assert_eq!(parse_duration(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn never_is_not_a_date() {
        for date in [0., 36494., -1., f64::NAN, f64::INFINITY] {
            assert_eq!(text(date), None);
        }
    }
}
