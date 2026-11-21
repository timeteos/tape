use gpui::prelude::*;
use gpui::{Context, div, px, relative};
use tape_app::{
    AlbumRowViewModel, AlbumsViewModel, AppCommand, CatalogCommand, CatalogViewModel, clicked_sort,
    default_album_sort,
};
use tape_core::AlbumSort;

use crate::components::downloads::collection_badge;
use crate::components::drag::{DragPreview, DraggedAlbum};
use crate::components::rail::{HIT_WIDTH, Rail, catalog_gutters};
use crate::components::sort_header::{sort_header_cell, sort_mark, sort_row};
use crate::components::track_list::artwork;
use crate::components::ui::{CARD_CAPTION_HEIGHT, card_caption, h_flex, picture_card, v_flex};
use crate::components::uniform_grid::uniform_grid;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Card widths, in logical pixels (GPUI `px` already includes the display
/// scale factor, so these are points, not device pixels). Cards grow from
/// the min to fill a row, stop at the max, and the grid is then centered.
pub(crate) const MIN_CARD_SIZE: f32 = 180.0;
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
                album_card(
                    ("album-card", index),
                    album,
                    album.year.map(|year| year.to_string()),
                    || div().w_full().flex_1().rounded_sm().text_xl(),
                    &entity,
                )
                .size_full()
                .into_any_element()
            },
        )
        .on_visible_range(move |visible, _window, cx| {
            window_entity.update(cx, |this, _| this.request_rows(visible));
        })
        .min_item_width(px(MIN_CARD_SIZE))
        .max_item_width(px(MAX_CARD_SIZE))
        .item_extra_height(px(CARD_CAPTION_HEIGHT))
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

/// An album's card: its cover in `frame`, its title and artist, and `label`
/// at the right of the artist. A click opens the album, a right click opens
/// its menu, and it can be dragged onto a tag. The caller sizes it; it is
/// built outside the root's context, so it takes the `root`.
pub(crate) fn album_card(
    id: impl Into<gpui::ElementId>,
    album: &AlbumRowViewModel,
    label: Option<String>,
    frame: impl Fn() -> gpui::Div + Clone + 'static,
    root: &gpui::Entity<TapeRoot>,
) -> gpui::Stateful<gpui::Div> {
    let album_id = album.id.clone();
    let dragged = DraggedAlbum {
        id: album.id.clone(),
        label: album.title.clone().into(),
    };
    let open_menu = TapeRoot::album_context_menu_opener(album, root.clone());
    let root = root.clone();
    picture_card(id)
        .child(artwork(
            album.artwork_path.clone(),
            gpui::ObjectFit::Cover,
            frame,
        ))
        .child(card_caption(
            album.title.clone(),
            collection_badge(&album.files),
            album.artist.clone(),
            label,
        ))
        .on_mouse_down(gpui::MouseButton::Right, open_menu)
        .on_drag(dragged, |dragged, _, _, cx| {
            DragPreview::new(&dragged.label, cx)
        })
        .on_click(move |_, _, cx| {
            root.update(cx, |this, cx| {
                this.dispatch(AppCommand::Catalog(CatalogCommand::OpenAlbum(
                    album_id.clone(),
                )));
                cx.notify();
            });
        })
}

fn album_sort_label(key: AlbumSort) -> &'static str {
    match key {
        AlbumSort::Title => "Title",
        AlbumSort::Artist => "Artist",
        AlbumSort::Year => "Year",
    }
}
