//! Sharing music with another library on the network (ADR 0019): the dialog
//! that shows an invitation or takes its code, asks before receiving, and
//! follows the transfer. The core owns the exchange (`StatusViewModel::share`).
//! The mobile apps say the same things in the same words (`app/share.tsx`).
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
    card, dialog_footer, dialog_header, h_flex, icon, modal_layer, mono, primary_button,
    secondary_button, v_flex,
};
use crate::components::window_header::header_progress_button;
use crate::helpers::{format_bytes, format_bytes_of, tracks_text};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// The largest side of the drawn QR code, quiet border included.
const QR_SIZE: f32 = 174.;
/// Light modules around a QR code, which a scanner needs to find it.
const QR_QUIET: usize = 4;
/// The side of the cover, square and as high as what is said beside it.
const COVER_SIZE: f32 = 400.;
/// The width of the text beside the cover.
const OFFER_WIDTH: f32 = 340.;

/// The share dialog. What it shows is the core's `ShareView`.
#[derive(Default)]
pub(crate) struct ShareModal {
    /// The code to type, on the receiving side, while nothing is shared yet.
    pub(crate) code: Option<CodeField>,
    /// The music last shown, which stays while the exchange ends: the dialog
    /// keeps its size.
    offer: Option<ShareOffer>,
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

/// The music `share` is about, once known.
fn offer_of(share: &ShareView) -> Option<&ShareOffer> {
    match share {
        ShareView::Inviting { offer, .. }
        | ShareView::Preview { offer, .. }
        | ShareView::Transferring { offer, .. } => Some(offer),
        _ => None,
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
            // An album cover's corners (`rounded_md`).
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

/// The square of the music's picture: empty while the music is prepared, a
/// note if it has none. The text is beside it or, in a narrow window, under it.
fn cover(offer: Option<&ShareOffer>, beside: bool) -> impl IntoElement + use<> {
    let t = theme();
    // Inside the card's border.
    let square = div()
        .map(|square| {
            if beside {
                square.rounded_l(px(5.))
            } else {
                square.rounded_t(px(5.))
            }
        })
        .flex_none()
        .size(px(COVER_SIZE))
        .bg(t.artwork_fallback_bg);
    match offer.map(|offer| offer.cover.clone()) {
        Some(Some(path)) => square.child(img(path).size_full().object_fit(ObjectFit::Cover).map(
            |image| {
                if beside {
                    image.rounded_l(px(5.))
                } else {
                    image.rounded_t(px(5.))
                }
            },
        )),
        Some(None) => square
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(96.))
            .text_color(t.artwork_fallback_text)
            .child("♪"),
        None => square,
    }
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

fn invitation(code: &str, qr: &[Vec<bool>], offer: &ShareOffer, missing: u32) -> AnyElement {
    let t = theme();
    v_flex()
        .gap_3()
        .child(heading(offer))
        .child(
            h_flex()
                .gap_4()
                .when(!qr.is_empty(), |this| this.child(qr_code(qr)))
                .child(
                    mono(div())
                        .text_2xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(selectable_text(
                            "share-invitation-code",
                            code.replace('-', "\n"),
                        )),
                ),
        )
        .child(line(
            "share-invitation-help",
            "On the other device, open Receive music, then scan or enter this code.",
        ))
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
        .gap_3()
        .child(heading(offer))
        .child(progress_bar(4., fraction(done, bytes), t.accent))
        .child(
            mono(div())
                .text_xs()
                .text_color(t.text_muted)
                .child(selectable_text(
                    "share-progress",
                    format_bytes_of(done, bytes),
                )),
        )
        .child(line(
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
            // A complete code is asked for at once.
            _subscription: cx.subscribe_in(&input, window, |this, _, _: &Edited, window, cx| {
                this.submit_share_code(window, cx);
            }),
            input,
        };
        self.open_overlay(
            Overlay::Share(ShareModal {
                code: Some(code),
                offer: None,
            }),
            window,
            cx,
        );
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

    /// After `previous`, the dialog remembers the music; a transfer that ended
    /// while it was hidden says so in a toast.
    pub(crate) fn share_changed(&mut self, previous: Option<ShareView>, cx: &mut Context<Self>) {
        if let Some(modal) = self.share_modal_mut() {
            if let Some(offer) = previous.as_ref().and_then(offer_of) {
                modal.offer = Some(offer.clone());
            }
            return;
        }
        if !matches!(previous, Some(ShareView::Transferring { .. })) {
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
                self.show_toast("The other person declined the music.".into(), true, cx);
            }
            Some(ShareView::SameLibrary) => {
                self.show_success_toast("Same library — no transfer needed.".into(), cx);
            }
            Some(ShareView::Failed(error)) => {
                self.show_toast(format!("Couldn't share the music: {error}"), false, cx);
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
        window: &Window,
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
        let receiving = modal.code.is_some();
        let role = if receiving {
            "Receive music"
        } else {
            "Give to someone"
        };
        let share = &self.status_view.share;
        let preparing = match share {
            None => !receiving,
            share => *share == Some(ShareView::Preparing),
        };
        let (title, body, buttons) = match (share, &modal.code) {
            (None, Some(code)) => (
                role,
                v_flex()
                    .gap_3()
                    .child(line(
                        "receive-help",
                        "On the other device, choose Give to someone nearby, then type its code.",
                    ))
                    .child(v_flex().items_center().child(code.input.clone()))
                    .into_any_element(),
                vec![close("Cancel", cx)],
            ),
            (None | Some(ShareView::Preparing), _) => (
                role,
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
                role,
                invitation(code, qr, offer, *missing),
                vec![close("Cancel", cx)],
            ),
            (Some(ShareView::Connecting { direct }), _) => (
                "Connecting…",
                line(
                    "share-connecting",
                    if *direct {
                        "Connecting directly over Wi-Fi. Internet access may pause."
                    } else {
                        "Keep Tape open on both devices."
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
                    role,
                    v_flex()
                        .gap_1()
                        .child(line("share-preview", format!("{from} gives you")))
                        .child(heading(offer))
                        .into_any_element(),
                    vec![
                        close("Decline", cx),
                        primary_button(
                            "accept-share",
                            "Accept",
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
                        "Cancel",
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
                div()
                    .when(*skipped > 0, |this| {
                        this.child(line(
                            "share-sent",
                            skipped_text(*skipped).trim_start().to_owned(),
                        ))
                    })
                    .into_any_element(),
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
                "Declined",
                line("share-declined", "The other person declined the music."),
                vec![close("Done", cx)],
            ),
            (Some(ShareView::SameLibrary), _) => (
                "Same library — no transfer needed",
                line(
                    "share-same-library",
                    "Both devices have this library. Its music syncs between them.",
                ),
                vec![close("Done", cx)],
            ),
            (Some(ShareView::Failed(error)), _) => {
                let mut buttons = vec![close("Close", cx)];
                if receiving {
                    buttons.push(primary_button(
                        "retry-share-code",
                        "Try again",
                        Some(Box::new(cx.listener(|this, _, window, cx| {
                            if this.dispatch_share(ShareCommand::Close, None) {
                                if let Some(modal) = this.share_modal_mut() {
                                    modal.offer = None;
                                }
                                this.focus_top(window, cx);
                            }
                            cx.notify();
                        }))),
                    ));
                }
                let failure = if receiving {
                    "Couldn't receive the music"
                } else {
                    "Couldn't share the music"
                };
                (role, error_note(failure, error.clone()), buttons)
            }
        };
        let offer = share.as_ref().and_then(offer_of);
        // What is said without the music's title has one of its own.
        let titled = offer.is_none() && !preparing;
        let offer = offer.or(modal.offer.as_ref());
        // With a margin around the dialog.
        let beside = window.viewport_size().width >= px(COVER_SIZE + OFFER_WIDTH + 40.);
        let width = COVER_SIZE + if beside { OFFER_WIDTH } else { 0. };
        let card = if preparing || offer.is_some() {
            // The picture takes the header's place, as on mobile. Its card has a
            // border of 1 on each side.
            card(width + 2.).p_0().child(
                div()
                    .id("share-body")
                    .flex()
                    .when(!beside, |body| body.flex_col())
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(cover(offer, beside))
                    .child(
                        v_flex()
                            .map(|text| {
                                if beside {
                                    text.flex_1()
                                } else {
                                    text.flex_none()
                                }
                            })
                            .min_w_0()
                            .justify_between()
                            .gap_3()
                            .p_4()
                            .child(
                                v_flex()
                                    .gap_3()
                                    .when(titled, |text| {
                                        text.child(dialog_header(title, None::<&str>, None))
                                    })
                                    .child(body),
                            )
                            .child(dialog_footer(None, buttons)),
                    ),
            )
        } else {
            card(420.)
                .child(dialog_header(title, None::<&str>, None))
                .child(
                    div()
                        .id("share-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(body),
                )
                .child(dialog_footer(None, buttons))
        };
        // The backdrop does not close it: a stray click would end the share.
        modal_layer("share-modal", card, None)
    }
}

#[cfg(test)]
mod tests;
