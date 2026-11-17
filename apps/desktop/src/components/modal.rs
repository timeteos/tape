use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Pixels, Window, div};

use crate::theme::theme;

pub(crate) type BackdropClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A full-window modal layer: a dimmed backdrop that blocks all mouse input
/// (clicks, hover, scroll) to everything behind it, with `card` centered on top.
///
/// `backdrop_id` must be unique per modal. When `on_backdrop_click` is `None`
/// the backdrop still swallows clicks but does nothing with them.
pub(crate) fn modal_layer(
    backdrop_id: &'static str,
    card: impl IntoElement,
    on_backdrop_click: Option<BackdropClick>,
) -> AnyElement {
    modal_layer_at(backdrop_id, card, on_backdrop_click, None)
}

/// [`modal_layer`] with the top edge of the card `top` from the window's, so
/// that a card that grows does not move; centered when `None`.
pub(crate) fn modal_layer_at(
    backdrop_id: &'static str,
    card: impl IntoElement,
    on_backdrop_click: Option<BackdropClick>,
    top: Option<Pixels>,
) -> AnyElement {
    let t = theme();
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .child(
            div()
                .id(backdrop_id)
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .bg(t.bg_overlay)
                .occlude()
                .when_some(on_backdrop_click, |this, on_click| this.on_click(on_click)),
        )
        .child(
            div()
                .size_full()
                .flex()
                .justify_center()
                .map(|this| match top {
                    Some(top) => this.items_start().pt(top),
                    None => this.items_center(),
                })
                .child(
                    // The card gets its own hitbox so clicks on it never reach the backdrop.
                    div().id((backdrop_id, 1usize)).occlude().child(card),
                ),
        )
        .into_any_element()
}
