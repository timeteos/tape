//! The toast: the latest error or warning, in the window's bottom-right
//! corner. It goes away by itself after [`TOAST_FOR`], unless the pointer is
//! over it, or with its close button; a newer one replaces it.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{Context, Task, div, px};

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{ghost_icon_button, h_flex, icon};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// How long a toast stays once the pointer is not over it.
const TOAST_FOR: Duration = Duration::from_secs(10);
const TOAST_WIDTH: f32 = 380.;

#[derive(Clone, Copy)]
enum ToastKind {
    Error,
    Warning,
    Success,
}

/// The toast shown.
pub(crate) struct Toast {
    /// Tells a toast from the one that replaced it.
    id: u64,
    text: String,
    kind: ToastKind,
    /// Hides it; none while the pointer is over it.
    _hide: Option<Task<()>>,
}

impl TapeRoot {
    /// Shows `text` in the toast, in place of the one shown.
    pub(crate) fn show_toast(&mut self, text: String, warning: bool, cx: &mut Context<Self>) {
        self.push_toast(
            text,
            if warning {
                ToastKind::Warning
            } else {
                ToastKind::Error
            },
            cx,
        );
    }

    /// Shows a success confirmation toast, in place of the one shown.
    pub(crate) fn show_success_toast(&mut self, text: String, cx: &mut Context<Self>) {
        self.push_toast(text, ToastKind::Success, cx);
    }

    fn push_toast(&mut self, text: String, kind: ToastKind, cx: &mut Context<Self>) {
        self.toasts_shown += 1;
        self.toast = Some(Toast {
            id: self.toasts_shown,
            text,
            kind,
            _hide: None,
        });
        self.hide_toast_later(cx);
        cx.notify();
    }

    fn hide_toast_later(&mut self, cx: &mut Context<Self>) {
        let Some(toast) = &mut self.toast else {
            return;
        };
        let id = toast.id;
        toast._hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        }));
    }

    /// The toast, or else a failure to send a command (`local_error`), which
    /// stays until closed.
    pub(crate) fn render_toast(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = theme();
        let (text, kind, timed) = match (&self.toast, &self.local_error) {
            (Some(toast), _) => (toast.text.clone(), toast.kind, true),
            (None, Some(error)) => (error.clone(), ToastKind::Error, false),
            (None, None) => return None,
        };
        let (symbol, color) = match kind {
            ToastKind::Success => (Icon::Check, t.success),
            ToastKind::Warning => (Icon::Warning, t.warning),
            ToastKind::Error => (Icon::CircleAlert, t.danger_text),
        };
        let card = h_flex()
            .id("toast")
            .items_start()
            .gap_2()
            .w(px(TOAST_WIDTH))
            .max_w_full()
            .pl(px(12.))
            .pr(px(6.))
            .py(px(8.))
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .text_sm()
            .text_color(t.text_primary)
            .when(timed, |this| {
                this.on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered {
                        if let Some(toast) = &mut this.toast {
                            toast._hide = None;
                        }
                    } else {
                        this.hide_toast_later(cx);
                    }
                }))
            })
            .child(div().pt(px(2.)).child(icon(symbol, 14., color)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(px(1.))
                    .line_clamp(6)
                    .child(selectable_text("toast-text", text)),
            )
            .child(ghost_icon_button(
                "toast-close",
                Icon::Close,
                cx.listener(move |this, _, _, cx| {
                    if timed {
                        this.toast = None;
                    } else {
                        this.local_error = None;
                    }
                    cx.notify();
                }),
            ));
        Some(
            div()
                .absolute()
                .bottom(px(16.))
                .right(px(16.))
                .left(px(16.))
                .flex()
                .justify_end()
                .child(card)
                .into_any_element(),
        )
    }
}
