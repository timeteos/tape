//! The headers screens inside a dialog share: where the screen sits
//! (`subscreen_header`) and which album it is about (`album_header`).

use gpui::prelude::*;
use gpui::{AnyElement, Div, ObjectFit, SharedString, div, px};
use tape_app::Artwork;

use super::{OnClick, artwork_img, clickable, ghost_icon_button, h_flex, icon, v_flex};
use crate::icons::Icon;
use crate::theme::theme;

/// The header of a screen inside a dialog: "← {back} / {title}" on the left,
/// where a click on the left part goes back to the screen it came from (`back`
/// names it, `None` while going back is not possible), and ✕ on the right,
/// which always closes the whole dialog.
pub(crate) fn subscreen_header(
    back: &str,
    on_back: Option<OnClick>,
    title: &str,
    on_close: OnClick,
) -> Div {
    let t = theme();
    let back = h_flex()
        .id("subscreen-back")
        .flex_none()
        .h(px(22.))
        .px(px(6.))
        .gap_1()
        .rounded_sm()
        .text_xs()
        .text_color(if on_back.is_some() {
            t.text_secondary
        } else {
            t.icon_disabled
        })
        .child(icon(Icon::ChevronLeft, 12., t.icon))
        .child(back.to_owned());
    h_flex()
        .flex_none()
        .gap_1()
        .child(clickable(
            back,
            on_back,
            t.ghost_hover,
            Some(t.ghost_selected),
        ))
        .child(div().text_color(t.text_faint).child("/"))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .px(px(6.))
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        )
        .child(ghost_icon_button("subscreen-close", Icon::Close, on_close))
}

/// The album a screen is about: its cover (64px, a blank tile without one),
/// title and subtitle, and an optional element at the trailing edge.
pub(crate) fn album_header(
    cover: Option<&Artwork>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
) -> Div {
    let t = theme();
    let tile = div()
        .size(px(64.))
        .flex_none()
        .rounded_sm()
        .overflow_hidden()
        .bg(t.artwork_fallback_bg)
        .children(
            cover.map(|cover| artwork_img(cover, |image| image.object_fit(ObjectFit::Cover))),
        );
    h_flex()
        .flex_none()
        .gap_3()
        .child(tile)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.into()),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(subtitle.into()),
                ),
        )
        .children(trailing)
}
