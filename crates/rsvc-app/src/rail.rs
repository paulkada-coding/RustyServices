//! The pieces of the bar on the left: a line for each kind of entry, then the history and the settings.
//!
//! As in HyperTask, in a narrow window only the icons are left.

use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use gpui_kit::*;

/// Under this width of the window the bar has only the icons.
pub const NARROW_BELOW: Pixels = px(900.);
pub const WIDE: Pixels = px(192.);
pub const ICONS_ONLY: Pixels = px(52.);

/// The height of a line.
const LINE: Pixels = px(34.);

/// A line of the bar. Without `narrow` it shows its name and, if it has one, its number.
pub struct Line {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: Icon,
    pub count: Option<usize>,
    /// What a screen reader says.
    pub in_words: String,
    pub selected: bool,
}

impl Line {
    pub fn button(self, narrow: bool, cx: &App) -> Button {
        let theme = cx.theme();
        let color = if self.selected { theme.foreground } else { theme.muted_foreground };
        let id = self.id;
        // Without the name, the hint is the only place where it is written.
        let hint = narrow.then(|| match self.count {
            Some(count) => format!("{}, {count}", self.name),
            None => self.name.to_string(),
        });
        let content = h_flex().w_full().gap_2().child(self.icon.small().text_color(color));
        let content = if narrow {
            content.justify_center()
        } else {
            let count = self.count.map(|count| div().text_xs().text_color(color).child(count.to_string()));
            content.child(div().flex_1().min_w_0().whitespace_nowrap().child(self.name)).children(count)
        };
        let button = Button::new(id)
            .debug_selector(move || id.into())
            .ghost()
            .small()
            .w_full()
            .h(LINE)
            .selected(self.selected)
            .accessibility_label(self.in_words)
            .child(content);
        match hint {
            Some(hint) => button.tooltip(hint),
            None => button,
        }
    }
}
