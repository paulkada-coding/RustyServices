#![windows_subsystem = "windows"]

mod actions;
#[cfg(feature = "bench")]
mod bench;
mod details;
mod event_logs;
mod heat;
mod history;
mod icons;
mod link;
mod look;
mod preview;
mod properties;
mod records;
mod registry;
mod sized_panel;
mod status_bar;
mod table;
mod text;
mod window;

use gpui_kit::{component::TitleBar, *};
use link::Link;
use rsvc_platform::{
    instance::{self, Instance, Show},
    update,
};
use window::MainWindow;

fn main() {
    if let Some(code) = registry::cli::try_run_from_env() {
        std::process::exit(code);
    }

    #[cfg(feature = "bench")]
    let mut bench = bench::Options::from_args();

    // The argument comes from `rsvc-launcher`, in place of a console of Windows.
    let argument = std::env::args_os().nth(1);
    let show = Show::from_argument(argument.as_deref());
    // Open until this one has its window. It is not another copy to bring to the front.
    let previous = update::previous(argument.as_deref());
    let instance = match previous {
        Some(_) => None,
        None => match instance::start(show) {
            Ok(None) => return,
            Ok(instance) => instance,
            // One window more is better than none.
            Err(_) => None,
        },
    };
    // Before the interface, which takes some time to start: the services are read meanwhile.
    let link = Link::to_windows(previous.is_some());

    gpui_kit::application().with_assets(icons::Assets).run(move |cx| {
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut bench {
            bench.step("GPUI ready");
        }
        gpui_kit::init(cx);
        window::bind_keys(cx);
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut bench {
            bench.step("components ready");
        }
        cx.on_window_closed(|cx, _| {
            registry::window::close_if_main_closed(cx);
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.on_app_quit(registry::flush_on_quit).detach();
        cx.on_app_quit(|cx| cx.background_spawn(async { link::delete_copies() })).detach();

        let bounds = Bounds::centered(None, size(px(1310.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(760.), px(450.))),
            // The window draws its title bar by itself; the name is still what Windows shows elsewhere.
            titlebar: Some(TitlebarOptions {
                title: Some(text::APP_NAME.into()),
                ..TitleBar::title_bar_options()
            }),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            registry::window::set_main_window(window.window_handle(), cx);
            let view = cx.new(|cx| MainWindow::new(link, window, cx));
            view.update(cx, |view, cx| view.show_kind(show, window, cx));
            if let Some(instance) = instance {
                come_forward_when_asked(instance, view.downgrade(), window, cx);
            }
            if let Some(previous) = previous {
                window.activate_window();
                take_the_place_of(previous, view.downgrade(), window, cx);
            }
            #[cfg(feature = "bench")]
            if let Some(mut options) = bench {
                options.step("window created");
                bench::start(options, view.clone(), window, cx);
            }
            view
        })
        .detach_and_log_err(cx);
    });
}

/// After an update: from when the previous version has ended, who opens the app again gets this window.
fn take_the_place_of(previous: u32, view: WeakEntity<MainWindow>, window: &Window, cx: &App) {
    let instance = cx.background_spawn(async move {
        update::wait_for_previous(previous);
        instance::start(Show::Window)
    });
    window
        .spawn(cx, async move |cx| {
            // Another copy may have been opened meanwhile: then there are two windows, as after an error.
            if let Ok(Some(instance)) = instance.await {
                cx.update(|window, cx| come_forward_when_asked(instance, view, window, cx)).ok();
            }
        })
        .detach();
}

/// The app was opened again: this window takes the place of a second one.
fn come_forward_when_asked(instance: Instance, view: WeakEntity<MainWindow>, window: &Window, cx: &App) {
    let (sender, requests) = async_channel::unbounded();
    instance.listen(move |show| {
        // It fails only when the window is already closed.
        let _ = sender.try_send(show);
    });
    window
        .spawn(cx, async move |cx| {
            while let Ok(show) = requests.recv().await {
                let is_shown = cx.update(|window, cx| {
                    window.activate_window();
                    view.update(cx, |view, cx| view.show_kind(show, window, cx)).is_ok()
                });
                if !is_shown.unwrap_or(false) {
                    break;
                }
                instance.shown();
            }
        })
        .detach();
}
