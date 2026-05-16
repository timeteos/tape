use gpui::prelude::*;
use gpui::{SharedString, div, px};

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_search_modal(&self) -> gpui::AnyElement {
        if !self.is_search_modal_open {
            return div().into_any_element();
        }

        let t = theme();
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .id("new-tag-modal-backdrop")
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
                            .id("new-tag-modal-card")
                            .w(px(420.))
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
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Search"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_h(px(40.))
                                    .px_3()
                                    .py_2()
                                    .bg(t.bg_input)
                                    .border_1()
                                    .border_color(t.border_input)
                                    .rounded_md()
                                    .child(if self.search_draft.is_empty() {
                                        SharedString::from("Type to search title, album or artist")
                                    } else {
                                        SharedString::from(format!("{}|", self.search_draft))
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(t.text_muted)
                                    .child("Enter applies. Escape closes."),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_new_tag_modal(&self, cx: &mut gpui::Context<Self>) -> gpui::AnyElement {
        if self.new_tag_modal.is_none() {
            return div().into_any_element();
        }

        let t = theme();
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .id("new-tag-modal-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(t.bg_overlay)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_new_tag_modal();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .id("new-tag-modal-card")
                            .w(px(420.))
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
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("New tag"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_h(px(40.))
                                    .px_3()
                                    .py_2()
                                    .bg(t.bg_input)
                                    .border_1()
                                    .border_color(t.border_input)
                                    .rounded_md()
                                    .child(if self.new_tag_draft.is_empty() {
                                        SharedString::from("Tag name")
                                    } else {
                                        SharedString::from(format!("{}|", self.new_tag_draft))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(Self::header_button(
                                        "cancel-new-tag",
                                        "Cancel",
                                        false,
                                        cx.listener(|this, _, _, cx| {
                                            this.close_new_tag_modal();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(Self::header_button(
                                        "create-new-tag",
                                        "Create",
                                        false,
                                        cx.listener(|this, _, _, cx| {
                                            this.apply_new_tag();
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }
}
