use gpui::prelude::*;
use gpui::{SharedString, WindowControlArea, div, px, svg};
use tape_app::{AlbumDownloadStatus, TrackAvailability};

use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

pub(crate) trait DownloadButtonStatus {
    fn download_button_label(self) -> &'static str;
    fn is_downloaded(self) -> bool;
    fn is_downloading(self) -> bool;
    fn can_start_download(self) -> bool;
}

impl DownloadButtonStatus for TrackAvailability {
    fn download_button_label(self) -> &'static str {
        TrackAvailability::download_button_label(self)
    }

    fn is_downloaded(self) -> bool {
        TrackAvailability::is_downloaded(self)
    }

    fn is_downloading(self) -> bool {
        TrackAvailability::is_downloading(self)
    }

    fn can_start_download(self) -> bool {
        TrackAvailability::can_start_download(self)
    }
}

impl DownloadButtonStatus for AlbumDownloadStatus {
    fn download_button_label(self) -> &'static str {
        AlbumDownloadStatus::download_button_label(self)
    }

    fn is_downloaded(self) -> bool {
        AlbumDownloadStatus::is_downloaded(self)
    }

    fn is_downloading(self) -> bool {
        AlbumDownloadStatus::is_downloading(self)
    }

    fn can_start_download(self) -> bool {
        AlbumDownloadStatus::can_start_download(self)
    }
}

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

    pub(crate) fn download_status_button(
        id: impl Into<gpui::ElementId>,
        status: impl DownloadButtonStatus + Copy + 'static,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        let active = status.is_downloaded() || status.is_downloading();
        div()
            .id(id)
            .px_2()
            .py_1()
            .rounded_md()
            .text_xs()
            .bg(if active { t.bg_active } else { t.bg_base })
            .text_color(if status.can_start_download() {
                t.text_primary
            } else {
                t.text_muted
            })
            .hover(|style| style.bg(theme().bg_muted))
            .cursor_pointer()
            .child(status.download_button_label())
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
