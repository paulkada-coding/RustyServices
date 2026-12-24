use rsvc_core::time::LocalTime;
use windows::Win32::System::SystemInformation::GetLocalTime;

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
