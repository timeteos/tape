use gpui::prelude::*;
use gpui::{Context, div, px, relative, rems};
use tape_app::{
    AlbumsViewModel, AppCommand, CatalogCommand, CatalogViewModel, clicked_sort, default_album_sort,
};
use tape_core::AlbumSort;

use crate::components::downloads::collection_badge;
use crate::components::drag::{DragPreview, DraggedAlbum};
use crate::components::rail::{HIT_WIDTH, Rail, catalog_gutters};
use crate::components::sort_header::{sort_header_cell, sort_mark, sort_row};
use crate::components::track_list::artwork;
use crate::components::ui::{h_flex, mono, v_flex};
use crate::components::uniform_grid::uniform_grid;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Card widths, in logical pixels (GPUI `px` already includes the display
/// scale factor, so these are points, not device pixels). Cards grow from
/// the min to fill a row, stop at the max, and the grid is then centered.
const MIN_CARD_SIZE: f32 = 180.0;
const MAX_CARD_SIZE: f32 = 220.0;
const CARD_GAP: f32 = 12.0;
const GRID_PADDING_Y: f32 = 12.0;
/// Under a cover: 7 gap, the 18px title, the 16px artist line, 6 below.
const TEXT_HEIGHT: f32 = 7. + 18. + 16. + 6.;

impl TapeRoot {
    fn album_data(&self) -> Option<&AlbumsViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Albums(data) => Some(data),
            _ => None,
        }
    }

    /// The albums' sort keys, where the track list has its column header.
    fn render_album_sort_row(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let sort = self
            .album_data()
            .map(|data| data.sort)
            .unwrap_or_else(default_album_sort);

        let row = sort_row().gap(px(14.)).children(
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
                            this.dispatch(AppCommand::Catalog(CatalogCommand::SetAlbumSort(next)));
                            cx.notify();
                        }),
                    )
                }),
        );
        catalog_gutters(div()).child(row).into_any_element()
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
                        .rounded_sm()
                        .into_any_element();
                };
                let album_id = album.id.clone();
                let title = album.title.clone();
                let artist = album.artist.clone();
                let year = album.year;
                let artwork_path = album.artwork_path.clone();
                let entity = entity.clone();
                let dragged = DraggedAlbum {
                    id: album.id.clone(),
                    label: album.title.clone().into(),
                };
                let open_menu = TapeRoot::album_context_menu_opener(album, entity.clone());

                let artwork = artwork(artwork_path, gpui::ObjectFit::Cover, || {
                    div().w_full().flex_1().rounded_sm().text_xl()
                });

                v_flex()
                    .id(("album-card", index))
                    .size_full()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme().ghost_hover))
                    .child(artwork)
                    .child(
                        v_flex()
                            .h(px(TEXT_HEIGHT))
                            .flex_none()
                            .pt(px(7.))
                            .child(
                                h_flex()
                                    .h(px(18.))
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(rems(13. / 16.))
                                            .line_height(px(18.))
                                            .text_color(t.text_primary)
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(title),
                                    )
                                    .children(collection_badge(&album.files)),
                            )
                            .child(
                                h_flex()
                                    .h(px(16.))
                                    .gap_2()
                                    .text_xs()
                                    .line_height(px(16.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(t.text_muted)
                                            .truncate()
                                            .child(artist),
                                    )
                                    .children(year.map(|year| {
                                        mono(div())
                                            .flex_none()
                                            .text_color(t.text_faint)
                                            .child(year.to_string())
                                    })),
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
        .item_extra_height(px(TEXT_HEIGHT))
        .gap(px(CARD_GAP))
        .inset(HIT_WIDTH)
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
            .overflow_hidden()
            .child(self.render_album_sort_row(cx))
            .child(
                // The grid fills its parent's height: give it the space left
                // under the sort row, not the whole column.
                div()
                    .flex_1()
                    .flex_basis(relative(0.))
                    .min_h_0()
                    .relative()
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
