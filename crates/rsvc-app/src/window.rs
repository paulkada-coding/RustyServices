//! The main window: the list and a status bar.

use crate::{table::EntryList, text};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, Theme,
    checkbox::Checkbox,
    h_flex,
    table::{DataTable, TableState},
    v_flex,
};
use gpui_kit::*;
use rsvc_core::demo::Demo;
use std::time::Duration;

const ROWS: usize = 500;
const REFRESH_EVERY: Duration = Duration::from_millis(500);

pub struct MainWindow {
    table: Entity<TableState<EntryList>>,
    status: Entity<StatusBar>,
    demo: Demo,
    /// Exists only while the window can be seen: dropping it stops the refresh.
    refresh: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Theme::sync_system_appearance(Some(window), cx);
        let demo = Demo::new(ROWS, 2026);
        let list = EntryList::new(demo.rows());
        let table =
            cx.new(|cx| TableState::new(list, window, cx).col_selectable(false).loop_selection(false));
        let status = cx.new(|_| StatusBar { entries: ROWS, constant_frames: false });

        let theme = cx.observe_window_appearance(window, |_, window, cx| {
            Theme::sync_system_appearance(Some(window), cx);
        });
        let this = cx.weak_entity();
        let visibility = window.observe_window_visibility(move |visibility, _, cx| {
            this.update(cx, |this, cx| {
                this.refresh = visibility.is_visible().then(|| Self::refresh_regularly(cx));
            })
            .ok();
        });

        Self {
            table,
            status,
            demo,
            refresh: Some(Self::refresh_regularly(cx)),
            _subscriptions: [theme, visibility],
        }
    }

    #[cfg(any(test, feature = "bench"))]
    pub fn table(&self) -> &Entity<TableState<EntryList>> {
        &self.table
    }

    fn refresh_regularly(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_EVERY).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        })
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.demo.tick();
        let rows = self.demo.rows();
        self.table.update(cx, |table, cx| {
            table.delegate_mut().update(rows);
            cx.notify();
        });
    }
}

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = DataTable::new(&self.table).bordered(false).accessibility_label(text::LIST_LABEL);
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(div().flex_1().min_h_0().child(list))
            .child(self.status.clone())
    }
}

struct StatusBar {
    entries: usize,
    /// Redraws at every refresh of the monitor. Some OLED monitors with variable refresh rate flicker when
    /// frames are irregular: this lets the user compare.
    constant_frames: bool,
}

impl Render for StatusBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.constant_frames {
            window.request_animation_frame();
        }
        h_flex()
            .w_full()
            .px_3()
            .py_1()
            .gap_4()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text::entries(self.entries))
            .child(text::DEMO_NOTICE)
            .child(text::SHARED_NOTE)
            .child(div().flex_1())
            .child(
                Checkbox::new("constant-frames")
                    .small()
                    .label(text::CONSTANT_FRAMES)
                    .checked(self.constant_frames)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.constant_frames = *checked;
                        cx.notify();
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's own `test`, which then expands into itself without end.
    use super::{EntryList, MainWindow, ROWS};
    use gpui_kit::component::table::{ColumnSort, TableDelegate as _, TableState};
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use rsvc_core::row::RowId;

    const MEMORY_COLUMN: usize = 4;

    fn open(cx: &mut TestAppContext) -> (Entity<MainWindow>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        cx.add_window_view(MainWindow::new)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn ids(table: &Entity<TableState<EntryList>>, cx: &mut VisualTestContext) -> Vec<RowId> {
        table.read_with(cx, |table, cx| {
            let list = table.delegate();
            (0..list.rows_count(cx)).map(|line| list.row(line).id).collect()
        })
    }

    #[gpui_kit::test]
    fn a_refresh_changes_values_but_moves_no_row(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        draw(cx);
        let table = view.read_with(cx, |view, _| view.table().clone());
        let order = ids(&table, cx);
        assert_eq!(order.len(), ROWS);
        let labels = |cx: &mut VisualTestContext| {
            table.read_with(cx, |table, cx| {
                (0..ROWS).map(|line| table.delegate().row_label(line, cx)).collect::<Vec<_>>()
            })
        };
        let before = labels(cx);
        view.update(cx, |view, cx| view.tick(cx));
        draw(cx);
        assert_eq!(ids(&table, cx), order);
        assert_ne!(labels(cx), before);
    }

    #[gpui_kit::test]
    fn the_selection_follows_the_entry_when_sorting(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        draw(cx);
        let table = view.read_with(cx, |view, _| view.table().clone());
        table.update(cx, |table, cx| table.set_selected_row(3, cx));
        draw(cx);
        let selected = ids(&table, cx)[3];
        cx.update(|window, cx| {
            table.update(cx, |table, cx| {
                table.delegate_mut().perform_sort(MEMORY_COLUMN, ColumnSort::Descending, window, cx);
            });
        });
        draw(cx);
        let line = table.read_with(cx, |table, _| table.selected_row()).expect("still selected");
        assert_ne!(line, 3, "the sort was expected to move the entry");
        assert_eq!(ids(&table, cx)[line], selected);
    }

    #[gpui_kit::test]
    fn every_cell_can_be_read_by_a_screen_reader(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        draw(cx);
        view.read_with(cx, |view, cx| {
            let table = view.table().read(cx);
            let list = table.delegate();
            for line in 0..list.rows_count(cx) {
                for column in 0..list.columns_count(cx) {
                    assert!(list.cell_label(line, column, cx).is_some_and(|text| !text.is_empty()));
                }
            }
        });
    }
}
