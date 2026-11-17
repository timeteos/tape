use gpui::prelude::*;
use gpui::{Context, div, px};

use tape_app::{CatalogViewModel, TapeMode};

use crate::root::{LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    /// Whether the library has nothing in it, whatever it is grouped by; not
    /// a tag selection or "On this device" that found nothing.
    pub(crate) fn is_library_empty(&self) -> bool {
        let empty = match &self.catalog_view {
            CatalogViewModel::Tracks(data) => data.total_count == 0,
            CatalogViewModel::Albums(data) => data.library_is_empty,
            CatalogViewModel::Artists(data) => data.total_count == 0,
            CatalogViewModel::Album(_) | CatalogViewModel::Artist(_) => false,
        };
        empty && self.tags_view.selected_tags.is_none() && !self.tags_view.local_only
    }

    pub(crate) fn render_empty_library(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();

        let (title, body, actions) = match self.app_mode {
            TapeMode::Loading => ("Opening…", "", div().flex()),
            TapeMode::Setup => (
                "Set up a library",
                "Create a new library on this device, or join one from another device.",
                div()
                    .flex()
                    .gap_2()
                    .child(Self::header_button(
                        "setup-create-library",
                        "Create library",
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.open_library_setup_modal(
                                LibrarySetupModal::CreateLibrary,
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(Self::header_button(
                        "setup-join-library",
                        "Join a library",
                        false,
                        cx.listener(|this, _, window, cx| {
                            this.open_library_setup_modal(
                                LibrarySetupModal::JoinLibrary,
                                window,
                                cx,
                            );
                        }),
                    )),
            ),
            // Only a device with an importer can import (ADR 0006).
            TapeMode::App if self.status_view.can_import => (
                "Your library is empty",
                "Import local music to add tracks to this library.",
                div().flex().gap_2().child(Self::header_button(
                    "empty-import-music",
                    "Import music",
                    false,
                    cx.listener(|this, _, window, cx| {
                        this.open_library_setup_modal(LibrarySetupModal::ImportMusic, window, cx);
                    }),
                )),
            ),
            TapeMode::App => (
                "Your library is empty",
                "Its tracks will appear here as they arrive from other devices.",
                div().flex(),
            ),
            _ => ("Library", "", div().flex()),
        };

        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(460.))
                    .px_4()
                    .py_4()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border)
                    .rounded_xl()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(!body.is_empty(), |this| {
                        this.child(div().text_color(t.text_muted).child(body))
                    })
                    .child(actions),
            )
            .into_any_element()
    }
}
