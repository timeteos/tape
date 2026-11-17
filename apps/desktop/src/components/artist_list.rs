use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{AppCommand, CatalogCommand, CatalogViewModel};

use crate::components::rail::Rail;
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
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_muted)
                .child("No artists found.")
                .into_any_element();
        }

        div()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .id("artist-list-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll.artists)
                    .child(div().w_full().flex().flex_col().children(
                        data.rows.iter().enumerate().map(|(index, artist)| {
                            let artist_id = artist.id.clone();
                            div()
                                .id(("artist-row", index))
                                .w_full()
                                .min_h(px(40.))
                                .pl_3()
                                // Room for the rail over the listing.
                                .pr_4()
                                .py_2()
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
                                    this.dispatch(AppCommand::Catalog(CatalogCommand::OpenArtist(
                                        artist_id.clone(),
                                    )));
                                    cx.notify();
                                }))
                        }),
                    )),
            )
            .child(
                Rail {
                    handle: &self.scroll.artists,
                    state: &self.rails.artists,
                    notify_id: cx.entity().entity_id(),
                    rows: data.rows.len(),
                    per_line: 1,
                    marks: &data.marks,
                    label_at: &|index| data.rows.get(index).map(|artist| artist.name.clone()),
                }
                .render(),
            )
            .into_any_element()
    }
}
