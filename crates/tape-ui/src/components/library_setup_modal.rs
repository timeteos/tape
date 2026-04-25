use gpui::prelude::*;
use gpui::{Context, div, px};

use crate::root::{LibrarySetupModal, TapeRoot};
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_library_setup_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(modal) = self.library_setup_modal else {
            return div().into_any_element();
        };

        let (title, body) = match modal {
            LibrarySetupModal::ImportMusic => (
                "Import music",
                "The import workflow will let you choose a local folder and scan it into this library.",
            ),
            LibrarySetupModal::ConnectLibrary => (
                "Connect to an existing library",
                "The connection workflow will let you pair this device with a library that already exists.",
            ),
        };

        let t = theme();
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(t.bg_overlay),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .w(px(460.))
                            .px_4()
                            .py_4()
                            .bg(t.bg_surface)
                            .border_1()
                            .border_color(t.border_modal)
                            .rounded_xl()
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                            .child(div().text_color(t.text_muted).child(body))
                            .child(div().flex().justify_between().child(Self::header_button(
                                "close-library-setup-modal",
                                "Close",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.close_library_setup_modal();
                                    cx.notify();
                                }),
                            ))),
                    ),
            )
            .into_any_element()
    }
}
