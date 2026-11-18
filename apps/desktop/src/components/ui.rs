//! Presentational primitives: buttons, icon, flex helpers, dialog card, modal
//! layer, badges. Components use them rather than building their own button,
//! card, backdrop or icon; add one here only when a second place needs it.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, MouseButton, MouseDownEvent, Pixels, Point, Rgba,
    SharedString, Stateful, Window, WindowControlArea, anchored, div, px, svg,
};

use crate::icons::Icon;
use crate::theme::theme;

pub(crate) type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A row: flex, children centered on the cross axis.
pub(crate) fn h_flex() -> Div {
    div().flex().items_center()
}

/// A column.
pub(crate) fn v_flex() -> Div {
    div().flex().flex_col()
}

pub(crate) fn icon(icon: Icon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.asset_path())
        .w(px(size))
        .h(px(size))
        .flex_none()
        .text_color(color)
        .into_any_element()
}

/// Clickable look and handler of a button; with `None` the element is left
/// as the caller styled it (disabled). The handler stops propagation.
fn clickable(
    this: Stateful<Div>,
    on_click: Option<OnClick>,
    hover: Rgba,
    active: Option<Rgba>,
) -> Stateful<Div> {
    this.when_some(on_click, |this, on_click| {
        this.cursor_pointer()
            .hover(move |style| style.bg(hover))
            .when_some(active, |this, active| {
                this.active(move |style| style.bg(active))
            })
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_click(event, window, cx);
            })
    })
}

/// The accent-filled button of a dialog. Disabled: dimmed, no handler.
pub(crate) fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(12.))
        .rounded_sm()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .bg(t.accent)
        .text_color(t.accent_on_fill)
        .when(on_click.is_none(), |this| this.opacity(0.4))
        .child(label.into());
    clickable(this, on_click, t.accent_hover, None).into_any_element()
}

/// A bordered neutral button.
pub(crate) fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(10.))
        .rounded_sm()
        .text_size(px(12.))
        .border_1()
        .border_color(t.border_modal)
        .text_color(t.text_primary)
        .when(on_click.is_none(), |this| this.opacity(0.4))
        .child(label.into());
    clickable(this, on_click, t.ghost_hover, Some(t.ghost_selected)).into_any_element()
}

/// A text-only button; disabled: muted, no handler.
pub(crate) fn link_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(22.))
        .px(px(6.))
        .rounded_sm()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::NORMAL)
        .text_color(if on_click.is_some() {
            t.text_secondary
        } else {
            t.icon_disabled
        })
        .child(label.into());
    clickable(this, on_click, t.ghost_hover, Some(t.ghost_selected)).into_any_element()
}

/// A 24px labelled button, icon first: `primary` is filled with the accent,
/// the other muted. Without `on_click` it is disabled: dimmed, no hover.
pub(crate) fn play_button(
    id: impl Into<ElementId>,
    icon_name: Icon,
    label: &'static str,
    primary: bool,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    let enabled = on_click.is_some();
    let color = match (enabled, primary) {
        (false, _) => t.icon_disabled,
        (true, true) => t.accent_on_fill,
        (true, false) => t.text_primary,
    };
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(10.))
        .gap_1()
        .rounded_sm()
        .text_size(px(12.))
        .text_color(color)
        .bg(if enabled && primary {
            t.accent
        } else {
            t.bg_muted
        })
        .child(icon(icon_name, 14., color))
        .child(label);
    let hover = if primary {
        t.accent_hover
    } else {
        t.ghost_hover
    };
    clickable(this, on_click, hover, None).into_any_element()
}

/// A filter chip: a pill, `bg_active` when selected.
pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: OnClick,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(10.))
        .rounded_full()
        .text_size(px(12.))
        .border_1()
        .border_color(if selected { t.border_modal } else { t.border })
        .bg(if selected { t.bg_active } else { t.bg_surface })
        .text_color(if selected {
            t.text_primary
        } else {
            t.text_secondary
        })
        .child(label.into());
    clickable(this, Some(on_click), t.ghost_hover, None).into_any_element()
}

/// A text button of the headers and dialogs; `bg_active` when `active`.
/// The click is not stopped.
pub(crate) fn header_button(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = theme();
    div()
        .id(id)
        .px_3()
        .py_2()
        .bg(if active { t.bg_active } else { t.bg_base })
        .hover(|style| style.bg(theme().bg_muted))
        .rounded_sm()
        .cursor_pointer()
        .text_color(t.text_primary)
        .child(label.into())
        .on_click(on_click)
        .into_any_element()
}

/// A 36px icon button; `bg_active` when `active`. The click is not stopped.
pub(crate) fn icon_button(
    id: &'static str,
    icon_name: Icon,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = theme();
    h_flex()
        .id(id)
        .w(px(36.))
        .h(px(36.))
        .rounded_md()
        .cursor_pointer()
        .justify_center()
        .bg(if active { t.bg_active } else { t.bg_base })
        .hover(|style| style.bg(theme().bg_muted))
        .child(icon(icon_name, 20., t.text_primary))
        .on_click(on_click)
        .into_any_element()
}

/// A 20px round ghost button of the window controls (as Zed's on Linux).
pub(crate) fn window_button(
    id: &'static str,
    icon_name: Icon,
    area: WindowControlArea,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .justify_center()
        .w_5()
        .h_5()
        .rounded_full()
        .window_control_area(area)
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .child(icon(icon_name, 16., t.icon));
    clickable(
        this,
        Some(Box::new(on_click)),
        t.ghost_hover,
        Some(t.ghost_selected),
    )
    .into_any_element()
}

/// A 22x22 ghost icon button (Zed `IconButton` look).
pub(crate) fn ghost_icon_button(
    id: impl Into<ElementId>,
    icon_name: Icon,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = theme();
    let this = h_flex()
        .id(id)
        .flex_none()
        .w(px(22.))
        .h(px(22.))
        .rounded_sm()
        .justify_center()
        .child(icon(icon_name, 14., t.icon));
    clickable(
        this,
        Some(Box::new(on_click)),
        t.ghost_hover,
        Some(t.ghost_selected),
    )
    .into_any_element()
}

/// A 12px muted label above a field.
pub(crate) fn field_label(label: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(px(12.))
        .text_color(theme().text_muted)
        .child(label.into())
        .into_any_element()
}

/// A note in the warning box style.
pub(crate) fn warning_note(text: impl Into<SharedString>) -> AnyElement {
    let t = theme();
    div()
        .px_2()
        .py_1()
        .rounded_sm()
        .border_1()
        .border_color(t.warning)
        .bg(t.warning_bg)
        .text_size(px(12.))
        .text_color(t.text_primary)
        .child(text.into())
        .into_any_element()
}

/// A small outlined badge.
pub(crate) fn badge(text: impl Into<SharedString>, color: Rgba) -> AnyElement {
    div()
        .flex_none()
        .px(px(6.))
        .rounded_sm()
        .border_1()
        .border_color(color)
        .text_size(px(11.))
        .text_color(color)
        .child(text.into())
        .into_any_element()
}

/// A 12px check box, filled when checked.
pub(crate) fn checkbox(checked: bool) -> AnyElement {
    let t = theme();
    div()
        .size(px(12.))
        .flex_none()
        .rounded(px(2.))
        .border_1()
        .border_color(if checked { t.accent } else { t.border_input })
        .when(checked, |this| this.bg(t.accent))
        .into_any_element()
}

/// The bare chrome of a dialog: width, surface, border, shadow, a column.
pub(crate) fn modal_card(width: f32) -> Div {
    v_flex()
        .w(px(width))
        .bg(theme().bg_surface)
        .border_1()
        .border_color(theme().border_modal)
        .rounded_lg()
        .shadow_lg()
}

/// The usual dialog card: [`modal_card`] with padding, gap and 13px text.
pub(crate) fn card(width: f32) -> Div {
    modal_card(width)
        .px_4()
        .py_4()
        .gap_3()
        .text_size(px(13.))
        .text_color(theme().text_primary)
}

/// A menu snapped inside the window, with a backdrop that dismisses it on left or right click.
pub(crate) fn anchored_menu(
    position: Point<Pixels>,
    card: Stateful<Div>,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .size_full()
                .occlude()
                .on_any_mouse_down(move |event, window, cx| {
                    if matches!(event.button, MouseButton::Left | MouseButton::Right) {
                        on_dismiss(event, window, cx);
                    }
                }),
        )
        .child(
            anchored()
                .position(position)
                .snap_to_window_with_margin(px(8.))
                .child(card.occlude()),
        )
        .into_any_element()
}

/// A full-window modal layer: a dimmed backdrop that blocks all mouse input
/// (clicks, hover, scroll) to everything behind it, with `card` centered on top.
///
/// `backdrop_id` must be unique per modal. When `on_backdrop_click` is `None`
/// the backdrop still swallows clicks but does nothing with them.
pub(crate) fn modal_layer(
    backdrop_id: &'static str,
    card: impl IntoElement,
    on_backdrop_click: Option<OnClick>,
) -> AnyElement {
    modal_layer_at(backdrop_id, card, on_backdrop_click, None)
}

/// [`modal_layer`] with the top edge of the card `top` from the window's, so
/// that a card that grows does not move; centered when `None`.
pub(crate) fn modal_layer_at(
    backdrop_id: &'static str,
    card: impl IntoElement,
    on_backdrop_click: Option<OnClick>,
    top: Option<Pixels>,
) -> AnyElement {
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
                .bg(theme().bg_overlay)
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
