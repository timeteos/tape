use gpui::prelude::*;
use gpui::{SharedString, WindowControlArea, div, px, svg};
use tape_app::TrackAvailability;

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
            .rounded_md()
            .cursor_pointer()
            .text_color(t.text_primary)
            .child(label.into())
            .on_click(on_click)
            .into_any_element()
    }

    /// Where a track's audio file is: on this device, only on another
    /// device, or nowhere.
    pub(crate) fn availability_badge(availability: &TrackAvailability) -> gpui::AnyElement {
        let t = theme();
        let (label, color) = match availability {
            TrackAvailability::Local(_) => ("Local", t.text_primary),
            TrackAvailability::Remote => ("Remote", t.text_muted),
            TrackAvailability::Missing => ("Missing", t.text_muted),
        };
        div()
            .px_2()
            .py_1()
            .text_xs()
            .text_color(color)
            .child(label)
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
        div()
            .id(id)
            .w(px(36.))
            .h(px(36.))
            .window_control_area(area)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(theme().bg_muted))
            .child(Self::icon_image(icon, 16.))
            .on_click(on_click)
            .into_any_element()
    }

    pub(crate) fn icon_image(icon: Icon, size_px: f32) -> gpui::AnyElement {
        let t = theme();
        svg()
            .path(icon.asset_path())
            .w(px(size_px))
            .h(px(size_px))
            .text_color(t.text_primary)
            .into_any_element()
    }
}
