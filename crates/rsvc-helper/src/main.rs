//! Started by the app through the permission prompt of Windows. It has no window, and ends with the app, or when the app
//! closes their pipe, or after some time without requests, unless it was started to stay with `--until-locked`. Started with
//! `--consoles=...` it only chooses in place of which consoles the app opens, and with `--update` it only installs a new version.

#![windows_subsystem = "windows"]

use rsvc_core::update::{Reply, accept};
use rsvc_helper::{Activity, Executor, Purpose, purpose, serve};
use rsvc_platform::{
    helper::is_our_app,
    pipe::{connect, peer_user},
    replacement,
    seal::ProjectSeal,
    update::{WindowsInstaller, installed_version},
};
use std::{process::exit, sync::Arc, thread, time::Duration};

const IDLE: Duration = Duration::from_secs(5 * 60);

fn main() {
    let (name, until_locked) = match purpose(std::env::args().skip(1)) {
        Some(Purpose::Serve { pipe, until_locked }) => (pipe, until_locked),
        Some(Purpose::Replace(consoles)) => exit(replacement::replace(consoles) as i32),
        Some(Purpose::Update { pipe }) => exit(update(&pipe)),
        None => exit(2),
    };
    let Ok(mut pipe) = connect(&name, is_our_app) else { exit(3) };
    // On a standard account the prompt is answered by another user, but the tasks belong to the one of the app.
    let Ok(user) = peer_user(&pipe) else { exit(4) };

    let activity = Arc::new(Activity::default());
    let watched = activity.clone();
    if !until_locked {
        // The main thread waits for a request without a limit: this one ends the program.
        thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_secs(5));
                watched.if_idle_for(IDLE, || exit(0));
            }
        });
    }

    let mut executor = Executor {
        services: rsvc_services::WindowsServices::default(),
        logs: rsvc_events::change::WindowsLogControl::for_user(user.clone()),
        tasks: rsvc_tasks::WindowsTasks::for_user(user),
        startup: rsvc_startup::WindowsStartup::for_everyone(),
        patience: Duration::from_secs(60),
        interval: Duration::from_millis(100),
    };
    // It always ends with an error: normally, that the app has closed the pipe.
    let _ = serve(&mut pipe, &mut executor, &activity);
}

/// The app hears how it went from the pipe. The number is only for who looks at this program.
fn update(name: &str) -> i32 {
    let Ok(mut pipe) = connect(name, is_our_app) else { return 3 };
    let Ok(mut installer) = WindowsInstaller::new(&pipe) else { return 4 };
    let reply = accept(&mut pipe, &ProjectSeal::new(), installed_version(), &mut installer);
    // The app of before must not wait for what follows.
    drop(pipe);
    installer.clean();
    if matches!(reply, Ok(Reply::Installed)) { 0 } else { 5 }
}
