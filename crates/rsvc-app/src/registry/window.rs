//! Secondary standalone Registry window opened via "New window" in `⋯`.
//!
//! Each secondary window owns its own `Registry`, `Reader`, and `Long` worker threads (which exit as soon
//! as the window closes), does not write `registry.json`, and closes automatically if the main window closes.

use crate::{
    link::RegistryLink,
    look,
    registry::{NewWindow, OpenEditor, Registry, font::FontChoice, words},
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex, label::Label, v_flex,
};
use gpui_kit::*;
use rsvc_core::registry::path::KeyPath;
use std::rc::Rc;

const TITLE_BAR_PRIORITY: usize = 1_000_000;
const WINDOW_CONTEXT: &str = "RegistryWindow";

actions!(registry_window, [RefreshWindow]);

/// Factory creating a fresh [`RegistryLink`] (own `Reader` and `Long` threads) for each new window.
pub type MakeRegistryLink = Rc<dyn Fn() -> RegistryLink>;

#[derive(Default)]
struct ExtraWindows {
    main: Option<AnyWindowHandle>,
    extras: Vec<AnyWindowHandle>,
}

impl Global for ExtraWindows {}

/// Binds window-level shortcuts for secondary Registry windows (`F5`).
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("f5", RefreshWindow, Some(WINDOW_CONTEXT))]);
}

/// Records the main application window so closing it automatically closes all secondary Registry windows.
pub fn set_main_window(handle: AnyWindowHandle, cx: &mut App) {
    cx.update_default_global::<ExtraWindows, _>(|state, _| state.main = Some(handle));
}

/// Closes all secondary Registry windows if the main window is no longer open.
pub fn close_if_main_closed(cx: &mut App) {
    let should_close = cx.try_global::<ExtraWindows>().is_some_and(|state| {
        state.main.is_some_and(|main| !cx.windows().contains(&main)) && !state.extras.is_empty()
    });
    if should_close {
        close_all(cx);
    }
}

/// Closes every open secondary Registry window.
pub fn close_all(cx: &mut App) {
    let handles = cx.try_global::<ExtraWindows>().map(|state| state.extras.clone()).unwrap_or_default();
    if cx.has_global::<ExtraWindows>() {
        cx.update_global::<ExtraWindows, _>(|state, _| state.extras.clear());
    }
    for handle in handles {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

fn track(handle: AnyWindowHandle, cx: &mut App) {
    let open = cx.windows();
    cx.update_default_global::<ExtraWindows, _>(|state, _| {
        state.extras.retain(|existing| open.contains(existing));
        if !state.extras.contains(&handle) {
            state.extras.push(handle);
        }
    });
}

#[cfg(test)]
pub(crate) fn track_window(handle: AnyWindowHandle, cx: &mut App) {
    track(handle, cx);
}

/// Standalone secondary window hosting only the Registry tab.
pub struct RegistryWindow {
    registry: Entity<Registry>,
    _registry_receiver: Task<()>,
    _registry_long_receiver: Task<()>,
    _appearance: Subscription,
}

impl RegistryWindow {
    pub fn new(
        initial_key: KeyPath,
        font: FontChoice,
        link: RegistryLink,
        make_link: MakeRegistryLink,
        open_editor: OpenEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        look::apply(window, cx);
        let RegistryLink { answers, ask, long_answers, ask_long } = link;

        let new_window_make = make_link.clone();
        let new_window_editor = open_editor.clone();
        let registry = cx.new(|cx| {
            let mut reg = Registry::new(ask, ask_long, window, cx).on_open_editor(open_editor).on_new_window(
                Rc::new(move |key, font, _, cx| {
                    open(key, font, new_window_make.clone(), new_window_editor.clone(), cx);
                }),
            );
            reg.apply_font(font, false, cx);
            reg.show_at(initial_key, None, window, cx);
            reg
        });

        let reg_entity = registry.downgrade();
        let registry_receiver = window.spawn(cx, async move |cx| {
            while let Ok(answer) = answers.recv().await {
                let ok = cx.update(|window, cx| {
                    reg_entity.update(cx, |reg, cx| reg.receive(answer, window, cx)).is_ok()
                });
                if !ok.unwrap_or(false) {
                    break;
                }
            }
        });

        let long_entity = registry.downgrade();
        let registry_long_receiver = window.spawn(cx, async move |cx| {
            while let Ok(answer) = long_answers.recv().await {
                let ok = cx.update(|window, cx| {
                    long_entity.update(cx, |reg, cx| reg.receive_long(answer, window, cx)).is_ok()
                });
                if !ok.unwrap_or(false) {
                    break;
                }
            }
        });

        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            look::apply(window, cx);
        });

        Self {
            registry,
            _registry_receiver: registry_receiver,
            _registry_long_receiver: registry_long_receiver,
            _appearance: appearance,
        }
    }

    #[cfg(test)]
    pub fn registry(&self) -> &Entity<Registry> {
        &self.registry
    }
}

impl Render for RegistryWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let status_parts = self.registry.read(cx).status(cx);
        let status_items = status_parts.into_iter().enumerate().map(|(ix, (part, is_trouble))| {
            let color = if is_trouble { theme.danger } else { theme.muted_foreground };
            h_flex()
                .flex_none()
                .gap_1()
                .text_color(color)
                .children(is_trouble.then(|| Icon::new(IconName::TriangleAlert).xsmall()))
                .child(Label::new(part).id(("reg-win-status", ix)).text_color(color))
        });
        let status_action = self.registry.read(cx).render_status_action(&self.registry, cx);

        let status = h_flex()
            .w_full()
            .px_3()
            .h(px(26.))
            .flex_none()
            .gap_4()
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .text_xs()
            .child(h_flex().flex_1().min_w_0().gap_4().overflow_hidden().children(status_items))
            .children(status_action);

        let title_bar = TitleBar::new().bg(theme.title_bar).border_b_0().child(
            h_flex()
                .gap_2()
                .child(look::logo())
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(words::WINDOW_TITLE)),
        );

        v_flex()
            .size_full()
            .bg(theme.background)
            .key_context(WINDOW_CONTEXT)
            .on_action(cx.listener(|this, _: &RefreshWindow, _, cx| {
                this.registry.update(cx, |reg, cx| reg.refresh(cx));
            }))
            .child(deferred(div().occlude().child(title_bar)).with_priority(TITLE_BAR_PRIORITY))
            .child(div().w_full().flex_1().min_h_0().child(self.registry.clone()))
            .child(status)
    }
}

/// Builds the [`NewWindow`] callback used by the main window's Registry tab.
pub fn opener(make_link: MakeRegistryLink, open_editor: OpenEditor) -> NewWindow {
    Rc::new(move |key, font, _, cx| {
        open(key, font, make_link.clone(), open_editor.clone(), cx);
    })
}

/// Opens a new secondary Registry window positioned at `initial_key` with its own background threads.
pub fn open(
    initial_key: KeyPath,
    font: FontChoice,
    make_link: MakeRegistryLink,
    open_editor: OpenEditor,
    cx: &mut App,
) {
    let bounds = Bounds::centered(None, size(px(1100.), px(700.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.), px(420.))),
        titlebar: Some(TitlebarOptions {
            title: Some(words::WINDOW_TITLE.into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        track(window.window_handle(), cx);
        let link = make_link();
        cx.new(|cx| RegistryWindow::new(initial_key, font, link, make_link, open_editor, window, cx))
    })
    .detach_and_log_err(cx);
}
