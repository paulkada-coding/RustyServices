#![windows_subsystem = "windows"]

#[cfg(feature = "bench")]
mod bench;
mod table;
mod text;
mod window;

use gpui_kit::*;
use window::MainWindow;

fn main() {
    #[cfg(feature = "bench")]
    let mut bench = bench::Options::from_args();

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut bench {
            bench.step("GPUI ready");
        }
        gpui_kit::init(cx);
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

        let bounds = Bounds::centered(None, size(px(980.), px(640.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(560.), px(320.))),
            titlebar: Some(TitlebarOptions { title: Some(text::APP_NAME.into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| MainWindow::new(window, cx));
            #[cfg(feature = "bench")]
            if let Some(mut options) = bench {
                options.step("window created");
                bench::start(options, view.read(cx).table().clone(), window);
            }
            view
        })
        .detach_and_log_err(cx);
    });
}
