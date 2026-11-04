use gpui::prelude::*;
use gpui::{Context, div, px};

use tape_app::TapeMode;

use crate::root::{LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_empty_library(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();

        let (title, body, actions) = match self.app_mode {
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
                        cx.listener(|this, _, _, cx| {
                            this.open_library_setup_modal(LibrarySetupModal::CreateLibrary);
                            cx.notify();
                        }),
                    ))
                    .child(Self::header_button(
                        "setup-join-library",
                        "Join a library",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.open_library_setup_modal(LibrarySetupModal::JoinLibrary);
                            cx.notify();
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
                    cx.listener(|this, _, _, cx| {
                        this.open_library_setup_modal(LibrarySetupModal::ImportMusic);
                        cx.notify();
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
