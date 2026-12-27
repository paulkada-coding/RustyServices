//! The filters of the toolbar, as icons, and the button that opens the Windows tool of the open tab.

use super::MainWindow;
use crate::{icons, text};
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
};
use gpui_kit::*;
use rsvc_core::view::Filter;

impl MainWindow {
    /// At most one at a time: choosing the active one again removes it.
    pub(super) fn render_filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let list = self.table.read(cx).delegate();
        let (counts, query) = (*list.counts(), list.query().clone());
        let offered = Filter::ALL.into_iter().zip(counts.filters);
        let offered = offered.filter(|(filter, _)| Filter::of(query.kind).contains(filter));
        let buttons: Vec<_> = offered
            .map(|(filter, count)| {
                let selected = query.filter == Some(filter);
                let name = text::filter(filter);
                let icon = Icon::new(icons::filter(filter));
                Button::new(name)
                    .debug_selector(move || format!("filter-{filter:?}"))
                    .icon(if selected { icon.text_color(cx.theme().primary) } else { icon })
                    .accessibility_label(format!("{name}, {count}"))
                    .selected(selected)
                    .toggled(selected)
                    .tooltip(format!("{name}, {count}: {}", text::filter_hint(filter)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_filter(filter, cx)))
            })
            .collect();
        ButtonGroup::new("filters").flex_none().outline().children(buttons)
    }

    pub(super) fn render_open_windows(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let kind = self.kind(cx);
        Button::new("open-windows")
            .debug_selector(|| "open-windows".into())
            .ghost()
            .icon(icons::OPEN_OUTSIDE)
            .accessibility_label(text::open_windows(kind))
            .tooltip(text::open_windows(kind))
            .on_click(cx.listener(move |this, _, _, cx| this.open_windows(kind, cx)))
    }
}
