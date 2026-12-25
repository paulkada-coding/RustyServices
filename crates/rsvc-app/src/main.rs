#![windows_subsystem = "windows"]

mod actions;
#[cfg(feature = "bench")]
mod bench;
mod details;
mod heat;
mod history;
mod icons;
mod link;
mod look;
mod preview;
mod properties;
mod table;
mod text;
mod window;

use gpui_kit::{component::TitleBar, *};
use link::Link;
use rsvc_core::row::EntryKind;
use window::MainWindow;

fn main() {
    #[cfg(feature = "bench")]
    let mut bench = bench::Options::from_args();

    // From `rsvc-launcher`, in place of the Task Scheduler.
    let shows_tasks = std::env::args_os().nth(1).is_some_and(|argument| argument == "--tasks");
    // Before the interface, which takes some time to start: the services are read meanwhile.
    let link = Link::to_windows();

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
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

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
            let view = cx.new(|cx| MainWindow::new(link, window, cx));
            if shows_tasks {
                view.update(cx, |view, cx| view.set_kind(EntryKind::Task, cx));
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
