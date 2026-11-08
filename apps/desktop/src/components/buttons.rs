use gpui::prelude::*;
use gpui::{SharedString, WindowControlArea, div, px, svg};
use tape_app::{TrackAvailability, TrackRowViewModel};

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

    /// Who reported the audio file of a track that is not on this device.
    /// Nothing for a local track. A report says what a member has, not that
    /// it can be downloaded.
    pub(crate) fn reported_note(track: &TrackRowViewModel) -> gpui::AnyElement {
        let note = match track.availability {
            TrackAvailability::Local(_) => return div().into_any_element(),
            _ => reported_label(&track.reported_on),
        };
        div()
            .flex_none()
            .truncate()
            .text_xs()
            .text_color(theme().text_muted)
            .child(note)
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
        let t = theme();
        div()
            .id(id)
            .flex_none()
            .h(px(22.))
            .px(px(6.))
            .rounded_sm()
            .cursor_pointer()
            .flex()
            .items_center()
            .text_size(px(12.))
            .font_weight(gpui::FontWeight::NORMAL)
            .text_color(t.text_secondary)
            .hover(|style| style.bg(theme().ghost_hover))
            .active(|style| style.bg(theme().ghost_selected))
            .child(label.into())
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_click(event, window, cx);
            })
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

fn reported_label(names: &[String]) -> String {
    if names.is_empty() {
        "Not reported on any device".to_owned()
    } else {
        format!("Reported on {}", names.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::reported_label;

    #[test]
    fn the_label_names_the_members_that_reported_the_file() {
        assert_eq!(reported_label(&[]), "Not reported on any device");
        let names = ["Laptop".to_owned(), "Tablet".to_owned()];
        assert_eq!(reported_label(&names), "Reported on Laptop, Tablet");
    }
}
