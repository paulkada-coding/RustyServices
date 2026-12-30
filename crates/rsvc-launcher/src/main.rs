//! What Windows starts to open any `.msc` file while the app replaces a console. It opens the app for those
//! that the user chose; everything else goes to `mmc.exe`, and so does everything if something here does not work.

#![windows_subsystem = "windows"]

use rsvc_platform::{
    approval::let_others_come_forward,
    console::{self, Console},
    helper::APP_FILE,
    instance::Show,
    privilege::is_raised,
    replacement::Consoles,
};
use std::{
    ffi::OsString,
    io,
    process::Command,
    thread,
    time::{Duration, Instant},
};

/// An app that cannot start, for example because of the graphics, ends sooner than this.
const TRIAL: Duration = Duration::from_secs(5);

fn main() {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    // The first word is ours, and says which consoles the user wants to replace. The others are for who opens the file.
    let replaced = arguments.first().and_then(|first| Consoles::from_argument(first)).unwrap_or_default();
    let rest = arguments.get(1..).unwrap_or_default();
    // The app never runs with full rights: if who asks has them, they get the console of Windows, as before.
    let console =
        console::replaceable(rest).filter(|console| replaced.has(*console) && is_raised() == Ok(false));
    if !console.is_some_and(|console| open_app(console).unwrap_or(false)) {
        // There is nobody to tell: whoever asked for the file sees that nothing opened.
        let _ = console::pass_on();
    }
}

/// Whether the app is there to stay, was closed by the user, or has shown the window that was already open.
fn open_app(console: Console) -> io::Result<bool> {
    let mut command = Command::new(std::env::current_exe()?.with_file_name(APP_FILE));
    let show = match console {
        Console::Services => Show::Services,
        Console::TaskScheduler => Show::Tasks,
        Console::EventViewer => Show::EventLogs,
    };
    command.args(show.argument());
    let_others_come_forward();
    let mut app = command.spawn()?;
    let end = Instant::now() + TRIAL;
    while Instant::now() < end {
        if let Some(status) = app.try_wait()? {
            return Ok(status.success());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(true)
}
