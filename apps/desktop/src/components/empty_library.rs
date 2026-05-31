use gpui::prelude::*;
use gpui::{Context, div, px};

use tape_app::TapeMode;

use crate::root::{LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_empty_library(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();

        if self.app_mode == TapeMode::Setup && !self.replication_view.tasks.is_empty() {
            let mut content = div()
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
                        .child("Replicating library"),
                )
                .child(
                    div()
                        .text_color(t.text_muted)
                        .child("Preparing this device from the selected Tape library."),
                );

            for task in self.render_setup_replication_tasks() {
                content = content.child(task);
            }

            if let Some(error) = self.replication_view.last_error.as_ref() {
                content = content.child(
                    div()
                        .text_sm()
                        .text_color(t.text_error)
                        .child(error.clone()),
                );
            }

            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(content)
                .into_any_element();
        }

        let (title, body, actions) = match self.app_mode {
            TapeMode::Setup => (
                "Set up a library",
                "Connect this device to an existing Tape library or create a new library.",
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
                        "setup-connect-library",
                        "Connect to a library",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.open_library_setup_modal(LibrarySetupModal::ConnectLibrary);
                            cx.notify();
                        }),
                    )),
            ),
            TapeMode::App => (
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
