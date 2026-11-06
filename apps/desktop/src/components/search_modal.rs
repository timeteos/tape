use gpui::prelude::*;
use gpui::{SharedString, div, px};

use crate::components::modal::modal_layer;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_search_modal(&self) -> gpui::AnyElement {
        if !self.is_search_modal_open {
            return div().into_any_element();
        }

        let t = theme();
        let card = div()
            .w(px(420.))
            .px_4()
            .py_4()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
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
                    .rounded_sm()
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
            );

        modal_layer("search-modal-backdrop", card, None)
    }

    pub(crate) fn render_new_tag_modal(&self, cx: &mut gpui::Context<Self>) -> gpui::AnyElement {
        if self.new_tag_modal.is_none() {
            return div().into_any_element();
        }

        let t = theme();
        let card = div()
            .w(px(420.))
            .px_4()
            .py_4()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_3()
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
                    .rounded_sm()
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
            );

        modal_layer(
            "new-tag-modal-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.close_new_tag_modal();
                cx.notify();
            }))),
        )
    }
}
