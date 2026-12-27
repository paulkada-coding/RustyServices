//! New versions of the app, as the main window shows them: a button in the status bar when one is ready, a dialog while it is
//! being installed, and two lines in the menu.

use super::MainWindow;
use crate::{link::UpdateLink, look, text};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::Button,
    dialog::DialogFooter,
    label::Label,
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{model::Access, update::Version};
use rsvc_engine::{
    Request,
    updates::{Ask, Said, Stage, Updates},
};

pub struct Updater {
    /// `None`: this copy cannot be updated.
    link: Option<UpdateLink>,
    state: Updates,
    /// This is the new version, opened by the previous one.
    is_new: bool,
    /// The user has just asked to look for a new version: only then the search is shown.
    asked: bool,
    /// The user wants to install, but the administrator rights have to be locked first.
    wanted: bool,
    _receiver: Option<Task<()>>,
}

impl Updater {
    pub fn new(link: Option<UpdateLink>, is_new: bool, cx: &mut Context<MainWindow>) -> Self {
        let receiver = link.as_ref().map(|link| {
            let states = link.states.clone();
            cx.spawn(async move |this: WeakEntity<MainWindow>, cx| {
                while let Ok(state) = states.recv().await {
                    if this.update(cx, |this, cx| this.show_updates(state, cx)).is_err() {
                        break;
                    }
                }
            })
        });
        Self { link, state: Updates::default(), is_new, asked: false, wanted: false, _receiver: receiver }
    }

    fn ask(&self, ask: Ask) {
        if let Some(link) = &self.link {
            (link.ask)(ask);
        }
    }

    fn ready(&self) -> Option<Version> {
        match self.state.stage {
            Stage::Ready(version) | Stage::Installing(version) | Stage::Installed(version) => Some(version),
            _ => None,
        }
    }

    fn is_installing(&self) -> bool {
        self.wanted || matches!(self.state.stage, Stage::Installing(_) | Stage::Installed(_))
    }

    /// For the status bar: what the user asked, and whether it went wrong.
    pub fn status(&self) -> Option<(String, bool)> {
        let is_looking = matches!(self.state.stage, Stage::Checking | Stage::Downloading(_));
        match &self.state.said {
            _ if self.asked && is_looking => Some((text::LOOKING_FOR_UPDATES.into(), false)),
            Some(Said::UpToDate) => Some((text::up_to_date(), false)),
            Some(Said::CannotCheck(trouble)) => Some((text::cannot_check(trouble), true)),
            Some(Said::CannotInstall(trouble)) => Some((text::cannot_update(trouble), true)),
            Some(Said::CannotSave(problem)) => Some((text::cannot_save_updates(problem), true)),
            None => self.is_new.then(|| (text::updated(), false)),
        }
    }
}

impl MainWindow {
    fn show_updates(&mut self, state: Updates, cx: &mut Context<Self>) {
        let is_looking = matches!(state.stage, Stage::Checking | Stage::Downloading(_));
        self.updates.asked &= is_looking;
        self.updates.is_new &= state.said.is_none();
        let is_installed = matches!(state.stage, Stage::Installed(_));
        self.updates.state = state;
        if is_installed && let Some(link) = &self.updates.link {
            let open_new = link.open_new.clone();
            let opened = cx.background_spawn(async move { open_new() });
            cx.spawn(async move |this: WeakEntity<Self>, cx| {
                let result = opened.await;
                this.update(cx, |this, cx| match result {
                    Ok(()) => cx.quit(),
                    Err(problem) => {
                        this.notice = Some(text::cannot_open_new(&problem));
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn ask_updates(&mut self, ask: Ask, cx: &mut Context<Self>) {
        self.updates.asked = ask == Ask::Check;
        self.updates.is_new = false;
        self.updates.ask(ask);
        cx.notify();
    }

    fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.updates.is_installing() || self.changes().running.is_some() {
            return;
        }
        self.updates.wanted = true;
        if matches!(self.snapshot.own.access(), Access::Administrator { .. }) {
            (self.send)(Request::Lock);
        }
        self.continue_update(cx);
        let view = cx.weak_entity();
        // The dialog reads this window, which is busy until the end of the click.
        window.defer(cx, move |window, cx| open(view, window, cx));
        cx.notify();
    }

    /// The program with administrator rights is one of the files to replace: it has to end first.
    pub fn continue_update(&mut self, cx: &mut Context<Self>) {
        if !self.updates.wanted {
            return;
        }
        match self.snapshot.own.access() {
            Access::Standard => {
                self.updates.wanted = false;
                self.updates.state.said = None;
                if let Some(version) = self.updates.ready() {
                    // Until the first answer.
                    self.updates.state.stage = Stage::Installing(version);
                    self.updates.ask(Ask::Install);
                }
            }
            // The status bar says why it is still there.
            _ if self.snapshot.own.problem.is_some() => self.updates.wanted = false,
            _ => return,
        }
        cx.notify();
    }

    pub fn render_update(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let version = self.updates.ready()?;
        let label = text::update_to(version);
        let is_changing = self.changes().running.is_some();
        let hint = if is_changing { text::BUSY } else { text::UPDATE_HINT };
        Some(
            look::evident(Button::new("update"), cx)
                .debug_selector(|| "update".into())
                .xsmall()
                .accessibility_label(format!("{label}. {hint}"))
                .label(label)
                .tooltip(hint)
                .disabled(is_changing || self.updates.is_installing())
                .on_click(cx.listener(|this, _, window, cx| this.install_update(window, cx))),
        )
    }

    /// The last lines of the menu: the version, and how to look for another one.
    pub fn update_items(&self, view: &WeakEntity<Self>, menu: PopupMenu) -> PopupMenu {
        let is_possible = self.updates.link.is_some();
        let is_quiet = matches!(self.updates.state.stage, Stage::Idle | Stage::Ready(_));
        let item = |label: String, ask: Ask| {
            let view = view.clone();
            PopupMenuItem::new(label).disabled(!is_possible || !is_quiet).on_click(move |_, _, cx| {
                view.update(cx, |this, cx| this.ask_updates(ask, cx)).ok();
            })
        };
        let automatic = self.updates.state.automatic;
        menu.separator()
            // Not a label: the library hides those from the screen readers.
            .item(PopupMenuItem::new(text::version()).disabled(true))
            .item(item(text::with_reason(text::CHECK_NOW, is_possible), Ask::Check))
            .item(
                item(text::with_reason(text::CHECK_ALWAYS, is_possible), Ask::Automatic(!automatic))
                    .checked(automatic),
            )
    }
}

/// It covers the window: a change made meanwhile would need the program that is being replaced.
fn open(view: WeakEntity<MainWindow>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let Some(view) = view.upgrade() else { return dialog };
        let updates = &view.read(cx).updates;
        let is_busy = updates.is_installing();
        let title = updates.ready().map_or(text::CHECK_NOW.into(), text::update_to);
        let trouble = match &updates.state.said {
            Some(Said::CannotInstall(trouble)) => Some(text::cannot_update(trouble)),
            _ => None,
        };
        let content = match trouble {
            _ if is_busy => Label::new(text::UPDATING).id("updating").into_any_element(),
            Some(trouble) => look::notice("update-trouble", trouble, true, cx).into_any_element(),
            None => Label::new(text::NOT_UPDATED).id("not-updated").into_any_element(),
        };
        let close = || {
            let button = Button::new("close-update").outline().label(text::CLOSE);
            DialogFooter::new().child(button.on_click(|_, window, cx| window.close_dialog(cx)))
        };
        dialog
            .title(title)
            .w(px(460.))
            .bg(cx.theme().popover)
            .overlay_closable(!is_busy)
            .keyboard(!is_busy)
            .close_button(!is_busy)
            .on_ok(|_, _, _| false)
            .child(v_flex().text_sm().child(content))
            .when(!is_busy, |dialog| dialog.footer(close()))
    });
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
