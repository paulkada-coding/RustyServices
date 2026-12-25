//! The right side of the status bar: what the app itself uses, and whether changes need the permission prompt.

use crate::{icons, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
};
use gpui_kit::*;
use rsvc_core::model::{Access, Own};
use rsvc_engine::Request;
use std::rc::Rc;

/// What the button of the administrator rights says, and what pressing it asks. `None`: not now.
#[derive(Debug, PartialEq, Eq)]
struct Lock {
    label: &'static str,
    hint: &'static str,
    request: Option<Request>,
}

fn lock(access: Access, is_changing: bool, can_change: bool) -> Lock {
    let (label, hint, request) = match access {
        // The change can already have opened the prompt.
        Access::Standard if is_changing => (text::STANDARD, text::BUSY, None),
        Access::Standard => (text::STANDARD, text::STANDARD_HINT, Some(Request::Unlock)),
        Access::Unlocking => (text::UNLOCKING, text::UNLOCKING_HINT, None),
        Access::Administrator { until_locked: true } => {
            (text::ADMINISTRATOR, text::ADMINISTRATOR_HINT, Some(Request::Lock))
        }
        Access::Administrator { until_locked: false } => {
            (text::ADMINISTRATOR, text::FOR_A_WHILE_HINT, Some(Request::Lock))
        }
        Access::Locking => (text::ADMINISTRATOR, text::LOCKING_HINT, None),
    };
    if can_change {
        Lock { label, hint, request }
    } else {
        Lock { label, hint: text::NO_RIGHTS_NEEDED, request: None }
    }
}

pub fn render(
    own: &Own,
    is_changing: bool,
    can_change: bool,
    send: Rc<dyn Fn(Request)>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let in_words = SharedString::from(text::own_usage_in_words(own));
    let usage = div()
        .id("own-usage")
        .role(Role::Label)
        // The name of a label is its value.
        .aria_value(in_words.clone())
        .text_color(theme.muted_foreground)
        .tooltip(move |window, cx| Tooltip::new(in_words.clone()).build(window, cx))
        .child(text::own_usage(&own.usage));
    let has_rights = matches!(own.access(), Access::Administrator { .. } | Access::Locking);
    let Lock { label, hint, request } = lock(own.access(), is_changing, can_change);
    // The icon and the word change too: the colour alone would not be enough.
    let color = if has_rights { theme.primary } else { theme.muted_foreground };
    let button = Button::new("access")
        .debug_selector(|| "access".into())
        .ghost()
        .xsmall()
        .icon(Icon::new(icons::access(has_rights)).text_color(color))
        .label(label)
        .accessibility_label(format!("{label}. {hint}"))
        .tooltip(hint)
        .disabled(request.is_none())
        .on_click(move |_, _, _| request.iter().for_each(|request| send(request.clone())));
    h_flex().flex_none().gap_2().child(usage).child(button)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{Access, Request, lock, text};

    const UNLOCKED: Access = Access::Administrator { until_locked: true };
    const FOR_A_WHILE: Access = Access::Administrator { until_locked: false };

    #[test]
    fn the_button_does_what_it_says() {
        let asks = |access, is_changing| lock(access, is_changing, true).request;
        assert_eq!(asks(Access::Standard, false), Some(Request::Unlock));
        assert_eq!(asks(Access::Standard, true), None, "that change may be asking already");
        assert_eq!(asks(Access::Unlocking, false), None);
        for access in [UNLOCKED, FOR_A_WHILE] {
            assert_eq!(asks(access, false), Some(Request::Lock));
            assert_eq!(asks(access, true), Some(Request::Lock), "also during a change");
        }
        assert_eq!(asks(Access::Locking, true), None);
    }

    #[test]
    fn it_says_administrator_only_while_there_are_the_rights() {
        let label = |access| lock(access, false, true).label;
        assert_ne!(label(Access::Unlocking), text::ADMINISTRATOR);
        assert_eq!(label(Access::Locking), text::ADMINISTRATOR);
        assert_ne!(lock(UNLOCKED, false, true).hint, lock(FOR_A_WHILE, false, true).hint);
    }

    #[test]
    fn a_version_that_only_shows_previews_asks_for_no_rights() {
        for access in [Access::Standard, Access::Unlocking, UNLOCKED, FOR_A_WHILE, Access::Locking] {
            assert_eq!(lock(access, false, false).request, None);
        }
    }
}
