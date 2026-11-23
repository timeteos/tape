//! Artist rows and the selectable empty-results message.

use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::{CatalogViewModel, Page};

use crate::components::rail::{HIT_WIDTH, Rail};
use crate::components::selectable_text::selectable_text;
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
                .child(selectable_text("artist-list-empty", "No artists found."))
                .into_any_element();
        }

        let panel_page = self.side_panel_page();
        let rows = window.rows.clone();
        let loaded_from = window.metadata.visible_range.start;
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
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
                            .px(px(12.))
                            .border_b_1()
                            .border_color(theme().border);
                        // A row not loaded yet is an empty line.
                        let Some(artist) =
                            index.checked_sub(loaded_from).and_then(|at| rows.get(at))
                        else {
                            return row.into_any_element();
                        };
                        let artist_id = artist.id.clone();
                        let selected = panel_page == Some(Page::Artist(artist_id.clone()));
                        row.when(selected, |row| row.bg(theme().ghost_selected))
                            .cursor_pointer()
                            .when(!selected, |row| {
                                row.hover(|style| style.bg(theme().track_bg_hover))
                            })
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
                                        this.open_detail(Page::Artist(artist_id.clone()), cx);
                                    });
                                }
                            })
                            .into_any_element()
                    },
                )
                .inset(HIT_WIDTH)
                .on_visible_range(move |visible, _window, cx| {
                    window_entity.update(cx, |this, _| this.request_rows(visible));
                }),
            )
            .child(
                Rail {
                    side,
                    scroll: &self.scroll.artists,
                    state: &self.rails.artists,
                    notify_id: cx.entity().entity_id(),
                    rail: &window.metadata.rail,
                    total: window.metadata.total_count,
                }
                .render(),
            )
            .into_any_element()
    }
}
