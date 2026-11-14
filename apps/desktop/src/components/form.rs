//! Small presentational pieces of the editor and Library care: buttons,
//! labels, notes.

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, ElementId, SharedString, Window, div, px};

use crate::theme::theme;

pub(crate) type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The accent-filled button of a dialog. Disabled: dimmed, no handler.
pub(crate) fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    div()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(12.))
        .rounded_sm()
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .bg(t.accent)
        .text_color(t.accent_on_fill)
        .child(label.into())
        .map(|this| match on_click {
            None => this.opacity(0.4),
            Some(on_click) => this
                .cursor_pointer()
                .hover(|style| style.bg(theme().accent_hover))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_click(event, window, cx);
                }),
        })
        .into_any_element()
}

/// A bordered neutral button.
pub(crate) fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    div()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px(px(10.))
        .rounded_sm()
        .flex()
        .items_center()
        .text_size(px(12.))
        .border_1()
        .border_color(t.border_modal)
        .text_color(t.text_primary)
        .child(label.into())
        .map(|this| match on_click {
            None => this.opacity(0.4),
            Some(on_click) => this
                .cursor_pointer()
                .hover(|style| style.bg(theme().ghost_hover))
                .active(|style| style.bg(theme().ghost_selected))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_click(event, window, cx);
                }),
        })
        .into_any_element()
}

/// A text-only button; disabled: muted, no handler.
pub(crate) fn link_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: Option<OnClick>,
) -> AnyElement {
    let t = theme();
    div()
        .id(id)
        .flex_none()
        .h(px(22.))
        .px(px(6.))
        .rounded_sm()
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::NORMAL)
        .map(|this| match on_click {
            None => this.text_color(t.icon_disabled),
            Some(on_click) => this
                .cursor_pointer()
                .text_color(t.text_secondary)
                .hover(|style| style.bg(theme().ghost_hover))
                .active(|style| style.bg(theme().ghost_selected))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_click(event, window, cx);
                }),
        })
        .child(label.into())
        .into_any_element()
}

/// A filter chip: a pill, `bg_active` when selected.
pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: OnClick,
) -> AnyElement {
    let t = theme();
    div()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(10.))
        .rounded_full()
        .flex()
        .items_center()
        .text_size(px(12.))
        .cursor_pointer()
        .border_1()
        .border_color(if selected { t.border_modal } else { t.border })
        .bg(if selected { t.bg_active } else { t.bg_surface })
        .text_color(if selected {
            t.text_primary
        } else {
            t.text_secondary
        })
        .hover(|style| style.bg(theme().ghost_hover))
        .child(label.into())
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            on_click(event, window, cx);
        })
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
pub(crate) fn badge(text: impl Into<SharedString>, color: gpui::Rgba) -> AnyElement {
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

/// The chrome of every dialog card.
pub(crate) fn card(width: f32) -> gpui::Div {
    let t = theme();
    div()
        .w(px(width))
        .px_4()
        .py_4()
        .bg(t.bg_surface)
        .border_1()
        .border_color(t.border_modal)
        .rounded_lg()
        .shadow_lg()
        .flex()
        .flex_col()
        .gap_3()
        .text_size(px(13.))
        .text_color(t.text_primary)
}
