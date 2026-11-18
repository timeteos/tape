use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{AppCommand, CatalogCommand, CatalogViewModel};

use crate::components::rail::{Rail, list_rail_padding};
use crate::components::ui::h_flex;
use crate::components::uniform_list::uniform_list;
use crate::root::TapeRoot;
use crate::theme::theme;

const ARTIST_ROW_HEIGHT: f32 = 40.;

impl TapeRoot {
    pub(crate) fn render_artist_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let CatalogViewModel::Artists(data) = &self.catalog_view else {
            return div().into_any_element();
        };

        let window = &data.window;
        if window.metadata.total_count == 0 {
            return h_flex()
                .flex_1()
                .p(px(12.))
                .justify_center()
                .text_color(t.text_muted)
                .child("No artists found.")
                .into_any_element();
        }

        let rows = window.rows.clone();
        let loaded_from = window.metadata.visible_range.start;
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let base_handle = self.scroll.artists.0.borrow().base_handle.clone();
        let side = self.settings.rail_side;

        div()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                uniform_list(
                    "artist-list-scroll",
                    window.metadata.total_count,
                    px(ARTIST_ROW_HEIGHT),
                    self.scroll.artists.clone(),
                    move |index, _window, _cx| {
                        let row = h_flex()
                            .id(("artist-row", index))
                            .w_full()
                            .h(px(ARTIST_ROW_HEIGHT))
                            .map(|row| list_rail_padding(row, side))
                            .border_b_1()
                            .border_color(theme().border);
                        // A row not loaded yet is an empty line.
                        let Some(artist) =
                            index.checked_sub(loaded_from).and_then(|at| rows.get(at))
                        else {
                            return row.into_any_element();
                        };
                        let artist_id = artist.id.clone();
                        row.cursor_pointer()
                            .hover(|style| style.bg(theme().track_bg_hover))
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(artist.name.clone()),
                            )
                            .on_click({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.dispatch(AppCommand::Catalog(
                                            CatalogCommand::OpenArtist(artist_id.clone()),
                                        ));
                                        cx.notify();
                                    });
                                }
                            })
                            .into_any_element()
                    },
                )
                .on_visible_range(move |visible, _window, cx| {
                    window_entity.update(cx, |this, _| this.request_rows(visible));
                }),
            )
            .child(
                Rail {
                    side,
                    handle: &base_handle,
                    state: &self.rails.artists,
                    notify_id: cx.entity().entity_id(),
                    rail: &window.metadata.rail,
                    total: window.metadata.total_count,
                    per_line: 1,
                    line_height: px(ARTIST_ROW_HEIGHT),
                    top_padding: px(0.),
                }
                .render(),
            )
            .into_any_element()
    }
}
