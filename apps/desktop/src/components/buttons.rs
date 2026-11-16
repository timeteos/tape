use gpui::prelude::*;
use gpui::{Context, SharedString, WindowControlArea, div, px, svg};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn header_button(
        id: &'static str,
        label: impl Into<SharedString>,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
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

    pub(crate) fn icon_button(
        id: &'static str,
        icon: Icon,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .id(id)
            .w(px(36.))
            .h(px(36.))
            .rounded_md()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .bg(if active { t.bg_active } else { t.bg_base })
            .hover(|style| style.bg(theme().bg_muted))
            .child(Self::icon_image(icon, 20.))
            .on_click(on_click)
            .into_any_element()
    }

    pub(crate) fn window_button(
        id: &'static str,
        icon: Icon,
        area: WindowControlArea,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        // Mirrors Zed's `WindowControl` on Linux: a 20px round ghost button.
        let t = theme();
        div()
            .id(id)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .w_5()
            .h_5()
            .rounded_full()
            .window_control_area(area)
            .hover(|style| style.bg(theme().ghost_hover))
            .active(|style| style.bg(theme().ghost_selected))
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .child(Self::icon_image_colored(icon, 16., t.icon))
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_click(event, window, cx);
            })
            .into_any_element()
    }

    /// A 22x22 ghost icon button (Zed `IconButton` look).
    pub(crate) fn ghost_icon_button(
        id: impl Into<gpui::ElementId>,
        icon: Icon,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        div()
            .id(id)
            .flex_none()
            .w(px(22.))
            .h(px(22.))
            .rounded_sm()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .hover(|style| style.bg(theme().ghost_hover))
            .active(|style| style.bg(theme().ghost_selected))
            .child(Self::icon_image_colored(icon, 14., t.icon))
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_click(event, window, cx);
            })
            .into_any_element()
    }

    /// A small ghost text button (12px label, 22px tall).
    pub(crate) fn ghost_text_button(
        id: impl Into<gpui::ElementId>,
        label: impl Into<SharedString>,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        crate::components::form::link_button(id, label, Some(Box::new(on_click)))
    }

    /// A 24px labelled button, icon first: `primary` is filled with the accent,
    /// the other muted. Without `on_click` it is disabled: dimmed, no hover.
    pub(crate) fn play_button(
        id: impl Into<gpui::ElementId>,
        icon: Icon,
        label: &'static str,
        primary: bool,
        on_click: Option<crate::components::form::OnClick>,
    ) -> gpui::AnyElement {
        let t = theme();
        let enabled = on_click.is_some();
        let color = match (enabled, primary) {
            (false, _) => t.icon_disabled,
            (true, true) => t.accent_on_fill,
            (true, false) => t.text_primary,
        };
        div()
            .id(id)
            .flex_none()
            .h(px(24.))
            .px(px(10.))
            .gap_1()
            .rounded_sm()
            .flex()
            .items_center()
            .text_size(px(12.))
            .text_color(color)
            .bg(match (enabled, primary) {
                (true, true) => t.accent,
                _ => t.bg_muted,
            })
            .when_some(on_click, |button, on_click| {
                button
                    .cursor_pointer()
                    .hover(move |style| {
                        style.bg(if primary {
                            theme().accent_hover
                        } else {
                            theme().ghost_hover
                        })
                    })
                    .on_click(move |event, window, cx| {
                        cx.stop_propagation();
                        on_click(event, window, cx);
                    })
            })
            .child(Self::icon_image_colored(icon, 14., color))
            .child(label)
            .into_any_element()
    }

    /// The Play and Shuffle buttons of the view shown, for a place that has
    /// the unique `id_prefix`; both disabled unless `enabled`.
    pub(crate) fn render_play_buttons(
        &self,
        id_prefix: &'static str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .flex_none()
            .flex()
            .gap_2()
            .children(
                [
                    (false, Icon::PlayerPlay, "Play"),
                    (true, Icon::Shuffle, "Shuffle"),
                ]
                .map(|(random, icon, label)| {
                    Self::play_button(
                        (id_prefix, random as usize),
                        icon,
                        label,
                        !random,
                        enabled.then(|| -> crate::components::form::OnClick {
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.play_view(random);
                                cx.notify();
                            }))
                        }),
                    )
                }),
            )
            .into_any_element()
    }

    pub(crate) fn icon_image(icon: Icon, size_px: f32) -> gpui::AnyElement {
        Self::icon_image_colored(icon, size_px, theme().text_primary)
    }

    pub(crate) fn icon_image_colored(
        icon: Icon,
        size_px: f32,
        color: gpui::Rgba,
    ) -> gpui::AnyElement {
        svg()
            .path(icon.asset_path())
            .w(px(size_px))
            .h(px(size_px))
            .flex_none()
            .text_color(color)
            .into_any_element()
    }
}
