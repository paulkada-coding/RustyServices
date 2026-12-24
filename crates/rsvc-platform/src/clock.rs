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
}
