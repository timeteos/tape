//! The bug report dialog: a title, what went wrong, how to answer, and the
//! recent log if the user agrees to send it. [`crate::bug_report`] sends it.
//!
//! Its card is a form (`TapeEditor`): Tab moves between the fields, and
//! Enter in a one-line field or ctrl/cmd-Enter anywhere sends.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Subscription, Window, div, px};

use crate::bug_report::{self, BugReport, MAX_CONTACT_CHARS, MAX_MESSAGE_CHARS, MAX_TITLE_CHARS};
use crate::components::text_input::{Edited, TextInput};
use crate::components::ui::{
    OnClick, card, checkbox, dialog_footer, dialog_header, field_label, h_flex, modal_layer,
    muted_text, primary_button, secondary_button, v_flex, warning_note,
};
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;
use crate::{FocusNextField, FocusPreviousField, SaveEdit};

/// Rows the message shows before it scrolls.
const MESSAGE_ROWS: usize = 8;

pub(crate) struct BugReportModal {
    pub(crate) title: Entity<TextInput>,
    message: Entity<TextInput>,
    contact: Entity<TextInput>,
    include_log: bool,
    sending: bool,
    /// Why the last attempt failed.
    error: Option<String>,
    /// Send is enabled once the title and the message have text.
    _subscriptions: [Subscription; 2],
}

impl BugReportModal {
    /// Whether it has the title and the message the endpoint requires.
    fn is_complete(&self, cx: &gpui::App) -> bool {
        [&self.title, &self.message]
            .iter()
            .all(|input| !input.read(cx).text().trim().is_empty())
    }
}

impl TapeRoot {
    pub(crate) fn open_bug_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One open already keeps what it has, being written or sent.
        if self.bug_report_mut().is_some() || !self.can_replace_editor(cx) {
            return;
        }
        let title = cx.new(|cx| {
            let mut input = TextInput::new("", cx).with_max_chars(MAX_TITLE_CHARS);
            input.set_placeholder("The problem in a few words");
            input
        });
        let message = cx.new(|cx| {
            let mut input = TextInput::new("", cx)
                .multiline(MESSAGE_ROWS)
                .with_max_chars(MAX_MESSAGE_CHARS);
            input.set_placeholder("What you did, what happened, and what you expected");
            input
        });
        let contact = cx.new(|cx| {
            let mut input = TextInput::new("", cx).with_max_chars(MAX_CONTACT_CHARS);
            input.set_placeholder("An email address, if you would like an answer");
            input
        });
        let subscriptions =
            [&title, &message].map(|input| cx.subscribe(input, |_, _, _: &Edited, cx| cx.notify()));
        let modal = BugReportModal {
            title,
            message,
            contact,
            include_log: false,
            sending: false,
            error: None,
            _subscriptions: subscriptions,
        };
        self.open_overlay(Overlay::BugReport(modal), window, cx);
    }

    fn send_bug_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.bug_report_mut() else {
            return;
        };
        if modal.sending || !modal.is_complete(cx) {
            return;
        }
        // Tells the dialog that sent it from one opened since.
        let sender = modal.message.entity_id();
        let log = modal.include_log.then(crate::logging::recent);
        let report = BugReport::new(
            modal.title.read(cx).text(),
            modal.message.read(cx).text(),
            modal.contact.read(cx).text(),
            log,
        );
        modal.sending = true;
        modal.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = crate::http::run_on_thread(move || bug_report::send(report)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // The dialog that sent it, unless it was closed meanwhile.
                let modal = this
                    .bug_report_mut()
                    .filter(|modal| modal.message.entity_id() == sender);
                match (result, modal) {
                    (Ok(()), modal) => {
                        if modal.is_some() {
                            this.close_overlay(window, cx);
                        }
                        this.show_success_toast("Report sent. Thank you!".to_owned(), cx);
                    }
                    (Err(error), Some(modal)) => {
                        modal.sending = false;
                        modal.error = Some(error);
                    }
                    (Err(error), None) => {
                        this.show_toast(format!("The report was not sent. {error}"), false, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_bug_report_modal(
        &self,
        modal: &BugReportModal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme();
        let can_send = !modal.sending && modal.is_complete(cx);
        let include_log = modal.include_log;
        let system = bug_report::os_version()
            .clone()
            .unwrap_or_else(|| std::env::consts::OS.to_owned());

        let log_choice = h_flex()
            .id("bug-report-log")
            .items_start()
            .gap_2()
            .px(px(8.))
            .py(px(6.))
            .rounded_sm()
            .cursor_pointer()
            .hover(|style| style.bg(theme().ghost_hover))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(modal) = this.bug_report_mut() {
                    modal.include_log = !modal.include_log;
                    cx.notify();
                }
            }))
            .child(div().pt(px(3.)).child(checkbox(include_log)))
            .child(
                v_flex()
                    .gap_0p5()
                    .child(div().text_sm().child("Include the recent log"))
                    .child(div().text_xs().text_color(t.text_muted).child(
                        "Tape's latest messages. They can name your files, tracks and devices.",
                    )),
            );

        let close = |cx: &mut Context<Self>| {
            Box::new(cx.listener(|this, _, window, cx| this.close_overlay(window, cx))) as OnClick
        };
        let send = can_send.then(|| {
            Box::new(cx.listener(|this, _, window, cx| this.send_bug_report(window, cx))) as OnClick
        });

        let body = card(520.)
            .id("bug-report")
            .key_context("TapeEditor")
            .on_action(cx.listener(|this, _: &SaveEdit, window, cx| {
                cx.stop_propagation();
                this.send_bug_report(window, cx);
            }))
            .on_action(cx.listener(|_, _: &FocusNextField, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPreviousField, window, cx| window.focus_prev(cx)))
            .child(dialog_header(
                "Report a problem",
                Some("It goes to Tape's developers as a private issue."),
                None,
            ))
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label("Title"))
                    .child(modal.title.clone()),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label("What went wrong"))
                    .child(modal.message.clone()),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(field_label("Contact (optional)"))
                    .child(modal.contact.clone()),
            )
            .child(log_choice)
            .child(muted_text(
                "bug-report-sent-with",
                format!("Also sent: Tape {}, {system}.", bug_report::app_version()),
            ))
            .children(modal.error.clone().map(warning_note))
            .child(dialog_footer(
                None,
                [
                    secondary_button("cancel-bug-report", "Cancel", Some(close(cx))),
                    primary_button(
                        "send-bug-report",
                        if modal.sending { "Sending…" } else { "Send" },
                        send,
                    ),
                ],
            ));
        // A stray click outside does not lose what was written.
        modal_layer("bug-report-modal", body, None)
    }
}
