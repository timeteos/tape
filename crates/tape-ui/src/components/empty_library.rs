use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::LibraryErrorViewModel;

use crate::root::{LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_library_error(&self, error: &LibraryErrorViewModel) -> gpui::AnyElement {
        let t = theme();

        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(560.))
                    .px_4()
                    .py_4()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.text_error)
                    .rounded_lg()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_error)
                            .child(error.title.clone()),
                    )
                    .child(
                        div()
                            .text_color(t.text_secondary)
                            .child(error.message.clone()),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_empty_library(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();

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
                            .child("Start your library"),
                    )
                    .child(div().text_color(t.text_muted).child(
                        "Import local music or connect this device to an existing Tape library.",
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Self::header_button(
                                "empty-import-music",
                                "Import music",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.open_library_setup_modal(LibrarySetupModal::ImportMusic);
                                    cx.notify();
                                }),
                            ))
                            .child(Self::header_button(
                                "empty-connect-library",
                                "Connect to an existing library",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.open_library_setup_modal(
                                        LibrarySetupModal::ConnectLibrary,
                                    );
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }
}
