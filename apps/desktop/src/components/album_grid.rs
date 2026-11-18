use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{
    AlbumsViewModel, AppCommand, CatalogCommand, CatalogViewModel, clicked_sort, default_album_sort,
};
use tape_core::AlbumSort;

use crate::components::downloads::collection_badge;
use crate::components::drag::{DragPreview, DraggedAlbum};
use crate::components::rail::{HIT_WIDTH, Rail, pad_for_rail};
use crate::components::sort_header::{sort_header_cell, sort_mark};
use crate::components::track_list::artwork;
use crate::components::ui::{h_flex, v_flex};
use crate::components::uniform_grid::uniform_grid;
use crate::helpers::with_year;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Card widths, in logical pixels (GPUI `px` already includes the display
/// scale factor, so these are points, not device pixels). Cards grow from
/// the min to fill a row, stop at the max, and the grid is then centered.
const MIN_CARD_SIZE: f32 = 180.0;
const MAX_CARD_SIZE: f32 = 220.0;
const CARD_GAP: f32 = 12.0;
const GRID_PADDING_Y: f32 = 12.0;

impl TapeRoot {
    fn album_data(&self) -> Option<&AlbumsViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Albums(data) => Some(data),
            _ => None,
        }
    }

    pub(crate) fn render_album_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let sort = self
            .album_data()
            .map(|data| data.sort)
            .unwrap_or_else(default_album_sort);

        h_flex()
            .w_full()
            .h(px(28.))
            .gap_3()
            .pr(px(16.))
            .text_sm()
            .text_color(t.text_secondary)
            .children(
                [AlbumSort::Title, AlbumSort::Artist, AlbumSort::Year]
                    .into_iter()
                    .enumerate()
                    .map(|(index, key)| {
                        let next = clicked_sort(&sort, key);
                        sort_header_cell(
                            ("album-sort", index),
                            album_sort_label(key),
                            sort_mark(&sort, key),
                            cx.listener(move |this, _, _, cx| {
                                this.dispatch(AppCommand::Catalog(CatalogCommand::SetAlbumSort(
                                    next,
                                )));
                                cx.notify();
                            }),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn render_album_grid(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(album_data) = self.album_data() else {
            return div().into_any_element();
        };

        if album_data.window.metadata.total_count == 0 {
            return h_flex()
                .flex_1()
                .p(px(12.))
                .justify_center()
                .text_color(t.text_muted)
                .child("No albums found.")
                .into_any_element();
        }

        let albums = album_data.window.rows.clone();
        let loaded_from = album_data.window.metadata.visible_range.start;
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let notify_id = entity.entity_id();
        let handle = self.scroll.albums.0.borrow().base_handle.clone();
        let grid = uniform_grid(
            "album-grid",
            album_data.window.metadata.total_count,
            self.scroll.albums.clone(),
            move |index, _window, _cx| {
                let t = theme();
                // A card whose album is not loaded yet is an empty one.
                let Some(album) = index.checked_sub(loaded_from).and_then(|at| albums.get(at))
                else {
                    return v_flex()
                        .id(("album-card", index))
                        .size_full()
                        .bg(t.bg_surface)
                        .rounded_lg()
                        .into_any_element();
                };
                let album_id = album.id.clone();
                let title = album.title.clone();
                let artist = with_year(album.artist.clone(), album.year);
                let artwork_path = album.artwork_path.clone();
                let entity = entity.clone();
                let dragged = DraggedAlbum {
                    id: album.id.clone(),
                    label: album.title.clone().into(),
                };
                let open_menu = TapeRoot::album_context_menu_opener(album, entity.clone());

                let artwork = artwork(artwork_path, || div().w_full().flex_1().text_xl());

                v_flex()
                    .id(("album-card", index))
                    .size_full()
                    .bg(t.bg_surface)
                    .rounded_lg()
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme().bg_muted))
                    .child(artwork)
                    .child(
                        v_flex()
                            .p(px(8.))
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(t.text_primary)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(title),
                                    )
                                    .children(collection_badge(&album.files)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(t.text_secondary)
                                    .truncate()
                                    .child(artist),
                            ),
                    )
                    .on_mouse_down(gpui::MouseButton::Right, open_menu)
                    .on_drag(dragged, |dragged, _, _, cx| {
                        DragPreview::new(&dragged.label, cx)
                    })
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| {
                            this.dispatch(AppCommand::Catalog(CatalogCommand::OpenAlbum(
                                album_id.clone(),
                            )));
                            cx.notify();
                        });
                    })
                    .into_any_element()
            },
        )
        .on_visible_range(move |visible, _window, cx| {
            window_entity.update(cx, |this, _| this.request_rows(visible));
        })
        .min_item_width(px(MIN_CARD_SIZE))
        .max_item_width(px(MAX_CARD_SIZE))
        .item_extra_height(px(72.0))
        .gap(px(CARD_GAP))
        .py(px(GRID_PADDING_Y));
        // As the grid was laid out last.
        let per_line = grid.columns(handle.bounds().size.width);
        let rail = Rail {
            side: self.settings.rail_side,
            handle: &handle,
            state: &self.rails.albums,
            notify_id,
            rail: &album_data.window.metadata.rail,
            total: album_data.window.metadata.total_count,
            per_line,
            line_height: grid.row_stride(handle.bounds().size.width),
            top_padding: px(GRID_PADDING_Y),
        }
        .render();

        // No bottom padding: the grid scrolls down to the window's edge, and
        // its own padding spaces the last row.
        v_flex()
            .flex_1()
            .flex_basis(relative(0.))
            .min_h_0()
            .gap_2()
            .pl(px(12.))
            .pt(px(12.))
            .overflow_hidden()
            .child(self.render_album_sort_header(cx))
            .child(
                // The grid fills its parent's height: give it the space left
                // under the sort header, not the whole column.
                div()
                    .flex_1()
                    .flex_basis(relative(0.))
                    .min_h_0()
                    .relative()
                    .map(|grid| pad_for_rail(grid, self.settings.rail_side, HIT_WIDTH))
                    .child(grid)
                    .child(rail),
            )
            .into_any_element()
    }
}

fn album_sort_label(key: AlbumSort) -> &'static str {
    match key {
        AlbumSort::Title => "Title",
        AlbumSort::Artist => "Artist",
        AlbumSort::Year => "Year",
    }
}
