//! Started by the app through the permission prompt of Windows. It has no window, and ends with the app or after some
//! time without requests. Started with `--consoles=...` it only chooses in place of which consoles the app opens.

#![windows_subsystem = "windows"]

use rsvc_helper::{Activity, Executor, serve};
use rsvc_platform::{
    helper::is_our_app,
    pipe::{connect, peer_user},
    replacement::{self, Consoles},
};
use std::{process::exit, sync::Arc, thread, time::Duration};

const IDLE: Duration = Duration::from_secs(5 * 60);

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(name), None) = (arguments.next(), arguments.next()) else { exit(2) };
    if let Some(consoles) = Consoles::from_argument(name.as_ref()) {
        exit(replacement::replace(consoles) as i32);
    }
    let Ok(mut pipe) = connect(&name, is_our_app) else { exit(3) };
    // On a standard account the prompt is answered by another user, but the tasks belong to the one of the app.
    let Ok(user) = peer_user(&pipe) else { exit(4) };

    let activity = Arc::new(Activity::default());
    let watched = activity.clone();
    // The main thread waits for a request without a limit: this one ends the program.
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(5));
            watched.if_idle_for(IDLE, || exit(0));
        }
    });

    let mut executor = Executor {
        services: rsvc_services::WindowsServices::default(),
        tasks: rsvc_tasks::WindowsTasks::for_user(user),
        patience: Duration::from_secs(60),
        interval: Duration::from_millis(100),
    };
    // It always ends with an error: normally, that the app has closed the pipe.
    let _ = serve(&mut pipe, &mut executor, &activity);
}
