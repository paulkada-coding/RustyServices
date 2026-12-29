//! Drawing one line of the registry key tree and building its right-click menu.

use crate::{
    icons, look,
    registry::{export, font::FontChoice, words},
};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, h_flex,
    menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::registry::{
    path::KeyPath,
    tree::{Inside, Line},
};
use rsvc_engine::registry_long::ExportFormat;
use std::rc::Rc;

const INDENT: f32 = 14.;
const ARROW_WIDTH: Pixels = px(14.);

/// Actions invoked from a tree row's mouse clicks or context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Select(KeyPath),
    Toggle(KeyPath),
    CopyPath(KeyPath),
    GoTo(KeyPath),
    Export(KeyPath, ExportFormat),
    Print(KeyPath),
    Permissions(KeyPath),
    Refresh,
}

pub type KeyHandler = Rc<dyn Fn(KeyAction, &mut Window, &mut App)>;

/// Builds the context menu for a key in the tree.
pub fn key_menu(
    path: &KeyPath,
    open: bool,
    can_toggle: bool,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    handle: KeyHandler,
) -> PopupMenu {
    let toggle_label = if open { words::COLLAPSE } else { words::EXPAND };
    let toggle_icon = if open { IconName::ChevronRight } else { IconName::ChevronDown };
    let toggle_path = path.clone();
    let toggle_handle = handle.clone();

    let copy_path = path.clone();
    let copy_handle = handle.clone();

    let menu = menu
        .item(PopupMenuItem::new(toggle_label).icon(Icon::new(toggle_icon)).disabled(!can_toggle).on_click(
            move |_, window, cx| {
                toggle_handle(KeyAction::Toggle(toggle_path.clone()), window, cx);
            },
        ))
        .separator()
        .item(PopupMenuItem::new(words::COPY_KEY_NAME).icon(Icon::new(icons::COPY)).on_click(
            move |_, window, cx| {
                copy_handle(KeyAction::CopyPath(copy_path.clone()), window, cx);
            },
        ));

    let counterpart = words::go_to_counterpart(path);
    let other_view = words::go_to_other_view(path);
    let menu = if counterpart.is_some() || other_view.is_some() {
        let menu = menu.separator();
        let menu = match counterpart {
            Some((label, target)) => {
                let handle = handle.clone();
                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    handle(KeyAction::GoTo(target.clone()), window, cx);
                }))
            }
            None => menu,
        };
        match other_view {
            Some((label, target)) => {
                let handle = handle.clone();
                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    handle(KeyAction::GoTo(target.clone()), window, cx);
                }))
            }
            None => menu,
        }
    } else {
        menu
    };

    let export_path = path.clone();
    let export_handle = handle.clone();
    let print_path = path.clone();
    let print_handle = handle.clone();
    let perm_path = path.clone();
    let perm_handle = handle.clone();
    let menu = menu
        .separator()
        .submenu(words::EXPORT, window, cx, move |sub, _, _| {
            export::FORMATS.into_iter().fold(sub, |sub, format| {
                let path = export_path.clone();
                let handle = export_handle.clone();
                sub.item(PopupMenuItem::new(words::export_format(format)).on_click(move |_, window, cx| {
                    handle(KeyAction::Export(path.clone(), format), window, cx);
                }))
            })
        })
        .item(PopupMenuItem::new(words::PRINT).on_click(move |_, window, cx| {
            print_handle(KeyAction::Print(print_path.clone()), window, cx);
        }))
        .item(PopupMenuItem::new(words::PERMISSIONS).on_click(move |_, window, cx| {
            perm_handle(KeyAction::Permissions(perm_path.clone()), window, cx);
        }));

    menu.separator().item(
        PopupMenuItem::new(words::REFRESH)
            .icon(Icon::new(IconName::RefreshCw))
            .on_click(move |_, window, cx| handle(KeyAction::Refresh, window, cx)),
    )
}

/// Draws a single visible line of the registry key tree.
pub fn render_line(
    ix: usize,
    line: &Line,
    selected: bool,
    reading: bool,
    font: &FontChoice,
    handle: KeyHandler,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let list_hover = theme.list_hover;
    let indent = px(line.depth as f32 * INDENT + 6.);

    let can_expand = line.state.open || matches!(line.state.inside, Inside::Some | Inside::NotKnown);
    let arrow = if can_expand {
        let icon = if line.state.open { IconName::ChevronDown } else { IconName::ChevronRight };
        let color = if !line.state.open && line.state.inside == Inside::NotKnown {
            muted.opacity(0.45)
        } else {
            muted
        };
        let path = line.path.clone();
        let handle = handle.clone();
        div()
            .id(("reg-arrow", ix))
            .debug_selector(move || format!("reg-arrow-{ix}"))
            .w(ARROW_WIDTH)
            .h_full()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .child(Icon::new(icon).xsmall().text_color(color))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                handle(KeyAction::Toggle(path.clone()), window, cx);
            })
            .into_any_element()
    } else {
        div().w(ARROW_WIDTH).h_full().flex_none().into_any_element()
    };

    let (icon, icon_color) = match &line.state.inside {
        Inside::Denied => (icons::LOCK, muted),
        _ if line.state.link.is_some() => (icons::LINK, theme.primary),
        _ if line.state.open => (icons::REGISTRY_KEY_OPEN, muted),
        _ => (icons::REGISTRY_KEY, muted),
    };

    let suffix = if reading {
        Some((words::READING.to_owned(), muted))
    } else {
        match &line.state.inside {
            Inside::Denied => Some((words::DENIED.to_owned(), muted)),
            Inside::Failed(problem) => Some((problem.to_string(), theme.danger)),
            _ => None,
        }
    };

    let name: SharedString = words::line_name(&line.path).into();
    let a11y: SharedString = words::tree_line_a11y(line, reading).into();
    let link_tip: Option<SharedString> = line.state.link.as_ref().map(|t| words::link_tooltip(t).into());

    let click_path = line.path.clone();
    let click_handle = handle.clone();
    let menu_path = line.path.clone();
    let menu_open = line.state.open;
    let menu_handle = handle.clone();
    let right_path = line.path.clone();
    let right_handle = handle;

    let row = h_flex()
        .id(("reg-tree-row", ix))
        .test_support()
        .debug_selector(move || format!("reg-tree-row-{ix}"))
        .role(Role::TreeItem)
        .aria_label(a11y)
        .aria_selected(selected)
        .when(can_expand, |this| this.aria_expanded(line.state.open))
        .relative()
        .w_full()
        .h(font.tree_row_height())
        .pl(indent)
        .pr_2()
        .gap_1()
        .items_center()
        .text_sm()
        .when_some(font.family.clone(), |this, family| this.font_family(family))
        .when_some(font.size, |this, size| this.text_size(px(f32::from(size))))
        .text_color(theme.foreground)
        .when(selected, |this| this.bg(theme.list_active).child(look::mark(cx)))
        .hover(move |this| if selected { this } else { this.bg(list_hover) })
        .when_some(link_tip, |this, tip| {
            this.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
        .child(arrow)
        .child(Icon::new(icon).xsmall().flex_none().text_color(icon_color))
        .child(
            div()
                .debug_selector(move || format!("reg-tree-name-{ix}"))
                .flex_1()
                .min_w_0()
                .line_height(font.line_height())
                .truncate()
                .child(name),
        )
        .when_some(suffix, |this, (text, color)| {
            this.child(div().flex_none().ml_2().text_xs().text_color(color).child(text))
        })
        .on_click(move |event: &ClickEvent, window, cx| {
            click_handle(KeyAction::Select(click_path.clone()), window, cx);
            if event.click_count() >= 2 {
                click_handle(KeyAction::Toggle(click_path.clone()), window, cx);
            }
        })
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            right_handle(KeyAction::Select(right_path.clone()), window, cx);
        })
        .context_menu(move |menu, window, cx| {
            key_menu(&menu_path, menu_open, can_expand, menu, window, cx, menu_handle.clone())
        });

    row.into_any_element()
}
