//! Read-only Permissions dialog for a registry key: owner, inheritance, DACL table, and effective access.

use crate::{look, registry::words};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::Button,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputEvent, InputState},
    label::Label,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use rsvc_core::{
    registry::{
        path::KeyPath,
        security::{Account, Descriptor, rights_words},
    },
    source::SourceError,
};
use rsvc_engine::registry::Ask;
use std::rc::Rc;

/// Current loading state of the key's security descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecurityState {
    Loading,
    Ready(Descriptor),
    Error(SourceError),
}

/// Interactive read-only Permissions view hosted inside a modal dialog.
pub struct PermissionsDialog {
    pub key: KeyPath,
    pub state: SecurityState,
    pub account_input: Entity<InputState>,
    pub effective_loading: Option<String>,
    pub effective_result: Option<(String, Result<u32, SourceError>)>,
    ask: Rc<dyn Fn(Ask)>,
    _subscription: Subscription,
}

impl PermissionsDialog {
    /// Opens the read-only Permissions dialog for `key` and requests its security descriptor on the worker.
    pub fn open(key: KeyPath, ask: Rc<dyn Fn(Ask)>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let dialog_entity = cx.new(|cx| {
            let account_input =
                cx.new(|cx| InputState::new(window, cx).placeholder(words::PERM_ACCOUNT_PLACEHOLDER));
            let subscription =
                cx.subscribe(&account_input, |this: &mut Self, _, event: &InputEvent, cx| match event {
                    InputEvent::PressEnter { .. } => this.check_effective(cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                });
            (ask)(Ask::Security(key.clone()));
            Self {
                key,
                state: SecurityState::Loading,
                account_input,
                effective_loading: None,
                effective_result: None,
                ask,
                _subscription: subscription,
            }
        });

        let body_entity = dialog_entity.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let footer = DialogFooter::new().child(
                Button::new("reg-perm-close")
                    .outline()
                    .label(words::PERM_CLOSE)
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
            dialog
                .title(words::PERM_TITLE)
                .w(px(680.))
                .bg(cx.theme().popover)
                // Pressing Enter inside the Effective access input must check access, not close the dialog.
                .on_ok(|_, _, _| false)
                .child(body_entity.clone())
                .footer(footer)
        });
        dialog_entity
    }

    /// Delivers `Answer::Security` from the worker; answers for other keys are ignored.
    pub fn on_security(
        &mut self,
        key: &KeyPath,
        result: Result<Descriptor, SourceError>,
        cx: &mut Context<Self>,
    ) {
        if *key != self.key {
            return;
        }
        self.state = match result {
            Ok(desc) => SecurityState::Ready(desc),
            Err(err) => SecurityState::Error(err),
        };
        cx.notify();
    }

    /// Delivers `Answer::Effective` from the worker; answers for other keys or superseded accounts are ignored.
    pub fn on_effective(
        &mut self,
        key: &KeyPath,
        account: &str,
        result: Result<u32, SourceError>,
        cx: &mut Context<Self>,
    ) {
        if *key != self.key || self.effective_loading.as_deref() != Some(account) {
            return;
        }
        self.effective_loading = None;
        self.effective_result = Some((account.to_owned(), result));
        cx.notify();
    }

    /// Sends `Ask::Effective` for the account currently typed in the Effective access input.
    pub fn check_effective(&mut self, cx: &mut Context<Self>) {
        let account = self.account_input.read(cx).value().trim().to_owned();
        if account.is_empty() {
            return;
        }
        self.effective_loading = Some(account.clone());
        self.effective_result = None;
        (self.ask)(Ask::Effective(self.key.clone(), account));
        cx.notify();
    }

    fn render_table(&self, desc: &Descriptor, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let header_bg = theme.muted;
        let stripe_bg = theme.table_even;

        let unknown_notice = (desc.unknown_entries > 0).then(|| {
            div().debug_selector(|| "reg-perm-unknown".into()).child(look::notice(
                "reg-perm-unknown-notice",
                words::perm_unknown_entries(desc.unknown_entries),
                true,
                cx,
            ))
        });

        if desc.no_list {
            return div()
                .debug_selector(|| "reg-perm-no-list".into())
                .child(look::notice("reg-perm-no-list-notice", words::PERM_NO_LIST, true, cx))
                .into_any_element();
        }
        if desc.entries.is_empty() {
            if let Some(notice) = unknown_notice {
                return notice.into_any_element();
            }
            return div()
                .debug_selector(|| "reg-perm-empty-list".into())
                .child(look::notice("reg-perm-empty-list-notice", words::PERM_EMPTY_LIST, true, cx))
                .into_any_element();
        }

        let header = h_flex()
            .w_full()
            .px_2()
            .py_1()
            .gap_2()
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(div().w(px(164.)).flex_none().child(words::PERM_COL_WHO))
            .child(div().w(px(76.)).flex_none().child(words::PERM_COL_TYPE))
            .child(div().flex_1().min_w_0().child(words::PERM_COL_WHAT))
            .child(div().w(px(124.)).flex_none().child(words::PERM_COL_APPLIES))
            .child(div().w(px(62.)).flex_none().child(words::PERM_COL_INHERITED));

        let rows = desc.entries.iter().enumerate().map(|(ix, entry)| {
            let who = entry.account.display().to_owned();
            let kind = if entry.allow { words::PERM_ALLOW } else { words::PERM_DENY };
            let kind_color = if entry.allow { theme.foreground } else { theme.danger };
            let what = rights_words(entry.rights);
            let applies = entry.applies.words();
            let inherited = if entry.inherited { words::PERM_YES } else { words::PERM_NO };

            h_flex()
                .debug_selector(move || format!("reg-perm-row-{ix}"))
                .w_full()
                .px_2()
                .py_1()
                .gap_2()
                .items_start()
                .when(!ix.is_multiple_of(2), |this| this.bg(stripe_bg))
                .when(ix > 0, |this| this.border_t_1().border_color(border))
                .child(
                    div().w(px(164.)).flex_none().child(
                        Label::new(who)
                            .id(SharedString::from(format!("reg-perm-who-{ix}")))
                            .selectable(true)
                            .text_xs(),
                    ),
                )
                .child(
                    div().w(px(76.)).flex_none().child(
                        Label::new(kind)
                            .id(SharedString::from(format!("reg-perm-type-{ix}")))
                            .text_color(kind_color)
                            .text_xs(),
                    ),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(what)
                            .id(SharedString::from(format!("reg-perm-what-{ix}")))
                            .selectable(true)
                            .text_xs(),
                    ),
                )
                .child(
                    div().w(px(124.)).flex_none().child(
                        Label::new(applies)
                            .id(SharedString::from(format!("reg-perm-applies-{ix}")))
                            .text_xs()
                            .text_color(muted),
                    ),
                )
                .child(
                    div().w(px(62.)).flex_none().child(
                        Label::new(inherited)
                            .id(SharedString::from(format!("reg-perm-inh-{ix}")))
                            .text_xs()
                            .text_color(muted),
                    ),
                )
        });

        v_flex()
            .w_full()
            .gap_2()
            .child(
                v_flex()
                    .w_full()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(border)
                    .overflow_hidden()
                    .child(header)
                    .child(
                        v_flex()
                            .id("reg-perm-rows")
                            .max_h(px(220.))
                            .overflow_y_scroll()
                            .w_full()
                            .children(rows),
                    ),
            )
            .children(unknown_notice)
            .into_any_element()
    }

    fn render_effective(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let can_check = !self.account_input.read(cx).value().trim().is_empty();

        let outcome = if self.effective_loading.is_some() {
            Some(
                Label::new(words::READING)
                    .id("reg-perm-eff-loading")
                    .text_xs()
                    .text_color(muted)
                    .into_any_element(),
            )
        } else if let Some((account, result)) = &self.effective_result {
            match result {
                Ok(mask) => Some(
                    div()
                        .debug_selector(|| "reg-perm-eff-ok".into())
                        .child(
                            Label::new(format!("{account}: {} (0x{mask:08x})", rights_words(*mask)))
                                .id("reg-perm-eff-val")
                                .selectable(true)
                                .text_xs(),
                        )
                        .into_any_element(),
                ),
                Err(err) => Some(
                    look::notice(
                        "reg-perm-eff-err",
                        format!("{account}: {}", words::source_error(err)),
                        true,
                        cx,
                    )
                    .into_any_element(),
                ),
            }
        } else {
            None
        };

        v_flex()
            .w_full()
            .gap_1p5()
            .pt_1()
            .border_t_1()
            .border_color(theme.border)
            .child(
                Label::new(words::PERM_EFFECTIVE)
                    .id("reg-perm-eff-heading")
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.account_input).small().aria_label(words::PERM_EFFECTIVE)),
                    )
                    .child(
                        Button::new("reg-perm-check")
                            .debug_selector(|| "reg-perm-check".into())
                            .small()
                            .outline()
                            .label(words::PERM_CHECK)
                            .disabled(!can_check)
                            .on_click(cx.listener(|this, _, _, cx| this.check_effective(cx))),
                    ),
            )
            .children(outcome)
            .into_any_element()
    }
}

impl Render for PermissionsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let key_path = words::visible_path(&self.key);

        let body = match &self.state {
            SecurityState::Loading => Label::new(words::READING)
                .id("reg-perm-loading")
                .text_sm()
                .text_color(muted)
                .into_any_element(),
            SecurityState::Error(err) => div()
                .debug_selector(|| "reg-perm-error".into())
                .child(look::notice("reg-perm-err-notice", words::source_error(err), true, cx))
                .into_any_element(),
            SecurityState::Ready(desc) => {
                let owner = desc.owner.as_ref().map_or(words::PERM_NO_OWNER, Account::display).to_owned();
                let group = desc.group.as_ref().map(|g| g.display().to_owned());
                let inheritance =
                    if desc.protected { words::PERM_NOT_INHERITED } else { words::PERM_INHERITED_FROM_ABOVE };

                v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_6()
                            .flex_wrap()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        Label::new(words::PERM_OWNER)
                                            .id("reg-perm-owner-lbl")
                                            .text_xs()
                                            .text_color(muted),
                                    )
                                    .child(Label::new(owner).id("reg-perm-owner").selectable(true).text_xs()),
                            )
                            .children(group.map(|group| {
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        Label::new(words::PERM_GROUP)
                                            .id("reg-perm-group-lbl")
                                            .text_xs()
                                            .text_color(muted),
                                    )
                                    .child(Label::new(group).id("reg-perm-group").selectable(true).text_xs())
                            }))
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        Label::new(words::PERM_INHERITANCE)
                                            .id("reg-perm-inh-lbl")
                                            .text_xs()
                                            .text_color(muted),
                                    )
                                    .child(
                                        Label::new(inheritance)
                                            .id("reg-perm-inheritance")
                                            .selectable(true)
                                            .text_xs(),
                                    ),
                            ),
                    )
                    .child(self.render_table(desc, cx))
                    .child(self.render_effective(cx))
                    .child(look::notice("reg-perm-audit", words::PERM_AUDITING_NOTE, false, cx))
                    .into_any_element()
            }
        };

        v_flex()
            .id("reg-permissions-dialog")
            .w_full()
            .gap_3()
            .text_sm()
            .child(
                Label::new(key_path)
                    .id("reg-perm-key")
                    .selectable(true)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted),
            )
            .child(body)
    }
}
