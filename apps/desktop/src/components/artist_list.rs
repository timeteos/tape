use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::CatalogViewModel;

use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_artist_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let CatalogViewModel::Artists(data) = &self.catalog_view else {
            return div().into_any_element();
        };

        if data.rows.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child("No artists found.")
                .into_any_element();
        }

        div()
            .flex_1()
            .overflow_hidden()
            .child(
                div()
                    .id("artist-list-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .text_color(t.text_muted)
                                    .child(format!("{} artists", data.rows.len())),
                            )
                            .children(data.rows.iter().enumerate().map(|(index, artist)| {
                                let artist_id = artist.id.clone();
                                div()
                                    .id(("artist-row", index))
                                    .w_full()
                                    .min_h(px(40.))
                                    .px_3()
                                    .py_2()
                                    .bg(t.track_bg)
                                    .border_b_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(theme().track_bg_hover))
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_1()
                                            .truncate()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(artist.name.clone()),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.show_artist(artist_id.clone());
                                        cx.notify();
                                    }))
                            })),
                    ),
            )
            .into_any_element()
    }
}
