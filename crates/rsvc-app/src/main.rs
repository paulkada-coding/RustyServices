#![windows_subsystem = "windows"]

#[cfg(feature = "bench")]
mod bench;
mod details;
mod history;
mod link;
mod preview;
mod table;
mod text;
mod window;

use gpui_kit::*;
use link::Link;
use window::MainWindow;

fn main() {
    #[cfg(feature = "bench")]
    let mut bench = bench::Options::from_args();

    // Before the interface, which takes some time to start: the services are read meanwhile.
    let link = Link::to_windows();

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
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
            window_min_size: Some(size(px(760.), px(400.))),
            titlebar: Some(TitlebarOptions { title: Some(text::APP_NAME.into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| MainWindow::new(link, window, cx));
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
