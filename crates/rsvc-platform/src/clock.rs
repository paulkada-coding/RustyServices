use rsvc_core::time::LocalTime;
use windows::Win32::{
    Foundation::SYSTEMTIME,
    System::{SystemInformation::GetLocalTime, Time::SystemTimeToTzSpecificLocalTimeEx},
};

pub fn now() -> LocalTime {
    // SAFETY: no input, and it returns a plain structure.
    let time = unsafe { GetLocalTime() };
    LocalTime {
        year: time.wYear.into(),
        month: time.wMonth.into(),
        day: time.wDay.into(),
        hour: time.wHour.into(),
        minute: time.wMinute.into(),
    }
}

/// How many minutes this PC is ahead of UTC at a given UTC time, daylight saving included.
pub fn utc_offset(utc: LocalTime) -> Option<i32> {
    let from = SYSTEMTIME {
        wYear: utc.year.try_into().ok()?,
        wMonth: utc.month as u16,
        wDay: utc.day as u16,
        wHour: utc.hour as u16,
        wMinute: utc.minute as u16,
        ..Default::default()
    };
    let mut to = SYSTEMTIME::default();
    // SAFETY: both structures live until the end of the call; the missing one means the time zone of this PC.
    unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &from, &mut to).ok()? };
    let date = |time: &SYSTEMTIME| (time.wYear, time.wMonth, time.wDay);
    let minutes = |time: &SYSTEMTIME| i32::from(time.wHour) * 60 + i32::from(time.wMinute);
    Some(minutes(&to) - minutes(&from) + 1440 * date(&to).cmp(&date(&from)) as i32)
}

/// Converts a local time of this PC to UTC, accounting for daylight saving at that date.
pub fn local_to_utc(local: LocalTime) -> LocalTime {
    local_to_utc_with(local, utc_offset)
}

fn local_to_utc_with(local: LocalTime, offset_at_utc: impl Fn(LocalTime) -> Option<i32>) -> LocalTime {
    let first = offset_at_utc(local).unwrap_or_default();
    let candidate = local.plus_minutes(-first);
    let refined = offset_at_utc(candidate).unwrap_or(first);
    local.plus_minutes(-refined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_is_that_of_a_real_time_zone() {
        for text in ["2026-01-01T00:10:00", "2026-07-01T23:50:00"] {
            let offset = utc_offset(LocalTime::parse(text).unwrap().0).unwrap();
            assert!((-12 * 60..=14 * 60).contains(&offset) && offset % 15 == 0, "{offset}");
        }
    }

    #[test]
    fn local_to_utc_handles_dst_transition_and_round_trips() {
        // Simulated Europe/Rome spring-forward at 2026-03-29 01:00 UTC (+60 -> +120).
        let transition = LocalTime { year: 2026, month: 3, day: 29, hour: 1, minute: 0 };
        let rome = |utc: LocalTime| Some(if utc >= transition { 120 } else { 60 });
        let before = LocalTime { year: 2026, month: 3, day: 29, hour: 1, minute: 30 };
        assert_eq!(
            local_to_utc_with(before, rome),
            LocalTime { year: 2026, month: 3, day: 29, hour: 0, minute: 30 }
        );
        let after = LocalTime { year: 2026, month: 3, day: 29, hour: 3, minute: 30 };
        assert_eq!(
            local_to_utc_with(after, rome),
            LocalTime { year: 2026, month: 3, day: 29, hour: 1, minute: 30 }
        );

        // Real PC round-trip.
        let sample = LocalTime { year: 2026, month: 12, day: 27, hour: 12, minute: 0 };
        let utc = local_to_utc(sample);
        let back = utc.plus_minutes(utc_offset(utc).unwrap_or_default());
        assert_eq!(back, sample);
    }
}
