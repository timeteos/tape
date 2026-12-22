//! Sharing music with another library on the network (ADR 0019): the dialog
//! that shows an invitation or takes its code, asks before receiving, and
//! follows the transfer. The core owns the exchange (`StatusViewModel::share`).
//!
//! Closing the dialog ends the exchange, except while files are moving: the
//! header's button then follows the transfer and opens the dialog again.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, ObjectFit, Pixels, SharedString, Subscription,
    Window, canvas, div, fill, img, point, px, rems,
};
use tape_app::{AppCommand, ExportScope, ShareCommand, ShareOffer, ShareView};
use tape_network::pairing_code::DEFAULT_LENGTH;

use crate::components::library_onboarding_modal::error_note;
use crate::components::progress::{fraction, progress_bar, progress_ring};
use crate::components::selectable_text::selectable_text;
use crate::components::text_input::{Edited, TextInput};
use crate::components::track_row::rounded_fill;
use crate::components::ui::{
    OnClick, card, dialog_footer, dialog_header, field_label, h_flex, icon, modal_layer, mono,
    muted_text, primary_button, secondary_button, v_flex,
};
use crate::components::window_header::header_progress_button;
use crate::helpers::{format_bytes, format_bytes_of, tracks_text};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// The largest side of the drawn QR code, quiet border included.
const QR_SIZE: f32 = 232.;
/// Light modules around a QR code, which a scanner needs to find it.
const QR_QUIET: usize = 4;

/// The share dialog. What it shows is the core's `ShareView`.
#[derive(Default)]
pub(crate) struct ShareModal {
    /// The code to type, on the receiving side, while nothing is shared yet.
    pub(crate) code: Option<CodeField>,
}

pub(crate) struct CodeField {
    pub(crate) input: Entity<TextInput>,
    _subscription: Subscription,
}

/// What closing the dialog tells the core; `None` leaves the share going.
fn closing_command(share: &ShareView) -> Option<ShareCommand> {
    match share {
        ShareView::Preview { .. } => Some(ShareCommand::Decline),
        ShareView::Transferring { .. } => None,
        _ => Some(ShareCommand::Close),
    }
}

fn is_finished(share: &ShareView) -> bool {
    matches!(
        share,
        ShareView::Sent { .. }
            | ShareView::Received { .. }
            | ShareView::Declined
            | ShareView::SameLibrary
            | ShareView::Failed(_)
    )
}

/// The 12 characters of a typed or pasted code, whatever separates them;
/// `None` if there are more or fewer.
fn share_code(text: &str) -> Option<String> {
    let code: String = text
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (code.len() == DEFAULT_LENGTH).then_some(code)
}

/// The dark runs of a row of modules, as (first column, one past the last).
fn dark_runs(row: &[bool]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start = None;
    for (column, dark) in row.iter().copied().chain([false]).enumerate() {
        match (dark, start) {
            (true, None) => start = Some(column),
            (false, Some(first)) => {
                runs.push((first, column));
                start = None;
            }
            _ => {}
        }
    }
    runs
}

/// A QR code from its modules, dark on light in both themes for scanners.
fn qr_code(modules: &[Vec<bool>]) -> impl IntoElement + use<> {
    let side = modules.len() + 2 * QR_QUIET;
    let runs: Vec<_> = modules.iter().map(|row| dark_runs(row)).collect();
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let t = theme();
            // The corners of the cover beside it (`rounded_md`).
            let radius = rems(0.375).to_pixels(window.rem_size());
            rounded_fill(bounds, radius, t.qr_light, window);
            // Whole device pixels: all modules the same size, without seams.
            let scale = window.scale_factor();
            let module = (bounds.size.width.as_f32() * scale / side as f32)
                .floor()
                .max(1.);
            let margin = ((bounds.size.width.as_f32() * scale - module * side as f32) / 2.).floor();
            let at = |origin: Pixels, index: usize| {
                let first = (origin.as_f32() * scale).round() + margin;
                px((first + (index + QR_QUIET) as f32 * module) / scale)
            };
            for (row, runs) in runs.iter().enumerate() {
                for (first, end) in runs {
                    window.paint_quad(fill(
                        Bounds::from_corners(
                            point(at(bounds.origin.x, *first), at(bounds.origin.y, row)),
                            point(at(bounds.origin.x, *end), at(bounds.origin.y, row + 1)),
                        ),
                        t.qr_dark,
                    ));
                }
            }
        },
    )
    .flex_none()
    .size(px(QR_SIZE))
}

/// A dialog's sentence.
fn line(id: &'static str, text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_color(theme().text_muted)
        .child(selectable_text(id, text))
        .into_any_element()
}

/// " 2 tracks could not be shared.", or nothing.
fn skipped_text(skipped: usize) -> String {
    match skipped {
        0 => String::new(),
        n => format!(" {} could not be shared.", tracks_text(n)),
    }
}

/// The picture of the music offered, if it has one.
fn cover(offer: &ShareOffer, side: f32) -> Option<impl IntoElement + use<>> {
    let path = offer.cover.clone()?;
    Some(
        img(path)
            .flex_none()
            .size(px(side))
            .object_fit(ObjectFit::Cover)
            .rounded_md(),
    )
}

/// What is offered: its title, its artist and its size.
fn heading(offer: &ShareOffer) -> impl IntoElement + use<> {
    let size = format!(
        "{} · about {}",
        tracks_text(offer.tracks as usize),
        format_bytes(offer.bytes)
    );
    v_flex()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .text_lg()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(selectable_text("share-title", offer.title.clone())),
        )
        .children(
            offer
                .subtitle
                .clone()
                .map(|text| line("share-subtitle", text)),
        )
        .child(line("share-size", size))
}

/// The offer beside its picture.
fn summary(offer: &ShareOffer) -> impl IntoElement + use<> {
    h_flex()
        .gap_4()
        .children(cover(offer, 112.))
        .child(heading(offer))
}

fn invitation(code: &str, qr: &[Vec<bool>], offer: &ShareOffer, missing: u32) -> AnyElement {
    let t = theme();
    v_flex()
        .items_center()
        .gap_3()
        .child(div().w_full().child(heading(offer)))
        .child(
            h_flex()
                .gap_4()
                .children(cover(offer, QR_SIZE))
                .when(!qr.is_empty(), |this| this.child(qr_code(qr))),
        )
        .child(
            mono(div())
                .text_2xl()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
                .child(selectable_text("share-invitation-code", code.to_owned())),
        )
        .child(
            muted_text(
                "share-invitation-help",
                "Open Receive music in Tape on the other device, then scan or enter this one-time code.",
            )
            .text_center(),
        )
        .when(missing > 0, |this| {
            let are = if missing == 1 { "is" } else { "are" };
            this.child(div().text_color(t.warning).child(selectable_text(
                "share-missing",
                format!(
                    "{} {are} not on this computer and will not be sent.",
                    tracks_text(missing as usize)
                ),
            )))
        })
        .into_any_element()
}

fn transfer(done: u64, offer: &ShareOffer) -> AnyElement {
    let t = theme();
    let bytes = offer.bytes;
    v_flex()
        .gap(px(5.))
        .child(div().pb_2().child(summary(offer)))
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .child("Transferring music")
                .child(
                    mono(div())
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(selectable_text(
                            "share-progress",
                            format_bytes_of(done, bytes),
                        )),
                ),
        )
        .child(progress_bar(4., fraction(done, bytes), t.accent))
        .child(muted_text(
            "share-progress-help",
            "Keep Tape open on both devices. You can hide this window.",
        ))
        .into_any_element()
}

impl TapeRoot {
    /// Offers the tracks of `scope` to another device.
    pub(crate) fn share_scope(
        &mut self,
        scope: ExportScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.status_view.can_import {
            return;
        }
        if let Some(share) = &self.status_view.share {
            if !is_finished(share) {
                self.show_toast("Music is already being shared.".into(), true, cx);
                self.open_overlay(Overlay::Share(ShareModal::default()), window, cx);
                return;
            }
            self.dispatch_share(ShareCommand::Close, None);
        }
        if self.dispatch_share(ShareCommand::Send(scope), Some(ShareView::Preparing)) {
            self.open_overlay(Overlay::Share(ShareModal::default()), window, cx);
        }
    }

    /// Opens the dialog to type a code in, or on the share going on.
    pub(crate) fn open_receive_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.status_view.can_import {
            return;
        }
        if self.status_view.share.as_ref().is_some_and(is_finished) {
            self.dispatch_share(ShareCommand::Close, None);
        }
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx)
                .with_monospace_columns(DEFAULT_LENGTH + 2)
                .centered();
            input.set_placeholder("XXXX-XXXX-XXXX");
            input
        });
        let code = CodeField {
            _subscription: cx.subscribe(&input, |_, _, _: &Edited, cx| cx.notify()),
            input,
        };
        self.open_overlay(Overlay::Share(ShareModal { code: Some(code) }), window, cx);
    }

    /// Sends `command` and shows `next` until the core publishes its own
    /// view, so that a second click cannot send it twice.
    fn dispatch_share(&mut self, command: ShareCommand, next: Option<ShareView>) -> bool {
        let sent = self.dispatch(AppCommand::Share(command));
        if sent {
            self.status_view.share = next;
        }
        sent
    }

    /// The dialog is closed: ends the share, unless files are moving.
    pub(crate) fn share_modal_closed(&mut self) {
        if let Some(command) = self.status_view.share.as_ref().and_then(closing_command) {
            self.dispatch_share(command, None);
        }
    }

    /// Connects with the code typed, if it is whole.
    pub(crate) fn submit_share_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.status_view.share.is_some() {
            return;
        }
        let Some(code) = self.typed_share_code(cx) else {
            return;
        };
        if self.dispatch_share(
            ShareCommand::Receive(code),
            Some(ShareView::Connecting { direct: false }),
        ) {
            // The input is gone: the root takes the keys, Escape among them.
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    fn typed_share_code(&self, cx: &App) -> Option<String> {
        let input = self.share_modal()?.code.as_ref()?.input.read(cx);
        (!input.is_composing())
            .then(|| share_code(input.text()))
            .flatten()
    }

    /// A transfer that ended while its dialog was hidden says so in a toast.
    pub(crate) fn report_hidden_share(
        &mut self,
        previous: Option<ShareView>,
        cx: &mut Context<Self>,
    ) {
        if self.share_modal().is_some() || !matches!(previous, Some(ShareView::Transferring { .. }))
        {
            return;
        }
        match &self.status_view.share {
            Some(ShareView::Sent { skipped }) => {
                let text = format!("Music sent.{}", skipped_text(*skipped));
                self.show_success_toast(text, cx);
            }
            Some(ShareView::Received { skipped }) => {
                let text = format!("Music received.{}", skipped_text(*skipped));
                self.show_success_toast(text, cx);
            }
            Some(ShareView::Declined) => {
                self.show_toast("The other device declined the music.".into(), true, cx);
            }
            Some(ShareView::SameLibrary) => {
                self.show_success_toast("Same library — no transfer needed.".into(), cx);
            }
            Some(ShareView::Failed(error)) => {
                self.show_toast(format!("Couldn't share music: {error}"), false, cx);
            }
            _ => return,
        }
        self.dispatch_share(ShareCommand::Close, None);
    }

    /// The progress of the files moving, in place of the header's receive
    /// button; `None` when none are.
    pub(crate) fn render_share_progress_button(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(ShareView::Transferring { done, offer }) = &self.status_view.share else {
            return None;
        };
        let (done, bytes) = (*done, offer.bytes);
        let t = theme();
        Some(
            header_progress_button(
                "header-share",
                progress_ring(18., Some(fraction(done, bytes)), t.accent).into_any_element(),
                icon(Icon::MonitorSmartphone, 10., t.icon),
                (
                    "Transferring music",
                    vec![format_bytes_of(done, bytes).into()],
                ),
                matches!(self.overlays.last(), Some(Overlay::Share(_))),
                |_| Overlay::Share(ShareModal::default()),
                cx,
            )
            .into_any_element(),
        )
    }

    pub(crate) fn render_share_modal(
        &self,
        modal: &ShareModal,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close = |label: &'static str, cx: &mut Context<Self>| {
            secondary_button(
                "close-share",
                label,
                Some(Box::new(cx.listener(|this, _, window, cx| {
                    this.close_overlay(window, cx);
                }))),
            )
        };
        let (title, body, buttons) = match (&self.status_view.share, &modal.code) {
            (None, Some(code)) => {
                let submit = self.typed_share_code(cx).map(|_| {
                    Box::new(cx.listener(|this, _, window, cx| this.submit_share_code(window, cx)))
                        as OnClick
                });
                (
                    "Receive music",
                    v_flex()
                        .gap_3()
                        .child(line(
                            "receive-help",
                            "Enter the code shown by the other device.",
                        ))
                        .child(
                            v_flex()
                                .items_center()
                                .gap_2()
                                .child(field_label("Sharing code"))
                                .child(code.input.clone()),
                        )
                        .into_any_element(),
                    vec![
                        close("Cancel", cx),
                        primary_button("submit-share-code", "Connect", submit),
                    ],
                )
            }
            (None | Some(ShareView::Preparing), _) => (
                "Share music",
                line("share-preparing", "Preparing the music…"),
                vec![close("Cancel", cx)],
            ),
            (
                Some(ShareView::Inviting {
                    code,
                    qr,
                    offer,
                    missing,
                    // Only the mobile apps use Bluetooth.
                    limit: _,
                }),
                _,
            ) => (
                "Share music",
                invitation(code, qr, offer, *missing),
                vec![close("Cancel", cx)],
            ),
            (Some(ShareView::Connecting { direct }), _) => (
                "Connecting",
                line(
                    "share-connecting",
                    if *direct {
                        "Connecting directly to the other device. This computer leaves its Wi-Fi \
                         network until the music is shared, so internet access may pause."
                    } else {
                        "Looking for the other device…"
                    },
                ),
                vec![close("Cancel", cx)],
            ),
            (Some(ShareView::Preview { sender, offer }), _) => {
                let accepted = offer.clone();
                let from = match sender.as_str() {
                    "" => "Someone",
                    name => name,
                };
                (
                    "Receive music?",
                    v_flex()
                        .gap_3()
                        .child(line("share-preview", format!("{from} gives you")))
                        .child(summary(offer))
                        .child(muted_text(
                            "share-preview-help",
                            "The music is copied into your library. The other device gets no \
                             access to it.",
                        ))
                        .into_any_element(),
                    vec![
                        close("Decline", cx),
                        primary_button(
                            "accept-share",
                            "Receive",
                            Some(Box::new(cx.listener(move |this, _, _, cx| {
                                this.dispatch_share(
                                    ShareCommand::Accept,
                                    Some(ShareView::Transferring {
                                        done: 0,
                                        offer: accepted.clone(),
                                    }),
                                );
                                cx.notify();
                            }))),
                        ),
                    ],
                )
            }
            (Some(ShareView::Transferring { done, offer }), _) => (
                "Transferring music",
                transfer(*done, offer),
                vec![
                    secondary_button(
                        "stop-share",
                        "Stop",
                        Some(Box::new(cx.listener(|this, _, window, cx| {
                            if this.dispatch_share(ShareCommand::Close, None) {
                                this.close_overlay(window, cx);
                            }
                        }))),
                    ),
                    close("Hide", cx),
                ],
            ),
            (Some(ShareView::Sent { skipped }), _) => (
                "Music sent",
                line(
                    "share-sent",
                    match skipped_text(*skipped) {
                        text if text.is_empty() => "The other device has all of it.".to_owned(),
                        text => text.trim_start().to_owned(),
                    },
                ),
                vec![close("Done", cx)],
            ),
            (Some(ShareView::Received { skipped }), _) => (
                "Music received",
                line(
                    "share-received",
                    format!("It is in your library.{}", skipped_text(*skipped)),
                ),
                vec![close("Done", cx)],
            ),
            (Some(ShareView::Declined), _) => (
                "Music declined",
                line("share-declined", "The other device declined the music."),
                vec![close("Close", cx)],
            ),
            (Some(ShareView::SameLibrary), _) => (
                "Same library — no transfer needed",
                line(
                    "share-same-library",
                    "Both devices belong to the same library, so they already share its music. \
                     Nothing was copied.",
                ),
                vec![close("Done", cx)],
            ),
            (Some(ShareView::Failed(error)), code) => {
                let mut buttons = vec![close("Close", cx)];
                if code.is_some() {
                    buttons.push(primary_button(
                        "retry-share-code",
                        "Try again",
                        Some(Box::new(cx.listener(|this, _, window, cx| {
                            if this.dispatch_share(ShareCommand::Close, None) {
                                this.focus_top(window, cx);
                            }
                            cx.notify();
                        }))),
                    ));
                }
                (
                    "Share music",
                    error_note("Couldn't share music", error.clone()),
                    buttons,
                )
            }
        };
        // Room for the picture beside the QR code.
        let wide = matches!(&self.status_view.share,
            Some(ShareView::Inviting { offer, .. }) if offer.cover.is_some());
        let card = card(if wide { 540. } else { 420. })
            .child(dialog_header(title, None::<&str>, None))
            .child(
                div()
                    .id("share-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(dialog_footer(None, buttons));
        // The backdrop does not close it: a stray click would end the share.
        modal_layer("share-modal", card, None)
    }
}

#[cfg(test)]
mod tests;
