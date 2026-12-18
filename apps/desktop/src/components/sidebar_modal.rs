//! The frame of a modal whose pages are listed in a sidebar: Settings and
//! Listening. A header with the title and the close button, the sidebar on
//! the left, the page on the right.
//!
//! The page scrolls edge to edge, as the app's listings do: its scroll area
//! reaches the modal's right and bottom borders, and its content keeps a
//! gutter inside instead. GPUI clips children to rectangles, not to the
//! card's rounded corners: the gutter, wider than a corner, is what keeps
//! scrolled content out of the bottom right corner, and the scrollbar ends
//! above it.

use gpui::prelude::*;
use gpui::{AnyElement, EntityId, ScrollHandle, SharedString, div, point, px, rems};

use crate::components::scrollbar::{Scrollbar, ScrollbarState};
use crate::components::ui::{
    OnClick, dialog_header, h_flex, icon, modal_card, modal_layer, sidebar_row, v_flex,
};
use crate::icons::Icon;
use crate::theme::theme;

/// The card's size, before the window caps it.
const WIDTH: f32 = 860.;
const HEIGHT: f32 = 700.;
/// [`modal_card`]'s corner radius: what the scrollbar and the sidebar's
/// rows stay above.
const CORNER: f32 = 6.;
const SIDEBAR_WIDTH: f32 = 200.;
/// The page's inner margin, wider than [`CORNER`].
pub(crate) const PAGE_GUTTER: f32 = 24.;

/// The scroll position of the page shown, kept by the root: one for every
/// sidebar modal, since only one is open at a time.
#[derive(Default)]
pub(crate) struct PageScroll {
    pub(crate) handle: ScrollHandle,
    pub(crate) scrollbar: ScrollbarState,
}

impl PageScroll {
    /// Back to the top, for another page.
    pub(crate) fn reset(&self) {
        self.handle.set_offset(point(px(0.), px(0.)));
    }
}

/// The whole modal: `sidebar` holds [`nav_heading`]s and [`nav_item`]s,
/// `page` is a [`scroll_page`] or an area that scrolls itself.
pub(crate) fn sidebar_modal(
    id: &'static str,
    title: impl Into<SharedString>,
    sidebar: impl IntoIterator<Item = AnyElement>,
    page: AnyElement,
    close: impl Fn() -> OnClick,
) -> AnyElement {
    let t = theme();
    let card = modal_card(WIDTH)
        .h(px(HEIGHT))
        .text_size(rems(13. / 16.))
        .text_color(t.text_primary)
        .child(
            dialog_header(title, None::<&str>, Some(close()))
                .h(px(44.))
                .pl(px(16.))
                .pr(px(10.))
                .border_b_1()
                .border_color(t.border_modal),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(
                    v_flex()
                        .id((id, 0usize))
                        .w(px(SIDEBAR_WIDTH))
                        .max_w(gpui::relative(0.35))
                        .flex_none()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(8.))
                        .pt(px(8.))
                        .pb(px(8. + CORNER))
                        .gap(px(2.))
                        .bg(t.bg_panel)
                        .rounded_bl(px(CORNER))
                        .border_r_1()
                        .border_color(t.border_modal)
                        .children(sidebar),
                )
                .child(div().flex().flex_1().min_w_0().min_h_0().child(page)),
        );
    modal_layer(id, card, Some(close()))
}

/// A group's name in the sidebar, above its pages.
pub(crate) fn nav_heading(text: impl Into<SharedString>) -> AnyElement {
    let t = theme();
    div()
        .px(px(10.))
        .pt(px(12.))
        .pb(px(4.))
        .truncate()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(t.text_faint)
        .child(text.into())
        .into_any_element()
}

/// One page in the sidebar.
pub(crate) fn nav_item(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    glyph: Icon,
    selected: bool,
    on_click: OnClick,
) -> AnyElement {
    let t = theme();
    sidebar_row(id, selected, icon(glyph, 14., t.icon_muted))
        .h(px(28.))
        .rounded_sm()
        .child(div().min_w_0().truncate().child(label))
        .on_click(on_click)
        .into_any_element()
}

/// Pushes the next sidebar items to its bottom.
pub(crate) fn nav_spacer() -> AnyElement {
    div().flex_1().into_any_element()
}

/// A page whose content scrolls with the modal's scrollbar, edge to edge.
pub(crate) fn scroll_page(
    id: &'static str,
    scroll: &PageScroll,
    notify_id: EntityId,
    content: impl IntoElement,
) -> AnyElement {
    div()
        .relative()
        .size_full()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll.handle)
                .child(
                    v_flex()
                        .w_full()
                        .px(px(PAGE_GUTTER))
                        .pt(px(18.))
                        .pb(px(PAGE_GUTTER))
                        .child(content),
                ),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom(px(CORNER))
                .w(theme().scrollbar_width)
                .child(
                    Scrollbar {
                        handle: &scroll.handle,
                        state: &scroll.scrollbar,
                        notify_id,
                    }
                    .render(),
                ),
        )
        .into_any_element()
}

/// A page's title, and what it applies to under it.
pub(crate) fn page_title(title: &'static str, scope: impl Into<SharedString>) -> AnyElement {
    let t = theme();
    v_flex()
        .pb(px(8.))
        .gap(px(2.))
        .child(
            div()
                .text_size(rems(15. / 16.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().text_xs().text_color(t.text_faint).child(scope.into()))
        .into_any_element()
}

/// A section's title line in a page: the title, and what acts on the
/// section at its end.
pub(crate) fn section_title(title: &'static str, end_slot: Option<AnyElement>) -> AnyElement {
    h_flex()
        .w_full()
        .h(px(32.))
        .flex_none()
        .justify_between()
        .gap_2()
        .text_size(rems(13. / 16.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme().text_primary)
        .child(title)
        .children(end_slot)
        .into_any_element()
}
